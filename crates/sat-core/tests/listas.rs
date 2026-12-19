#![allow(clippy::expect_used, clippy::unwrap_used)]
//! Listados del SAT: descarga (simulada, Latin-1), importación idempotente y cruce por RFC emisor.
use sat_core::listas::{descargar_y_actualizar, emisores_en_listas, Lista};
use wiremock::matchers::path;
use wiremock::{Mock, MockServer, ResponseTemplate};

fn latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| c as u8).collect()
}

const V1: &str = "Información actualizada al 30 de noviembre de 2026,,,,,,\nListado completo,,,,,,\n\
No,RFC,Nombre del Contribuyente,Situación del contribuyente,Publicación página SAT presuntos,Publicación página SAT definitivos,Publicación página SAT desvirtuados\n\
1,ZZT160801AR0,ZIG ZAG TRANSPORTES ÑANDÚ,Definitivo,14/07/2025,19/03/2026,\n\
2,AAA091014835,AQUAERIS,Desvirtuado,01/01/2017,,13/10/2017\n\
3,EPI100101EP1,EPISODIOS SA,Definitivo,18/02/2026,23/10/2026,\n\
4,EPI100101EP1,EPISODIOS SA,Sentencia Favorable,04/12/2018,,\n";

const V2: &str = "Información actualizada al 31 de diciembre de 2026,,,,,,\nListado completo,,,,,,\n\
No,RFC,Nombre del Contribuyente,Situación del contribuyente,Publicación página SAT presuntos,Publicación página SAT definitivos,Publicación página SAT desvirtuados\n\
1,ZZT160801AR0,ZIG ZAG TRANSPORTES ÑANDÚ,Definitivo,14/07/2025,19/03/2026,\n";

async fn pool() -> Option<(sqlx::MySqlPool, sqlx::MySqlPool, String)> {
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
    Some((pool, admin, db))
}

async fn cfdi(pool: &sqlx::MySqlPool, cid: i64, uuid: &str, emisor: &str, fecha: &str) {
    sqlx::query(
        "INSERT INTO cfdi (uuid, s_rfc_emisor, s_nombre_emisor, s_rfc_receptor, d_fecha_emision, d_total, i_estado_comprobante, b_descargado, contribuyente_id) \
         VALUES (?, ?, 'Emisor', 'AAA010101AAA', ?, 100.00, 1, 0, ?)",
    )
    .bind(uuid)
    .bind(emisor)
    .bind(fecha)
    .bind(cid)
    .execute(pool)
    .await
    .expect("cfdi");
}

#[tokio::test]
async fn descarga_importa_cruza_y_reemplaza() {
    let Some((pool, admin, db)) = pool().await else {
        eprintln!("DATABASE_URL no definido: prueba omitida");
        return;
    };
    let cid = sat_core::repo::contribuyente_create(&pool, "AAA010101AAA", "Prueba")
        .await
        .expect("c");
    let srv = MockServer::start().await;
    Mock::given(path("/69b.csv"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(latin1(V1)))
        .up_to_n_times(2)
        .mount(&srv)
        .await;
    let url = format!("{}/69b.csv", srv.uri());

    let r = descargar_y_actualizar(&pool, Lista::Art69B, Some(&url))
        .await
        .expect("1ª");
    assert_eq!((r.registros, r.cambiado), (4, true));
    assert_eq!(
        r.fecha_corte.as_deref(),
        Some("Información actualizada al 30 de noviembre de 2026")
    );
    let nombre: String =
        sqlx::query_scalar("SELECT nombre FROM listas_negras WHERE rfc='ZZT160801AR0'")
            .fetch_one(&pool)
            .await
            .expect("n");
    assert_eq!(
        nombre, "ZIG ZAG TRANSPORTES ÑANDÚ",
        "Latin-1 bien decodificado"
    );

    // Mismo archivo: no cambia nada.
    let r = descargar_y_actualizar(&pool, Lista::Art69B, Some(&url))
        .await
        .expect("2ª");
    assert!(!r.cambiado);

    // Cruce: emitido antes y después de la publicación del presunto; uno desvirtuado; uno limpio.
    cfdi(
        &pool,
        cid,
        "00000000-0000-0000-0000-000000000001",
        "ZZT160801AR0",
        "2025-08-01 10:00:00",
    )
    .await;
    cfdi(
        &pool,
        cid,
        "00000000-0000-0000-0000-000000000002",
        "ZZT160801AR0",
        "2025-01-01 10:00:00",
    )
    .await;
    cfdi(
        &pool,
        cid,
        "00000000-0000-0000-0000-000000000003",
        "AAA091014835",
        "2025-01-01 10:00:00",
    )
    .await;
    cfdi(
        &pool,
        cid,
        "00000000-0000-0000-0000-000000000004",
        "LIM010101LIM",
        "2025-01-01 10:00:00",
    )
    .await;
    cfdi(
        &pool,
        cid,
        "00000000-0000-0000-0000-000000000005",
        "EPI100101EP1",
        "2026-11-01 10:00:00",
    )
    .await;
    let t = emisores_en_listas(&pool, Some(cid)).await.expect("cruce");
    assert_eq!(
        t.rows.len(),
        4,
        "el emisor limpio no aparece y el de varios episodios sale una sola vez"
    );
    let col = |n: &str| t.headers.iter().position(|h| h == n).expect("col");
    assert_eq!(t.rows[0][col("alerta")], "Alta");
    let desde = |uuid_fin: &str| {
        t.rows
            .iter()
            .find(|r| r[col("uuid")].ends_with(uuid_fin))
            .expect("fila")[col("emitido_desde_publicacion")]
        .clone()
    };
    assert_eq!(desde("001"), "Sí");
    assert_eq!(desde("002"), "No");
    assert_eq!(
        t.rows.last().expect("última")[col("alerta")],
        "Sin efecto",
        "desvirtuado al final"
    );
    let epi = t
        .rows
        .iter()
        .find(|r| r[col("uuid")].ends_with("005"))
        .expect("episodios");
    assert_eq!(
        (epi[col("alerta")].as_str(), epi[col("episodios")].as_str()),
        ("Alta", "2"),
        "cuenta el episodio vigente (definitivo 2026), no la sentencia de 2018"
    );
    assert!(
        emisores_en_listas(&pool, Some(cid + 99))
            .await
            .expect("otro")
            .rows
            .is_empty(),
        "filtra por contribuyente"
    );

    // Archivo nuevo sin el desvirtuado: la lista se reemplaza completa.
    srv.reset().await;
    Mock::given(path("/69b.csv"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(latin1(V2)))
        .mount(&srv)
        .await;
    let r = descargar_y_actualizar(&pool, Lista::Art69B, Some(&url))
        .await
        .expect("3ª");
    assert_eq!((r.registros, r.cambiado), (1, true));
    assert_eq!(
        emisores_en_listas(&pool, Some(cid))
            .await
            .expect("cruce2")
            .rows
            .len(),
        2,
        "quedan los dos CFDI de ZZT"
    );

    // Un archivo vacío o roto no borra la lista vigente.
    srv.reset().await;
    Mock::given(path("/69b.csv"))
        .respond_with(ResponseTemplate::new(200).set_body_string("a,b\n1,2\n"))
        .mount(&srv)
        .await;
    assert!(descargar_y_actualizar(&pool, Lista::Art69B, Some(&url))
        .await
        .is_err());
    assert_eq!(
        emisores_en_listas(&pool, Some(cid))
            .await
            .expect("cruce3")
            .rows
            .len(),
        2,
        "se conserva la lista anterior"
    );

    pool.close().await;
    sqlx::query(&format!("DROP DATABASE {db}"))
        .execute(&admin)
        .await
        .expect("drop");
}
