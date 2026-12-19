#![allow(clippy::expect_used)]
//! Requiere MySQL: `DATABASE_URL=mysql://… cargo test -p sat-core --test db`.
//! Sin la variable, los tests se omiten.
use sat_core::db;

#[tokio::test]
async fn migrate_is_idempotent_and_params_override() {
    let Ok(dsn) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL no definida; test omitido");
        return;
    };
    let pool = db::connect(&dsn, 2).await.expect("connect");
    db::migrate(&pool).await.expect("migrate 1");
    db::migrate(&pool).await.expect("migrate 2 (idempotente)");

    db::param_set(&pool, "poll_interval_secs", None, &300u64)
        .await
        .expect("set app");
    assert_eq!(
        db::param_get::<u64>(&pool, "poll_interval_secs", None)
            .await
            .expect("get"),
        Some(300)
    );
    sqlx::query("INSERT IGNORE INTO contribuyentes (id, rfc) VALUES (999001, 'TEST010101AAA')")
        .execute(&pool)
        .await
        .expect("seed");
    db::param_set(&pool, "poll_interval_secs", Some(999001), &60u64)
        .await
        .expect("set contrib");
    assert_eq!(
        db::param_get::<u64>(&pool, "poll_interval_secs", Some(999001))
            .await
            .expect("get"),
        Some(60)
    );
    assert_eq!(
        db::param_get::<u64>(&pool, "poll_interval_secs", None)
            .await
            .expect("get"),
        Some(300)
    );
}
