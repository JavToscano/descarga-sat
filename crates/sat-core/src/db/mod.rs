//! Conexión MySQL, migraciones y parámetros tipados (F0.2, F0.3).
use crate::error::DbError;
use serde::{de::DeserializeOwned, Serialize};
use sqlx::mysql::{MySqlPool, MySqlPoolOptions};
use sqlx::Row;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

pub async fn connect(dsn: &str, max_conns: u32) -> Result<MySqlPool, DbError> {
    Ok(MySqlPoolOptions::new()
        .max_connections(max_conns)
        .connect(dsn)
        .await?)
}

/// Idempotente: re-ejecutar no falla.
pub async fn migrate(pool: &MySqlPool) -> Result<(), DbError> {
    MIGRATOR.run(pool).await?;
    Ok(())
}

/// `contribuyente_id = None` → alcance APP. El override por contribuyente gana.
pub async fn param_get<T: DeserializeOwned>(
    pool: &MySqlPool,
    clave: &str,
    contribuyente_id: Option<i64>,
) -> Result<Option<T>, DbError> {
    let ids: Vec<i64> = match contribuyente_id {
        Some(id) => vec![id, 0],
        None => vec![0],
    };
    for id in ids {
        let row = sqlx::query("SELECT CAST(valor AS CHAR) AS v FROM parametros WHERE clave = ? AND contribuyente_id = ?")
            .bind(clave)
            .bind(id)
            .fetch_optional(pool)
            .await?;
        if let Some(r) = row {
            let s: String = r.try_get("v")?;
            let v = serde_json::from_str(&s)
                .map_err(|e| DbError::Param(clave.into(), e.to_string()))?;
            return Ok(Some(v));
        }
    }
    Ok(None)
}

pub async fn param_set<T: Serialize>(
    pool: &MySqlPool,
    clave: &str,
    contribuyente_id: Option<i64>,
    valor: &T,
) -> Result<(), DbError> {
    let json =
        serde_json::to_string(valor).map_err(|e| DbError::Param(clave.into(), e.to_string()))?;
    let (id, alcance) = match contribuyente_id {
        Some(id) => (id, "CONTRIBUYENTE"),
        None => (0, "APP"),
    };
    sqlx::query(
        "INSERT INTO parametros (clave, contribuyente_id, valor, alcance) VALUES (?, ?, CAST(? AS JSON), ?) \
         ON DUPLICATE KEY UPDATE valor = VALUES(valor)",
    )
    .bind(clave)
    .bind(id)
    .bind(json)
    .bind(alcance)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn audit(
    pool: &MySqlPool,
    nivel: &str,
    entidad: &str,
    entidad_id: Option<&str>,
    mensaje: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO audit_trail (nivel, entidad, entidad_id, mensaje) VALUES (?, ?, ?, ?)",
    )
    .bind(nivel)
    .bind(entidad)
    .bind(entidad_id)
    .bind(mensaje)
    .execute(pool)
    .await?;
    Ok(())
}

/// Prueba un DSN (pantalla de configuración): conecta y ejecuta `SELECT 1`.
pub async fn probar_dsn(dsn: &str) -> Result<(), DbError> {
    let pool = connect(dsn, 1).await?;
    sqlx::query("SELECT 1").execute(&pool).await?;
    pool.close().await;
    Ok(())
}

/// Cambia de base sin reiniciar: conecta al DSN nuevo, migra y devuelve el pool listo.
pub async fn cambiar_dsn(dsn: &str, max_conns: u32) -> Result<MySqlPool, DbError> {
    let pool = connect(dsn, max_conns).await?;
    migrate(&pool).await?;
    Ok(pool)
}
