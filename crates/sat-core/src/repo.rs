//! Acceso a datos: contribuyentes, credenciales CSD, solicitudes y paquetes (F2.1, F2.2).
use crate::db::{Db, IdInsertado};
use crate::en_db;
use crate::error::EngineError;
use sqlx::Row;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Contribuyente {
    pub id: i64,
    pub rfc: String,
    pub nombre: String,
    pub activo: bool,
}

pub async fn contribuyente_create(db: &Db, rfc: &str, nombre: &str) -> Result<i64, EngineError> {
    let rfc = rfc.trim().to_uppercase();
    if !(12..=13).contains(&rfc.len()) {
        return Err(EngineError::Invalid(format!("RFC inválido: '{rfc}'")));
    }
    en_db!(db, |p| {
        Ok(
            sqlx::query("INSERT INTO contribuyentes (rfc, nombre) VALUES (?, ?)")
                .bind(&rfc)
                .bind(nombre)
                .execute(p)
                .await?
                .id_insertado(),
        )
    })
}

pub async fn contribuyente_list(
    db: &Db,
    buscar: Option<&str>,
) -> Result<Vec<Contribuyente>, EngineError> {
    let like = format!("%{}%", buscar.unwrap_or(""));
    en_db!(db, |p| {
        sqlx::query("SELECT id, rfc, nombre, activo FROM contribuyentes WHERE rfc LIKE ? OR nombre LIKE ? ORDER BY rfc")
            .bind(&like)
            .bind(&like)
            .fetch_all(p)
            .await?
            .iter()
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
    })
}

pub async fn contribuyente_delete(db: &Db, id: i64) -> Result<bool, EngineError> {
    en_db!(db, |p| {
        Ok(sqlx::query("DELETE FROM contribuyentes WHERE id = ?")
            .bind(id)
            .execute(p)
            .await?
            .rows_affected()
            > 0)
    })
}

pub async fn contribuyente_rfc(db: &Db, id: i64) -> Result<String, EngineError> {
    let rfc: Option<String> = en_db!(db, |p| {
        sqlx::query("SELECT rfc FROM contribuyentes WHERE id = ?")
            .bind(id)
            .fetch_optional(p)
            .await?
            .map(|r| r.try_get("rfc"))
            .transpose()?
    });
    rfc.ok_or_else(|| EngineError::Invalid(format!("contribuyente {id} no existe")))
}
