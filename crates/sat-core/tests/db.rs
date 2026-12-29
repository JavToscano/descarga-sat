#![allow(clippy::expect_used)]
//! Base de datos en SQLite y, con `DATABASE_URL`, también en MySQL.
mod common;

use sat_core::{db, en_db, repo};

#[tokio::test]
async fn migrate_is_idempotent_and_params_override() {
    for base in common::bases().await {
        let d = &base.db;
        db::migrate(d).await.expect("migrate 2 (idempotente)");

        db::param_set(d, "poll_interval_secs", None, &200u64)
            .await
            .expect("set app");
        db::param_set(d, "poll_interval_secs", None, &300u64)
            .await
            .expect("sobrescribe");
        let cid = repo::contribuyente_create(d, "TEST010101AAA", "Prueba")
            .await
            .expect("seed");
        db::param_set(d, "poll_interval_secs", Some(cid), &60u64)
            .await
            .expect("set contrib");
        let leer = |c| db::param_get::<u64>(d, "poll_interval_secs", c);
        assert_eq!(leer(Some(cid)).await.expect("get"), Some(60));
        assert_eq!(leer(None).await.expect("get"), Some(300));
        db::audit(d, "INFO", "prueba", None, "hola")
            .await
            .expect("audit");
        base.cerrar().await;
    }
}

#[tokio::test]
async fn contribuyentes_duplicado_referencia_y_totales() {
    for base in common::bases().await {
        let d = &base.db;
        let cid = repo::contribuyente_create(d, "AAA010101AAA", "Abarrotes")
            .await
            .expect("alta");
        let e = repo::contribuyente_create(d, "aaa010101aaa", "Otra vez")
            .await
            .expect_err("duplicado");
        assert!(e.es_duplicado(), "{e}");
        assert_eq!(
            repo::contribuyente_list(d, Some("abarr"))
                .await
                .expect("lista")
                .len(),
            1
        );
        en_db!(d, |p| {
            sqlx::query(
                "INSERT INTO solicitudes (contribuyente_id, id_local, i_tipo_tarea, s_tipo_tarea, familia, rfc_solicitante, fecha_ini, fecha_fin) \
                 VALUES (?, 'x', 4, 'CFDI', 'CFDI', 'AAA010101AAA', '2026-01-01 00:00:00', '2026-01-31 23:59:59')",
            )
            .bind(cid)
            .execute(p)
            .await
            .expect("solicitud");
            for (uuid, total) in [("U1", "0.10"), ("U2", "0.20"), ("U3", "1160.00")] {
                sqlx::query("INSERT INTO cfdi (uuid, d_total, contribuyente_id) VALUES (?, ?, ?)")
                    .bind(uuid)
                    .bind(total)
                    .bind(cid)
                    .execute(p)
                    .await
                    .expect("cfdi");
            }
        });
        let e = repo::contribuyente_delete(d, cid)
            .await
            .expect_err("tiene solicitudes");
        assert!(e.es_referencia(), "{e}");
        let t = sat_core::reportes::resumen(d).await.expect("resumen");
        assert_eq!(t.rows[0].last().map(String::as_str), Some("1160.30"));
        let t = sat_core::reportes::solicitudes(d, &Default::default())
            .await
            .expect("solicitudes");
        assert_eq!(t.rows.len(), 1);
        base.cerrar().await;
    }
}
