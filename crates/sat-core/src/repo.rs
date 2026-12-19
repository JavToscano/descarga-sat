//! Acceso a datos: contribuyentes, credenciales CSD, solicitudes y paquetes (F2.1, F2.2).
use crate::config::AppDirs;
use crate::crypto::{pfx::build_csd, secrets};
use crate::error::EngineError;
use chrono::{DateTime, NaiveDateTime};
use sqlx::mysql::MySqlPool;
use sqlx::Row;
use std::path::Path;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Contribuyente {
    pub id: i64,
    pub rfc: String,
    pub nombre: String,
    pub activo: bool,
}

pub async fn contribuyente_create(pool: &MySqlPool, rfc: &str, nombre: &str) -> Result<i64, EngineError> {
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

pub async fn contribuyente_list(pool: &MySqlPool, buscar: Option<&str>) -> Result<Vec<Contribuyente>, EngineError> {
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
    Ok(sqlx::query("DELETE FROM contribuyentes WHERE id = ?").bind(id).execute(pool).await?.rows_affected() > 0)
}

pub async fn contribuyente_rfc(pool: &MySqlPool, id: i64) -> Result<String, EngineError> {
    let r = sqlx::query("SELECT rfc FROM contribuyentes WHERE id = ?").bind(id).fetch_optional(pool).await?;
    match r {
        Some(r) => Ok(r.try_get("rfc")?),
        None => Err(EngineError::Invalid(format!("contribuyente {id} no existe"))),
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct CsdImportado {
    pub rfc: String,
    pub vencido: bool,
    pub pfx_path: std::path::PathBuf,
}

/// Wizard CSD (F2.2): valida CER/KEY, exige que el RFC del certificado coincida con el
/// contribuyente, guarda el PFX en app-data y la contraseña en el keyring (nunca en MySQL).
/// Un CSD vencido se importa igual pero `vencido = true` para que la UI pida confirmación.
pub async fn csd_importar(
    pool: &MySqlPool,
    dirs: &AppDirs,
    contribuyente_id: i64,
    cer: &Path,
    key: &Path,
    password: &str,
) -> Result<CsdImportado, EngineError> {
    let rfc = contribuyente_rfc(pool, contribuyente_id).await?;
    let csd = build_csd(&std::fs::read(cer)?, &std::fs::read(key)?, password)?;
    if csd.info.rfc != rfc {
        return Err(EngineError::Invalid(format!(
            "El certificado pertenece a {} y no al contribuyente {rfc}",
            csd.info.rfc
        )));
    }
    let asunto = hex::encode(&csd.info.sha1);
    let pfx_path = dirs.pfx(&rfc, &asunto);
    if let Some(d) = pfx_path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&pfx_path, &csd.pfx)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&pfx_path, std::fs::Permissions::from_mode(0o600))?;
    }
    let kr = secrets::keyring_user(contribuyente_id, &asunto);
    secrets::keyring_set(&kr, password)?;
    let ts = |t: i64| DateTime::from_timestamp(t, 0).map(|d| d.naive_utc()).unwrap_or_default();
    sqlx::query(
        "INSERT INTO credenciales_csd (contribuyente_id, asunto, serial, not_before, not_after, issuer, pfx_path, keyring_ref) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
         ON DUPLICATE KEY UPDATE serial=VALUES(serial), not_before=VALUES(not_before), not_after=VALUES(not_after), \
         issuer=VALUES(issuer), pfx_path=VALUES(pfx_path), keyring_ref=VALUES(keyring_ref)",
    )
    .bind(contribuyente_id)
    .bind(&asunto)
    .bind(&csd.info.serial)
    .bind(ts(csd.info.not_before_ts))
    .bind(ts(csd.info.not_after_ts))
    .bind(&csd.info.issuer)
    .bind(pfx_path.to_string_lossy().as_ref())
    .bind(&kr)
    .execute(pool)
    .await?;
    Ok(CsdImportado { rfc, vencido: csd.info.vencido, pfx_path })
}

#[derive(Debug, Clone)]
pub struct SolicitudRow {
    pub id: i64,
    pub contribuyente_id: i64,
    pub id_sat: String,
    pub familia: String,
    pub i_tipo_tarea: i8,
    pub rfc_solicitante: String,
    pub rfc_emisor: Option<String>,
    pub fecha_ini: NaiveDateTime,
    pub fecha_fin: NaiveDateTime,
    pub i_estado_solicitud: i8,
    pub reintentos: i32,
}

pub fn row_to_solicitud(r: &sqlx::mysql::MySqlRow) -> Result<SolicitudRow, sqlx::Error> {
    Ok(SolicitudRow {
        id: r.try_get("id")?,
        contribuyente_id: r.try_get("contribuyente_id")?,
        id_sat: r.try_get::<Option<String>, _>("id_sat")?.unwrap_or_default(),
        familia: r.try_get("familia")?,
        i_tipo_tarea: r.try_get("i_tipo_tarea")?,
        rfc_solicitante: r.try_get("rfc_solicitante")?,
        rfc_emisor: r.try_get("rfc_emisor")?,
        fecha_ini: r.try_get("fecha_ini")?,
        fecha_fin: r.try_get("fecha_fin")?,
        i_estado_solicitud: r.try_get("i_estado_solicitud")?,
        reintentos: r.try_get("reintentos")?,
    })
}

pub const SOLICITUD_COLS: &str = "id, contribuyente_id, id_sat, CAST(familia AS CHAR) AS familia, i_tipo_tarea, \
     rfc_solicitante, rfc_emisor, fecha_ini, fecha_fin, i_estado_solicitud, reintentos";
