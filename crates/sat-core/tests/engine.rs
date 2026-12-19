#![allow(clippy::expect_used)]
//! Motor contra sat-mock + MySQL real. Requiere `DATABASE_URL` (se omite si falta).
//! Cada test crea y borra su propia base de datos.
use chrono::NaiveDate;
use futures_util::future::BoxFuture;
use sat_core::config::{AppDirs, Config};
use sat_core::crypto::{pfx::build_csd, testutil::gen_csd};
use sat_core::engine::{ClientProvider, Engine};
use sat_core::error::SatError;
use sat_core::repo;
use sat_core::sat::solicita::{SolicitudParams, TipoSolicitud};
use sat_core::sat::{Endpoints, SatClient};
use sat_mock::{MockSat, VerificaReply};
use sqlx::mysql::MySqlPool;
use sqlx::Row;
use std::io::Write;
use std::sync::Arc;

struct Fixed(Arc<SatClient>);
impl ClientProvider for Fixed {
    fn client(&self, _: i64) -> BoxFuture<'_, Result<Arc<SatClient>, SatError>> {
        let c = self.0.clone();
        Box::pin(async move { Ok(c) })
    }
}

struct Env {
    pool: MySqlPool,
    admin: MySqlPool,
    db: String,
    mock: MockSat,
    dir: tempfile::TempDir,
    client: Arc<SatClient>,
    contrib: i64,
}

impl Env {
    async fn new() -> Option<Self> {
        let dsn = std::env::var("DATABASE_URL").ok()?;
        let admin = sat_core::db::connect(&dsn, 2).await.expect("admin");
        let db = format!("t_{:x}", rand_id());
        sqlx::query(&format!("CREATE DATABASE {db}")).execute(&admin).await.expect("create db");
        let base = dsn.rsplit_once('/').expect("dsn").0;
        let pool = sat_core::db::connect(&format!("{base}/{db}"), 8).await.expect("pool");
        sat_core::db::migrate(&pool).await.expect("migrate");
        let mock = MockSat::start().await;
        let t = gen_csd("AAA010101AAA", "pw", 30);
        let csd = build_csd(&t.cer_der, &t.key_der, "pw").expect("csd");
        let client = Arc::new(SatClient::new(&csd.pfx, "pw", &csd.info, Endpoints::Base(mock.base_url())).expect("client"));
        let contrib = repo::contribuyente_create(&pool, "AAA010101AAA", "Prueba SA").await.expect("contrib");
        Some(Self { pool, admin, db, mock, dir: tempfile::tempdir().expect("tmp"), client, contrib })
    }
    fn engine(&self, cfg: Config) -> Engine {
        Engine::new(self.pool.clone(), Arc::new(Fixed(self.client.clone())), cfg, AppDirs::at(self.dir.path()))
    }
    async fn cleanup(self) {
        self.pool.close().await;
        sqlx::query(&format!("DROP DATABASE {}", self.db)).execute(&self.admin).await.expect("drop");
    }
    async fn col(&self, sql: &str) -> Vec<i64> {
        sqlx::query(sql).fetch_all(&self.pool).await.expect("q").iter().map(|r| r.get::<i64, _>(0)).collect()
    }
}

fn rand_id() -> u64 {
    use rand::RngCore;
    rand::thread_rng().next_u64()
}

fn params() -> SolicitudParams {
    let d = |m, day| NaiveDate::from_ymd_opt(2024, m, day).expect("f").and_hms_opt(0, 0, 0).expect("h");
    SolicitudParams::new(TipoSolicitud::Emitidos, d(1, 1), d(1, 31))
}

fn zip_bytes(n: usize) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for i in 0..n {
        w.start_file(format!("{i}.xml"), zip::write::SimpleFileOptions::default()).expect("start");
        w.write_all(b"<cfdi/>").expect("w");
    }
    w.finish().expect("fin").into_inner()
}

#[tokio::test]
async fn ciclo_completo_sobrevive_a_reinicio_sin_duplicar() {
    let Some(env) = Env::new().await else { return eprintln!("DATABASE_URL no definida; omitido") };
    env.mock.with(|s| {
        s.next_script = vec![VerificaReply::pendiente(), VerificaReply::terminada(&["PKG-1", "PKG-2"], 7)];
        s.paquetes.insert("PKG-1".into(), zip_bytes(2));
        s.paquetes.insert("PKG-2".into(), zip_bytes(3));
    });
    let sid = env.engine(Config::default()).solicitar(env.contrib, &params()).await.expect("solicitar");

    // Ciclo 1: sigue pendiente.
    let st = env.engine(Config::default()).tick().await.expect("tick1");
    assert_eq!(st.listas, 0);
    // "Se cierra la app": otro Engine (sin memoria) continúa desde MySQL.
    let st = env.engine(Config::default()).tick().await.expect("tick2");
    assert_eq!(st.listas, 1);
    assert_eq!(st.paquetes_descargados, 2);
    // Otro reinicio: nada que duplicar.
    let st = env.engine(Config::default()).tick().await.expect("tick3");
    assert_eq!((st.paquetes_descargados, st.listas), (0, 0));

    assert_eq!(env.col(&format!("SELECT COUNT(*) FROM paquetes WHERE solicitud_id={sid} AND i_estatus_descarga=3 AND b_descarga=1")).await, vec![2]);
    assert_eq!(env.col(&format!("SELECT i_estatus_descarga FROM solicitudes WHERE id={sid}")).await, vec![3]);
    assert_eq!(env.col(&format!("SELECT CAST(SUM(i_num_registros) AS SIGNED) FROM paquetes WHERE solicitud_id={sid}")).await, vec![5]);
    let n_downloads = env.mock.ops().iter().filter(|o| *o == "Descargar").count();
    assert_eq!(n_downloads, 2, "no se re-descarga tras reinicios");
    env.cleanup().await;
}

#[tokio::test]
async fn asegurar_recifra_el_zip_con_password_del_rfc() {
    let Some(env) = Env::new().await else { return };
    env.mock.with(|s| {
        s.next_script = vec![VerificaReply::terminada(&["PKG-1"], 1)];
        s.paquetes.insert("PKG-1".into(), zip_bytes(1));
    });
    let cfg = Config { asegurar_met_pet: true, ..Config::default() };
    let e = env.engine(cfg);
    e.solicitar(env.contrib, &params()).await.expect("sol");
    e.tick().await.expect("tick");
    let ruta: String = sqlx::query("SELECT s_ruta_descarga FROM paquetes").fetch_one(&env.pool).await.expect("r").get(0);
    let mut ar = zip::ZipArchive::new(std::fs::File::open(&ruta).expect("open")).expect("zip");
    assert!(ar.by_index(0).is_err(), "debe estar cifrado");
    assert!(ar.by_index_decrypt(0, b"AA111A681").is_ok());
    env.cleanup().await;
}

#[tokio::test]
async fn paquete_vencido_5007_resolicita_y_recupera() {
    let Some(env) = Env::new().await else { return };
    env.mock.with(|s| {
        s.next_script = vec![VerificaReply::terminada(&["OLD"], 1)];
        s.descarga_fault.insert("OLD".into(), "5007".into());
        s.paquetes.insert("NEW".into(), zip_bytes(1));
    });
    let e = env.engine(Config::default());
    let sid = e.solicitar(env.contrib, &params()).await.expect("sol");
    let id1: String = sqlx::query("SELECT id_sat FROM solicitudes").fetch_one(&env.pool).await.expect("r").get(0);
    // tick: verifica OK → descarga da 5007 → estado 6
    e.tick().await.expect("t1");
    assert_eq!(env.col(&format!("SELECT i_estado_solicitud FROM solicitudes WHERE id={sid}")).await, vec![6]);
    // el SAT ahora entrega otro paquete para la nueva solicitud
    env.mock.with(|s| s.next_script = vec![VerificaReply::terminada(&["NEW"], 1)]);
    let st = e.tick().await.expect("t2"); // re-solicita (estado 1)
    assert_eq!(st.resolicitadas, 1);
    let id2: String = sqlx::query("SELECT id_sat FROM solicitudes").fetch_one(&env.pool).await.expect("r").get(0);
    assert_ne!(id1, id2);
    e.tick().await.expect("t3");
    assert_eq!(env.col(&format!("SELECT i_estatus_descarga FROM solicitudes WHERE id={sid}")).await, vec![3]);
    assert_eq!(env.col(&format!("SELECT reintentos FROM solicitudes WHERE id={sid}")).await, vec![1]);
    env.cleanup().await;
}

#[tokio::test]
async fn tres_descargas_concurrentes_y_error_no_mata_el_lote() {
    let Some(env) = Env::new().await else { return };
    env.mock.with(|s| {
        s.next_script = vec![VerificaReply::terminada(&["A", "B", "C", "MALO"], 4)];
        for p in ["A", "B", "C"] {
            s.paquetes.insert(p.into(), zip_bytes(1));
        }
        s.descarga_fault.insert("MALO".into(), "9999".into());
    });
    let e = env.engine(Config::default());
    e.solicitar(env.contrib, &params()).await.expect("sol");
    let st = e.tick().await.expect("tick");
    assert_eq!((st.paquetes_descargados, st.errores), (3, 1));
    // La solicitud NO se marca descargada mientras quede un paquete con error.
    assert_eq!(env.col("SELECT i_estatus_descarga FROM solicitudes").await, vec![2]);
    env.cleanup().await;
}

#[tokio::test]
async fn rechazo_del_sat_no_se_reintenta_y_validaciones() {
    let Some(env) = Env::new().await else { return };
    env.mock.with(|s| s.next_script = vec![VerificaReply { estado: 5, codigo_estado: "5002".into(), paquetes: vec![], numero_cfdis: 0 }]);
    let e = env.engine(Config::default());
    let mut largo = params();
    largo.fecha_final = largo.fecha_inicial + chrono::Duration::days(200);
    assert!(e.solicitar(env.contrib, &largo).await.is_err(), "rango > 92 días");
    e.solicitar(env.contrib, &params()).await.expect("sol");
    e.tick().await.expect("t1");
    let st = e.tick().await.expect("t2");
    assert_eq!(st.resolicitadas, 0);
    assert_eq!(env.col("SELECT i_estado_solicitud FROM solicitudes").await, vec![6]);
    env.cleanup().await;
}

#[tokio::test]
async fn metadatos_se_segmentan_una_solicitud_por_tramo() {
    let Some(env) = Env::new().await else { return };
    let e = env.engine(Config::default());
    let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).expect("f").and_hms_opt(0, 0, 0).expect("h");
    let ids = e.solicitar_meta(env.contrib, TipoSolicitud::Emitidos, d(2024, 1, 10), d(2024, 3, 5)).await.expect("meta");
    assert_eq!(ids.len(), 3);
    assert_eq!(env.col("SELECT COUNT(*) FROM solicitudes WHERE familia='META' AND i_tipo_tarea=4").await, vec![3]);
    env.cleanup().await;
}

#[tokio::test]
async fn crud_contribuyentes() {
    let Some(env) = Env::new().await else { return };
    let id = repo::contribuyente_create(&env.pool, "bbb010101bbb", "Otra").await.expect("c");
    assert!(repo::contribuyente_create(&env.pool, "bbb010101bbb", "dup").await.is_err());
    assert!(repo::contribuyente_create(&env.pool, "XX", "corto").await.is_err());
    let l = repo::contribuyente_list(&env.pool, Some("BBB")).await.expect("l");
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].rfc, "BBB010101BBB");
    assert!(repo::contribuyente_delete(&env.pool, id).await.expect("d"));
    env.cleanup().await;
}

fn cfdi_xml(uuid: &str, total: &str) -> String {
    format!(r#"<cfdi:Comprobante xmlns:cfdi="http://www.sat.gob.mx/cfd/4" Version="4.0" Fecha="2024-01-05T10:30:00" Total="{total}" TipoDeComprobante="I"><cfdi:Emisor Rfc="AAA010101AAA" Nombre="E"/><cfdi:Receptor Rfc="BBB010101BBB" Nombre="R"/><cfdi:Complemento><tfd:TimbreFiscalDigital xmlns:tfd="http://www.sat.gob.mx/TimbreFiscalDigital" UUID="{uuid}" FechaTimbrado="2024-01-05T10:31:02" RfcProvCertif="SPR190613I52"/></cfdi:Complemento></cfdi:Comprobante>"#)
}

fn zip_cfdi(items: &[(String, String)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in items {
        w.start_file(name.clone(), zip::write::SimpleFileOptions::default()).expect("start");
        w.write_all(body.as_bytes()).expect("w");
    }
    w.finish().expect("fin").into_inner()
}

#[tokio::test]
async fn importacion_automatica_idempotente_con_errores_por_archivo_y_asegurar() {
    let Some(env) = Env::new().await else { return };
    let u = |n: u32| format!("00000000-0000-4000-8000-{n:012}");
    let z = zip_cfdi(&[
        ("a.xml".into(), cfdi_xml(&u(1), "100.00")),
        ("b.xml".into(), cfdi_xml(&u(2), "200.50")),
        ("roto.xml".into(), "<cfdi:Comprobante><x></cfdi:Comprobante>".into()),
        ("sin-uuid.xml".into(), "<cfdi:Comprobante xmlns:cfdi='x' Total='1'/>".into()),
        ("leeme.txt".into(), "no es xml".into()),
    ]);
    env.mock.with(|s| {
        s.next_script = vec![VerificaReply::terminada(&["P1"], 2)];
        s.paquetes.insert("P1".into(), z);
    });
    // asegurar activo: el zip queda cifrado y el importador debe poder leerlo.
    let e = env.engine(Config { asegurar_met_pet: true, ..Config::default() });
    let sid = e.solicitar(env.contrib, &params()).await.expect("sol");
    let st = e.tick().await.expect("tick");
    assert_eq!(st.cfdi_importados, 2);
    assert_eq!(env.col("SELECT COUNT(*) FROM cfdi").await, vec![2]);
    assert_eq!(env.col("SELECT CAST(d_total*100 AS SIGNED) FROM cfdi ORDER BY uuid DESC LIMIT 1").await, vec![20050]);
    assert_eq!(env.col("SELECT COUNT(*) FROM audit_trail WHERE entidad='importacion'").await, vec![2]);
    let (cerr, descarga): (String, String) = {
        let r = sqlx::query("SELECT s_estatus, s_descarga FROM solicitudes WHERE id=?").bind(sid).fetch_one(&env.pool).await.expect("r");
        (r.get(0), r.get(1))
    };
    assert_eq!((cerr.as_str(), descarga.as_str()), ("Terminada", "Importada"));

    // Re-importar a mano no duplica.
    let pid = env.col("SELECT id FROM paquetes").await[0];
    let rep = e.importar_paquete(pid).await.expect("reimport");
    assert_eq!((rep.total, rep.importados, rep.errores.len()), (4, 2, 2));
    assert_eq!(env.col("SELECT COUNT(*) FROM cfdi").await, vec![2]);
    env.cleanup().await;
}

/// NFR-06: 10 000 XML en < 20 s.
#[tokio::test]
async fn rendimiento_10k_xml() {
    let Some(env) = Env::new().await else { return };
    let items: Vec<(String, String)> = (0..10_000u32)
        .map(|i| (format!("{i}.xml"), cfdi_xml(&format!("00000000-0000-4000-8000-{i:012}"), "10.00")))
        .collect();
    let path = env.dir.path().join("big.zip");
    std::fs::write(&path, zip_cfdi(&items)).expect("write");
    let t = std::time::Instant::now();
    let rep = sat_core::import::importar_zip(&env.pool, &path, Some(env.contrib), "AAA010101AAA").await.expect("import");
    let secs = t.elapsed().as_secs_f64();
    eprintln!("10k XML en {secs:.2}s");
    assert_eq!(rep.importados, 10_000);
    assert!(secs < 20.0, "{secs}s");
    let rep2 = sat_core::import::importar_zip(&env.pool, &path, Some(env.contrib), "AAA010101AAA").await.expect("re-import");
    assert_eq!(rep2.importados, 10_000);
    assert_eq!(env.col("SELECT COUNT(*) FROM cfdi").await, vec![10_000]);
    env.cleanup().await;
}

#[tokio::test]
async fn metadatos_flujo_completo_y_cancelacion_sobre_cfdi_descargado() {
    let Some(env) = Env::new().await else { return };
    let u1 = "00000000-0000-4000-8000-000000000001";
    let u2 = "00000000-0000-4000-8000-000000000002";
    // 1) Un CFDI ya importado desde XML (u1) → luego los metadatos lo marcan cancelado.
    let xml_zip = zip_cfdi(&[("a.xml".into(), cfdi_xml(u1, "100.00"))]);
    env.mock.with(|s| {
        s.next_script = vec![VerificaReply::terminada(&["X1"], 1)];
        s.paquetes.insert("X1".into(), xml_zip);
    });
    let e = env.engine(Config::default());
    e.solicitar(env.contrib, &params()).await.expect("sol");
    e.tick().await.expect("tick xml");

    // 2) Metadatos (plano, aun con asegurar activo).
    let meta = format!(
        "Uuid~RfcEmisor~NombreEmisor~RfcReceptor~NombreReceptor~RfcPac~FechaEmision~FechaCertificacionSat~Monto~EfectoComprobante~Estatus~FechaCancelacion\n\
         {u1}~AAA010101AAA~E~BBB010101BBB~R~SPR190613I52~2024-01-05 10:30:00~2024-01-05 10:31:02~100.00~I~0~2024-01-20 09:00:00\n\
         {u2}~AAA010101AAA~E~BBB010101BBB~R~SPR190613I52~2024-02-07 10:30:00~2024-02-07 10:31:02~75.00~I~1~\n"
    );
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    w.start_file("meta.txt", zip::write::SimpleFileOptions::default()).expect("s");
    w.write_all(meta.as_bytes()).expect("w");
    let mz = w.finish().expect("f").into_inner();
    env.mock.with(|s| {
        s.next_script = vec![VerificaReply::terminada(&["M1"], 2)];
        s.paquetes.insert("M1".into(), mz);
    });
    let e = env.engine(Config { asegurar_met_pet: true, ..Config::default() });
    let ids = e
        .solicitar_meta(env.contrib, TipoSolicitud::Emitidos, params().fecha_inicial, params().fecha_final)
        .await
        .expect("meta");
    assert_eq!(ids.len(), 1);
    let st = e.tick().await.expect("tick meta");
    assert_eq!(st.cfdi_importados, 2);

    assert_eq!(env.col("SELECT COUNT(*) FROM cfdi").await, vec![2]);
    assert_eq!(env.col(&format!("SELECT i_estado_comprobante FROM cfdi WHERE uuid='{}'", u1.to_uppercase())).await, vec![0]);
    assert_eq!(env.col(&format!("SELECT b_descargado FROM cfdi WHERE uuid='{}'", u1.to_uppercase())).await, vec![1], "no pierde el flag de XML descargado");
    assert_eq!(env.col(&format!("SELECT b_descargado FROM cfdi WHERE uuid='{}'", u2.to_uppercase())).await, vec![0], "solo metadato");
    assert_eq!(env.col("SELECT COUNT(*) FROM metadatos WHERE anio=2024 AND importado=1").await, vec![2]);
    assert_eq!(env.col("SELECT COUNT(*) FROM cfdi WHERE d_fecha_cancelacion IS NOT NULL").await, vec![1]);
    // El zip de metadatos quedó plano aunque asegurar_met_pet estaba activo.
    let ruta: String = sqlx::query("SELECT s_ruta_descarga FROM paquetes WHERE s_paquete='M1'").fetch_one(&env.pool).await.expect("r").get(0);
    assert!(zip::ZipArchive::new(std::fs::File::open(ruta).expect("o")).expect("z").by_index(0).is_ok());
    assert_eq!(env.col(&format!("SELECT COUNT(*) FROM solicitudes WHERE id={} AND s_descarga='Importada'", ids[0])).await, vec![1]);

    // Re-importar no duplica.
    let pid = env.col("SELECT id FROM paquetes WHERE s_paquete='M1'").await[0];
    e.importar_paquete(pid).await.expect("re");
    assert_eq!(env.col("SELECT COUNT(*) FROM metadatos").await, vec![2]);
    assert_eq!(env.col("SELECT COUNT(*) FROM cfdi").await, vec![2]);
    env.cleanup().await;
}

fn ret_xml(uuid: &str) -> String {
    format!(r#"<retenciones:Retenciones xmlns:retenciones="http://www.sat.gob.mx/esquemas/retencionpago/2" FolioInt="R1" FechaExp="2024-02-01T09:00:00-06:00"><retenciones:Emisor RfcE="AAA010101AAA" NomDenRazSocE="EMI"/><retenciones:Receptor><retenciones:Nacional RfcRecep="BBB010101BBB" NomDenRazSocR="REC"/></retenciones:Receptor><retenciones:Totales montoTotOperacion="500"/><retenciones:Complemento><tfd:TimbreFiscalDigital xmlns:tfd="x" UUID="{uuid}" FechaTimbrado="2024-02-01T09:01:00"/></retenciones:Complemento></retenciones:Retenciones>"#)
}

#[tokio::test]
async fn retenciones_de_punta_a_punta_con_reportes_y_bitacora() {
    use sat_core::reportes::*;
    let Some(env) = Env::new().await else { return };
    let uuid = "00000000-0000-4000-8000-0000000000aa";
    env.mock.with(|s| {
        s.next_script = vec![VerificaReply::terminada(&["R1"], 1)];
        s.paquetes.insert("R1".into(), zip_cfdi(&[("r.xml".into(), ret_xml(uuid))]));
    });
    let e = env.engine(Config::default());
    let mut p = params();
    p.tipo = TipoSolicitud::Retenciones;
    p.rfc_receptores = vec!["BBB010101BBB".into()];
    p.complemento = Some("dividendos".into());
    e.solicitar(env.contrib, &p).await.expect("sol");
    assert_eq!(env.col("SELECT COUNT(*) FROM solicitudes WHERE familia='RETENCION' AND i_tipo_tarea=3").await, vec![1]);
    let st = e.tick().await.expect("tick");
    assert_eq!(st.cfdi_importados, 1);
    assert_eq!(env.col("SELECT COUNT(*) FROM cfdi WHERE s_tipo_comprobante='RET' AND d_total=500").await, vec![1]);
    assert!(env.mock.ops().contains(&"SolicitaDescargaRetenciones".to_string()));

    // Reportes
    let t = solicitudes(&env.pool, &FiltroSolicitudes::default()).await.expect("rep");
    assert_eq!(t.rows.len(), 1);
    let col = |n: &str| t.headers.iter().position(|h| h == n).expect("col");
    assert_eq!((t.rows[0][col("paquetes")].as_str(), t.rows[0][col("descargados")].as_str(), t.rows[0][col("importados")].as_str()), ("1", "1", "1"));
    assert_eq!(t.rows[0][col("descarga")], "Importada");
    assert!(solicitudes(&env.pool, &FiltroSolicitudes { estado: Some(6), ..Default::default() }).await.expect("f").rows.is_empty());
    let pq = paquetes(&env.pool, env.col("SELECT id FROM solicitudes").await[0]).await.expect("paq");
    assert_eq!(pq.rows[0][2..5], ["Descargado", "1", "Sí"]);
    assert!(no_importados(&env.pool, None).await.expect("ni").rows.is_empty());
    let r = resumen(&env.pool).await.expect("res");
    assert_eq!((r.rows[0][2].as_str(), r.rows[0][4].as_str()), ("1", "1")); // solicitudes, cfdi
    assert!(r.to_csv().contains("AAA010101AAA"));

    // Bitácora: cada operación dejó fila consultable.
    let b = bitacora(&env.pool, &Default::default()).await.expect("bit");
    let ents: Vec<_> = b.rows.iter().map(|x| x[2].clone()).collect();
    assert!(ents.contains(&"solicitud".to_string()) && ents.contains(&"paquete".to_string()), "{ents:?}");
    let solo = bitacora(&env.pool, &FiltroBitacora { entidad: Some("paquete".into()), ..Default::default() }).await.expect("b2");
    assert!(solo.rows.iter().all(|x| x[2] == "paquete") && !solo.rows.is_empty());
    env.cleanup().await;
}

#[tokio::test]
async fn config_roundtrip_y_cambio_de_dsn() {
    let Some(dsn) = std::env::var("DATABASE_URL").ok() else { return };
    sat_core::db::probar_dsn(&dsn).await.expect("dsn ok");
    assert!(sat_core::db::probar_dsn("mysql://root:mala@127.0.0.1:3410/x").await.is_err());
    let d = tempfile::tempdir().expect("t");
    let f = d.path().join("sub/config.toml");
    let c = Config { poll_interval_secs: 42, import_auto: false, mysql_dsn: dsn, ..Config::default() };
    c.save(&f).expect("save");
    let back = Config::load(&f).expect("load");
    assert_eq!((back.poll_interval_secs, back.import_auto), (42, false));
}
