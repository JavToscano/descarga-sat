//! Canal portal (RFC+CIEC) contra el simulador `sat_mock::portal`. El import a MySQL requiere `DATABASE_URL`.
#![allow(clippy::expect_used, clippy::unwrap_used)]
use async_trait::async_trait;
use chrono::{Duration, NaiveDate, NaiveDateTime};
use sat_core::import::meta::leer_zip_meta;
use sat_core::portal::sync::{
    descargar_meta, descargar_pdfs, descargar_xml, importar_xml, Opciones,
};
use sat_core::portal::{CaptchaResolver, PortalClient, PortalError, PortalUrls, TipoPortal};
use sat_mock::portal::{Cfdi, MockPortal, CAPTCHA_OK, CIEC_OK};
use std::sync::atomic::{AtomicU32, Ordering};

struct Captcha(&'static str, AtomicU32);
#[async_trait]
impl CaptchaResolver for Captcha {
    async fn resolver(&self, img: &[u8], _: u32) -> Option<String> {
        assert!(
            img.starts_with(&[0xFF, 0xD8]),
            "debe recibir el JPEG del captcha"
        );
        self.1.fetch_add(1, Ordering::SeqCst);
        Some(self.0.to_string())
    }
}

fn dt(d: u32, h: u32, m: u32, s: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2025, 1, d)
        .expect("f")
        .and_hms_opt(h, m, s)
        .expect("h")
}

/// `n` CFDI repartidos cada 7 minutos desde el día 10 (varios días si n es grande).
fn cfdis(n: u32) -> Vec<Cfdi> {
    (0..n)
        .map(|i| Cfdi {
            uuid: format!("{:08X}-0000-0000-0000-{:012X}", i + 1, i + 1),
            fecha: dt(10, 0, 0, 0) + Duration::minutes(i64::from(i) * 7),
        })
        .collect()
}

fn opciones() -> Opciones {
    Opciones {
        espera_recuperar: std::time::Duration::from_millis(5),
        intentos_recuperar: 5,
        pausa: std::time::Duration::from_millis(0),
        paralelo: 4,
        pausa_xml: std::time::Duration::from_millis(0),
        con_pdf: false,
        cancelar: None,
    }
}

async fn total_uuids(zips: &[(TipoPortal, String, std::path::PathBuf)]) -> Vec<String> {
    let mut v = vec![];
    for (_, _, p) in zips {
        let (rows, errs, _) = leer_zip_meta(p).expect("zip");
        assert!(errs.is_empty(), "{errs:?}");
        v.extend(rows.into_iter().map(|r| r.uuid));
    }
    v.sort();
    v
}

#[tokio::test]
async fn login_parte_rangos_y_baja_todo_con_tope() {
    // 60 CFDI el mismo día con tope de 8 por consulta: obliga a partir varias veces.
    let m = MockPortal::start(cfdis(60), 8).await;
    let mut c = PortalClient::new(PortalUrls::unico(&m.url())).expect("cliente");
    let cap = Captcha(CAPTCHA_OK, 0.into());
    c.login("AAA010101AAA", CIEC_OK, &cap).await.expect("login");
    assert!(c.sesion_abierta);

    let out = tempfile::tempdir().expect("tmp");
    let res = descargar_meta(
        &c,
        &[TipoPortal::Emitidos],
        dt(1, 0, 0, 0),
        NaiveDate::from_ymd_opt(2025, 1, 31)
            .expect("f")
            .and_hms_opt(23, 59, 59)
            .expect("h"),
        out.path(),
        &opciones(),
        &|_| {},
    )
    .await
    .expect("descarga");
    assert!(res.sin_resolver.is_empty());
    assert!(
        res.particiones > 1,
        "debió partir el rango: {}",
        res.particiones
    );
    assert!(res.descargas_pendientes.is_empty());
    let uuids = total_uuids(&res.zips).await;
    assert_eq!(uuids.len(), 60, "ni faltan ni se duplican");
    let mut unicos = uuids.clone();
    unicos.dedup();
    assert_eq!(unicos.len(), 60);
    c.logout().await;
    assert!(!m.state.lock().expect("lock").sesion);
}

#[tokio::test]
async fn recibidos_mes_completo_es_una_sola_consulta_con_dia_cero() {
    let m = MockPortal::start(cfdis(5), 500).await;
    let mut c = PortalClient::new(PortalUrls::unico(&m.url())).expect("cliente");
    c.login("AAA010101AAA", CIEC_OK, &Captcha(CAPTCHA_OK, 0.into()))
        .await
        .expect("login");
    let out = tempfile::tempdir().expect("tmp");
    let res = descargar_meta(
        &c,
        &[TipoPortal::Recibidos],
        dt(1, 0, 0, 0),
        dt(31, 23, 59, 59),
        out.path(),
        &opciones(),
        &|_| {},
    )
    .await
    .expect("d");
    assert_eq!(res.consultas, 1, "un mes completo no se parte en días");
    assert_eq!(total_uuids(&res.zips).await.len(), 5);
}

#[tokio::test]
async fn recibidos_consulta_un_dia_a_la_vez() {
    let mut v = cfdis(5);
    v.push(Cfdi {
        uuid: "FFFFFFFF-0000-0000-0000-000000000001".into(),
        fecha: dt(12, 9, 0, 0),
    });
    let m = MockPortal::start(v, 500).await;
    let mut c = PortalClient::new(PortalUrls::unico(&m.url())).expect("cliente");
    c.login("AAA010101AAA", CIEC_OK, &Captcha(CAPTCHA_OK, 0.into()))
        .await
        .expect("login");
    let out = tempfile::tempdir().expect("tmp");
    let res = descargar_meta(
        &c,
        &[TipoPortal::Recibidos],
        dt(10, 0, 0, 0),
        dt(13, 23, 59, 59),
        out.path(),
        &opciones(),
        &|_| {},
    )
    .await
    .expect("d");
    assert_eq!(total_uuids(&res.zips).await.len(), 6);
    let b = m.state.lock().expect("lock").busquedas.clone();
    assert!(
        b.iter().all(|(a, z)| a.date() == z.date()),
        "cada consulta de recibidos es de un solo día: {b:?}"
    );
    assert_eq!(res.vacias, 2, "días 11 y 13 sin comprobantes");
}

#[tokio::test]
async fn captcha_rechazado_se_reintenta() {
    let m = MockPortal::start(vec![], 500).await;
    m.state.lock().expect("lock").captcha_mal_primero = true;
    let mut c = PortalClient::new(PortalUrls::unico(&m.url())).expect("cliente");
    let cap = Captcha(CAPTCHA_OK, 0.into());
    c.login("AAA010101AAA", CIEC_OK, &cap)
        .await
        .expect("login tras reintento");
    assert_eq!(
        cap.1.load(Ordering::SeqCst),
        2,
        "se pidió el captcha dos veces"
    );
}

#[tokio::test]
async fn contrasena_incorrecta_y_captcha_cancelado() {
    let m = MockPortal::start(vec![], 500).await;
    let mut c = PortalClient::new(PortalUrls::unico(&m.url())).expect("cliente");
    let e = c
        .login("AAA010101AAA", "mal", &Captcha(CAPTCHA_OK, 0.into()))
        .await
        .expect_err("debe fallar");
    assert!(matches!(e, PortalError::Credenciales), "{e:?}");

    struct Nada;
    #[async_trait]
    impl CaptchaResolver for Nada {
        async fn resolver(&self, _: &[u8], _: u32) -> Option<String> {
            None
        }
    }
    let e = c
        .login("AAA010101AAA", CIEC_OK, &Nada)
        .await
        .expect_err("cancelado");
    assert!(matches!(e, PortalError::Cancelado), "{e:?}");
}

#[tokio::test]
async fn importa_a_mysql_idempotente() {
    let Ok(dsn) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL no definido: prueba omitida");
        return;
    };
    let admin = sat_core::db::connect(&dsn, 2).await.expect("admin");
    let db = format!("t_{:x}", rand::random::<u64>());
    sqlx::query(&format!("CREATE DATABASE {db}"))
        .execute(&admin)
        .await
        .expect("create");
    let pool = sat_core::db::connect(&format!("{}/{db}", dsn.rsplit_once('/').expect("dsn").0), 4)
        .await
        .expect("pool");
    sat_core::db::migrate(&pool).await.expect("migrate");
    let cid = sat_core::repo::contribuyente_create(&pool, "AAA010101AAA", "Prueba")
        .await
        .expect("c");

    let m = MockPortal::start(cfdis(20), 8).await;
    let mut c = PortalClient::new(PortalUrls::unico(&m.url())).expect("cliente");
    c.login("AAA010101AAA", CIEC_OK, &Captcha(CAPTCHA_OK, 0.into()))
        .await
        .expect("login");
    let out = tempfile::tempdir().expect("tmp");
    let (a, b) = (dt(1, 0, 0, 0), dt(31, 23, 59, 59));
    let res = descargar_meta(
        &c,
        &[TipoPortal::Emitidos],
        a,
        b,
        out.path(),
        &opciones(),
        &|_| {},
    )
    .await
    .expect("d");
    let n1 =
        sat_core::portal::sync::importar_resultado(&pool, cid, "AAA010101AAA", a, b, &res.zips)
            .await
            .expect("imp");
    assert_eq!(n1, 20);
    // Segunda corrida del mismo periodo: no importa ni duplica nada.
    let n2 =
        sat_core::portal::sync::importar_resultado(&pool, cid, "AAA010101AAA", a, b, &res.zips)
            .await
            .expect("reimp");
    assert_eq!(n2, 0);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cfdi")
        .fetch_one(&pool)
        .await
        .expect("n");
    assert_eq!(n, 20);
    let canal: String = sqlx::query_scalar("SELECT canal FROM solicitudes LIMIT 1")
        .fetch_one(&pool)
        .await
        .expect("canal");
    assert_eq!(canal, "portal");
    pool.close().await;
    sqlx::query(&format!("DROP DATABASE {db}"))
        .execute(&admin)
        .await
        .expect("drop");
}

#[tokio::test]
async fn xml_por_comprobante_con_cuota_y_reanudacion() {
    let m = MockPortal::start(cfdis(10), 500).await;
    m.state.lock().expect("lock").cuota_xml = Some(4);
    let mut c = PortalClient::new(PortalUrls::unico(&m.url())).expect("cliente");
    c.login("AAA010101AAA", CIEC_OK, &Captcha(CAPTCHA_OK, 0.into()))
        .await
        .expect("login");
    let out = tempfile::tempdir().expect("tmp");
    let (d, h) = (dt(1, 0, 0, 0), dt(31, 23, 59, 59));

    // Día 1: la cuota corta a los 4 XML y se conservan.
    let r1 = descargar_xml(
        &c,
        &[TipoPortal::Emitidos],
        d,
        h,
        out.path(),
        &opciones(),
        &|_| {},
    )
    .await
    .expect("xml1");
    assert!(r1.cuota_agotada);
    assert_eq!(r1.xmls.len(), 4);

    // Día 2: sin cuota; reanuda sin repetir los 4 ya bajados.
    m.state.lock().expect("lock").cuota_xml = None;
    let antes = m.state.lock().expect("lock").xml_servidos;
    let r2 = descargar_xml(
        &c,
        &[TipoPortal::Emitidos],
        d,
        h,
        out.path(),
        &opciones(),
        &|_| {},
    )
    .await
    .expect("xml2");
    assert!(!r2.cuota_agotada);
    assert_eq!(r2.xmls.len(), 10);
    assert_eq!(r2.ya_existian, 4);
    assert_eq!(
        m.state.lock().expect("lock").xml_servidos - antes,
        6,
        "solo pide los que faltaban"
    );
    assert!(r2.fallidos.is_empty());
}

#[tokio::test]
async fn un_fallo_deja_diagnostico_sin_contrasena() {
    let m = MockPortal::start(cfdis(3), 500).await;
    m.state.lock().expect("lock").cuota_xml = Some(0);
    let diag = tempfile::tempdir().expect("tmp");
    let mut c = PortalClient::new(PortalUrls::unico(&m.url()))
        .expect("cliente")
        .con_diagnostico(diag.path().to_path_buf());
    c.login("AAA010101AAA", CIEC_OK, &Captcha(CAPTCHA_OK, 0.into()))
        .await
        .expect("login");
    let out = tempfile::tempdir().expect("tmp");
    let r = descargar_xml(
        &c,
        &[TipoPortal::Emitidos],
        dt(1, 0, 0, 0),
        dt(31, 23, 59, 59),
        out.path(),
        &opciones(),
        &|_| {},
    )
    .await
    .expect("xml");
    assert!(r.cuota_agotada);
    let carpetas: Vec<_> = std::fs::read_dir(diag.path())
        .expect("dir")
        .flatten()
        .collect();
    assert!(!carpetas.is_empty(), "debe volcar un diagnóstico");
    let d = carpetas[0].path();
    assert!(d
        .file_name()
        .expect("n")
        .to_string_lossy()
        .contains("cuota_xml"));
    let hist = std::fs::read_to_string(d.join("historial.txt")).expect("historial");
    assert!(
        hist.contains("RecuperaCfdi") && hist.contains("Ecom_User_ID"),
        "{hist}"
    );
    assert!(
        !hist.contains(CIEC_OK),
        "el historial no debe contener la contraseña"
    );
    assert!(d.join("respuesta.bin").exists());
}

async fn pool_de_pruebas() -> Option<sqlx::MySqlPool> {
    let dsn = std::env::var("DATABASE_URL").ok()?;
    let admin = sat_core::db::connect(&dsn, 2).await.expect("admin");
    let db = format!("t_{:x}", rand::random::<u64>());
    sqlx::query(&format!("CREATE DATABASE {db}"))
        .execute(&admin)
        .await
        .expect("create");
    let pool = sat_core::db::connect(&format!("{}/{db}", dsn.rsplit_once('/').expect("dsn").0), 4)
        .await
        .expect("pool");
    sat_core::db::migrate(&pool).await.expect("migrate");
    Some(pool)
}

async fn crear_contribuyente(pool: &sqlx::MySqlPool) -> i64 {
    sat_core::repo::contribuyente_create(pool, "AAA010101AAA", "Prueba")
        .await
        .expect("c")
}

#[tokio::test]
async fn pdf_opcional_junto_al_xml() {
    let m = MockPortal::start(cfdis(3), 500).await;
    let mut c = PortalClient::new(PortalUrls::unico(&m.url())).expect("cliente");
    c.login("AAA010101AAA", CIEC_OK, &Captcha(CAPTCHA_OK, 0.into()))
        .await
        .expect("login");
    let out = tempfile::tempdir().expect("tmp");
    let op = Opciones {
        con_pdf: true,
        ..opciones()
    };
    let r = descargar_xml(
        &c,
        &[TipoPortal::Emitidos],
        dt(1, 0, 0, 0),
        dt(31, 23, 59, 59),
        out.path(),
        &op,
        &|_| {},
    )
    .await
    .expect("xml");
    // La pasada de XML no baja PDF: solo los deja pendientes, para gastar primero la cuota en lo fiscal.
    assert_eq!((r.xmls.len(), r.pendientes_pdf.len()), (3, 3));
    assert!(!r.xmls[0].2.with_extension("pdf").exists());
    let p = descargar_pdfs(&c, &r.pendientes_pdf, &op, &|_| {}).await;
    assert_eq!((p.bajados, p.fallidos, p.cuota), (3, 0, None));
    let pdf = std::fs::read(r.xmls[0].2.with_extension("pdf")).expect("pdf");
    assert!(pdf.starts_with(b"%PDF"));
    // Sin la opción no se pide ningún PDF.
    let out2 = tempfile::tempdir().expect("tmp");
    let r2 = descargar_xml(
        &c,
        &[TipoPortal::Emitidos],
        dt(1, 0, 0, 0),
        dt(31, 23, 59, 59),
        out2.path(),
        &opciones(),
        &|_| {},
    )
    .await
    .expect("xml");
    assert!(r2.pendientes_pdf.is_empty());
}

#[tokio::test]
async fn xml_se_importa_a_cfdi() {
    let Some(pool) = pool_de_pruebas().await else {
        return eprintln!("omitido: sin DATABASE_URL");
    };
    let m = MockPortal::start(cfdis(3), 500).await;
    let mut c = PortalClient::new(PortalUrls::unico(&m.url())).expect("cliente");
    c.login("AAA010101AAA", CIEC_OK, &Captcha(CAPTCHA_OK, 0.into()))
        .await
        .expect("login");
    let out = tempfile::tempdir().expect("tmp");
    let (d, h) = (dt(1, 0, 0, 0), dt(31, 23, 59, 59));
    let r = descargar_xml(
        &c,
        &[TipoPortal::Emitidos],
        d,
        h,
        out.path(),
        &opciones(),
        &|_| {},
    )
    .await
    .expect("xml");
    let cid = crear_contribuyente(&pool).await;
    let n = importar_xml(&pool, cid, "AAA010101AAA", d, h, out.path(), &r.xmls)
        .await
        .expect("importa");
    assert_eq!(n, 3);
    let (canal, fam): (String, String) = sqlx::query_as("SELECT CAST(canal AS CHAR), CAST(familia AS CHAR) FROM solicitudes WHERE contribuyente_id = ? ORDER BY id DESC LIMIT 1").bind(cid).fetch_one(&pool).await.expect("sol");
    assert_eq!((canal.as_str(), fam.as_str()), ("portal", "CFDI"));
}
