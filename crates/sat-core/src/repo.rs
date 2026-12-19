//! Acceso a datos: contribuyentes, credenciales CSD, solicitudes y paquetes (F2.1, F2.2).
use crate::error::EngineError;
use sqlx::mysql::MySqlPool;
use sqlx::Row;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Contribuyente {
    pub id: i64,
    pub rfc: String,
    pub nombre: String,
    pub activo: bool,
}

pub async fn contribuyente_create(
    pool: &MySqlPool,
    rfc: &str,
    nombre: &str,
) -> Result<i64, EngineError> {
    let rfc = rfc.trim().to_uppercase();
    if !(12..=13).contains(&rfc.len()) {
        return Err(EngineError::Invalid(format!("RFC inválido: '{rfc}'")));
    }
    let r = sqlx::query("INSERT INTO contribuyentes (rfc, nombre) VALUES (?, ?)")
        .bind(&rfc)
        .bind(nombre)
        .execute(pool)
        .await?;
    Ok(r.last_insert_id() as i64)
}

pub async fn contribuyente_list(
    pool: &MySqlPool,
    buscar: Option<&str>,
) -> Result<Vec<Contribuyente>, EngineError> {
    let like = format!("%{}%", buscar.unwrap_or(""));
    let rows = sqlx::query("SELECT id, rfc, nombre, activo FROM contribuyentes WHERE rfc LIKE ? OR nombre LIKE ? ORDER BY rfc")
        .bind(&like)
        .bind(&like)
        .fetch_all(pool)
        .await?;
    rows.iter()
        .map(|r| {
            Ok(Contribuyente {
                id: r.try_get("id")?,
                rfc: r.try_get("rfc")?,
                nombre: r.try_get("nombre")?,
                activo: r.try_get("activo")?,
            })
        })
        .collect::<Result<_, sqlx::Error>>()
        .map_err(Into::into)
}

pub async fn contribuyente_delete(pool: &MySqlPool, id: i64) -> Result<bool, EngineError> {
    Ok(sqlx::query("DELETE FROM contribuyentes WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

pub async fn contribuyente_rfc(pool: &MySqlPool, id: i64) -> Result<String, EngineError> {
    let r = sqlx::query("SELECT rfc FROM contribuyentes WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    match r {
        Some(r) => Ok(r.try_get("rfc")?),
        None => Err(EngineError::Invalid(format!(
            "contribuyente {id} no existe"
        ))),
    }
}
