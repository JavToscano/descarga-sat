//! Importación zip → XML → tabla `cfdi` (F3.1, FR-10, NFR-06).
//! Lectura en streaming por entrada; upsert por lotes idempotente por UUID.
pub mod meta;
pub mod parser;

use crate::crypto::zipseal::password_from_rfc;
use crate::error::{EngineError, ImportError};
pub use parser::{parse_cfdi, CfdiRow};
use sqlx::mysql::MySqlPool;
use std::io::Read;
use std::path::Path;

const BATCH: usize = 500;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// Archivos .xml encontrados en el zip.
    pub total: usize,
    /// Filas escritas (insertadas o actualizadas).
    pub importados: usize,
    /// (archivo, motivo) de cada XML que no se pudo importar.
    pub errores: Vec<(String, String)>,
}

/// Lee y parsea todos los XML del zip (bloqueante). Si una entrada está cifrada se usa `password`.
pub fn leer_zip(
    path: &Path,
    password: Option<&str>,
) -> Result<(Vec<CfdiRow>, ImportReport), ImportError> {
    let mut ar = zip::ZipArchive::new(std::fs::File::open(path)?)
        .map_err(|e| ImportError::Zip(e.to_string()))?;
    let mut rows = Vec::new();
    let mut rep = ImportReport::default();
    for i in 0..ar.len() {
        let (name, encrypted) = match ar.by_index_raw(i) {
            Ok(f) if f.is_dir() || !f.name().to_lowercase().ends_with(".xml") => continue,
            Ok(f) => (f.name().to_string(), f.encrypted()),
            Err(e) => {
                rep.errores.push((format!("#{i}"), e.to_string()));
                continue;
            }
        };
        rep.total += 1;
        let mut buf = Vec::new();
        let read: Result<(), String> = if encrypted {
            match password {
                Some(pw) => ar
                    .by_index_decrypt(i, pw.as_bytes())
                    .map_err(|e| e.to_string())
                    .and_then(|mut f| {
                        f.read_to_end(&mut buf)
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    }),
                None => Err("entrada cifrada y sin contraseña".into()),
            }
        } else {
            ar.by_index(i).map_err(|e| e.to_string()).and_then(|mut f| {
                f.read_to_end(&mut buf)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
        };
        if let Err(e) = read {
            rep.errores.push((name, e));
            continue;
        }
        match parse_cfdi(&buf) {
            Ok(r) => rows.push(r),
            Err(e) => rep.errores.push((name, e.to_string())),
        }
    }
    Ok((rows, rep))
}

/// Upsert idempotente por UUID, en lotes. Devuelve filas procesadas.
pub async fn upsert(
    pool: &MySqlPool,
    rows: &[CfdiRow],
    contribuyente_id: Option<i64>,
) -> Result<usize, EngineError> {
    for chunk in rows.chunks(BATCH) {
        let ph = vec!["(?,?,?,?,?,?,?,?,?,?,?,?,1)"; chunk.len()].join(",");
        let sql = format!(
            "INSERT INTO cfdi (uuid, s_folio, s_rfc_emisor, s_nombre_emisor, s_rfc_receptor, s_nombre_receptor, s_pac, \
             d_fecha_emision, d_fecha_certificacion, d_total, s_tipo_comprobante, contribuyente_id, b_descargado) VALUES {ph} \
             ON DUPLICATE KEY UPDATE s_folio=VALUES(s_folio), s_rfc_emisor=VALUES(s_rfc_emisor), \
             s_nombre_emisor=VALUES(s_nombre_emisor), s_rfc_receptor=VALUES(s_rfc_receptor), \
             s_nombre_receptor=VALUES(s_nombre_receptor), s_pac=VALUES(s_pac), d_fecha_emision=VALUES(d_fecha_emision), \
             d_fecha_certificacion=VALUES(d_fecha_certificacion), d_total=VALUES(d_total), \
             s_tipo_comprobante=VALUES(s_tipo_comprobante), contribuyente_id=VALUES(contribuyente_id), b_descargado=1"
        );
        let mut q = sqlx::query(&sql);
        for r in chunk {
            q = q
                .bind(&r.uuid)
                .bind(&r.folio)
                .bind(&r.rfc_emisor)
                .bind(&r.nombre_emisor)
                .bind(&r.rfc_receptor)
                .bind(&r.nombre_receptor)
                .bind(&r.pac)
                .bind(r.fecha_emision)
                .bind(r.fecha_certificacion)
                .bind(&r.total)
                .bind(&r.tipo_comprobante)
                .bind(contribuyente_id);
        }
        q.execute(pool).await?;
    }
    Ok(rows.len())
}

/// zip → BD. La contraseña (ASEGURAR) se deriva del RFC del solicitante si hace falta.
pub async fn importar_zip(
    pool: &MySqlPool,
    path: &Path,
    contribuyente_id: Option<i64>,
    rfc_solicitante: &str,
) -> Result<ImportReport, EngineError> {
    let p = path.to_path_buf();
    let pw = password_from_rfc(rfc_solicitante);
    let (rows, mut rep) = tokio::task::spawn_blocking(move || leer_zip(&p, Some(&pw)))
        .await
        .map_err(|e| EngineError::Invalid(e.to_string()))??;
    rep.importados = upsert(pool, &rows, contribuyente_id).await?;
    Ok(rep)
}
