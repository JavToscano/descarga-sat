//! Downloader (F2.5, F2.8, FR-08/09): paquetes registrados → zip en disco.
use super::{poll::familia_de, Engine};
use crate::crypto::zipseal::{count_entries, password_from_rfc, reseal};
use crate::error::{EngineError, SatError};
use futures_util::stream::{self, StreamExt};
use sqlx::Row;
use std::path::PathBuf;

#[derive(Debug, Default)]
pub struct DownloadStats {
    pub descargados: usize,
    pub errores: usize,
}

struct Pendiente {
    paquete_id: i64,
    solicitud_id: i64,
    contribuyente_id: i64,
    s_paquete: String,
    id_sat: String,
    familia: String,
    rfc: String,
    tipo: i8,
}

fn safe(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

enum Res {
    Ok,
    Skip,
}

impl Engine {
    pub async fn download_once(&self) -> Result<DownloadStats, EngineError> {
        let rows = sqlx::query(
            "SELECT p.id AS paquete_id, p.solicitud_id, p.s_paquete, s.contribuyente_id, s.id_sat, \
             CAST(s.familia AS CHAR) AS familia, s.rfc_solicitante, s.i_tipo_tarea \
             FROM paquetes p JOIN solicitudes s ON s.id = p.solicitud_id \
             WHERE p.i_estatus_descarga = 2 AND p.b_descarga = 0 AND s.i_estado_solicitud = 3 ORDER BY p.id LIMIT 200",
        )
        .fetch_all(&self.pool)
        .await?;
        let items: Vec<Pendiente> = rows
            .iter()
            .map(|r| {
                Ok(Pendiente {
                    paquete_id: r.try_get("paquete_id")?,
                    solicitud_id: r.try_get("solicitud_id")?,
                    contribuyente_id: r.try_get("contribuyente_id")?,
                    s_paquete: r.try_get("s_paquete")?,
                    id_sat: r.try_get("id_sat")?,
                    familia: r.try_get("familia")?,
                    rfc: r.try_get("rfc_solicitante")?,
                    tipo: r.try_get("i_tipo_tarea")?,
                })
            })
            .collect::<Result<_, sqlx::Error>>()?;

        let n = self.cfg.max_concurrent_downloads.max(1);
        let results: Vec<_> = stream::iter(items)
            .map(|it| async move {
                let r = self.download_one(&it).await;
                (it.paquete_id, it.s_paquete.clone(), r)
            })
            .buffer_unordered(n)
            .collect()
            .await;
        let mut st = DownloadStats::default();
        for (pid, nombre, r) in results {
            match r {
                Ok(Res::Ok) => st.descargados += 1,
                Ok(Res::Skip) => {}
                Err(e) => {
                    // Un paquete con error no mata el lote (NFR-05).
                    st.errores += 1;
                    tracing::warn!(paquete = %nombre, error = %e, "descarga falló");
                    self.log("ERROR", "paquete", pid, &format!("descarga falló: {e}")).await;
                    sqlx::query("UPDATE paquetes SET s_mensaje = ? WHERE id = ?")
                        .bind(e.to_string().chars().take(250).collect::<String>())
                        .bind(pid)
                        .execute(&self.pool)
                        .await?;
                }
            }
        }
        sqlx::query(
            "UPDATE solicitudes s SET i_estatus_descarga = 3, d_fecha_descarga = NOW() \
             WHERE s.i_estado_solicitud = 3 AND s.i_estatus_descarga = 2 \
             AND EXISTS (SELECT 1 FROM paquetes p WHERE p.solicitud_id = s.id) \
             AND NOT EXISTS (SELECT 1 FROM paquetes p WHERE p.solicitud_id = s.id AND p.i_estatus_descarga <> 3)",
        )
        .execute(&self.pool)
        .await?;
        Ok(st)
    }

    async fn download_one(&self, it: &Pendiente) -> Result<Res, EngineError> {
        let client = self.provider.client(it.contribuyente_id).await?;
        let dir: PathBuf = self.dirs.descargas(&self.cfg, &it.rfc, &safe(&it.id_sat));
        let dest = dir.join(format!("{}.zip", safe(&it.s_paquete)));
        match client.descargar_a_archivo(familia_de(&it.familia), &it.s_paquete, &dest).await {
            Ok(_) => {}
            Err(SatError::PaquetePendiente(c)) => {
                tracing::info!(paquete = %it.s_paquete, cod = %c, "paquete aún no disponible");
                return Ok(Res::Skip);
            }
            Err(SatError::PaqueteVencido(c)) => {
                // 5007/5009: la solicitud completa debe re-solicitarse (estado 6).
                tracing::warn!(paquete = %it.s_paquete, cod = %c, "paquete vencido");
                self.log("WARN", "paquete", it.paquete_id, &format!("vencido ({c}); la solicitud se re-solicitará")).await;
                sqlx::query("UPDATE solicitudes SET i_estado_solicitud = 6, i_estatus_descarga = 1, s_estatus = 'Vencida' WHERE id = ?")
                    .bind(it.solicitud_id)
                    .execute(&self.pool)
                    .await?;
                return Ok(Res::Skip);
            }
            Err(e) => return Err(e.into()),
        }
        // ASEGURAR solo aplica a paquetes CFDI; metadatos siempre planos (FLUJO §7).
        let asegurar = self.cfg.asegurar_met_pet && it.tipo != 4;
        let path = dest.clone();
        let rfc = it.rfc.clone();
        let n = tokio::task::spawn_blocking(move || -> Result<usize, EngineError> {
            if asegurar {
                let tmp = path.with_extension("zip.tmp");
                let n = reseal(&path, &tmp, &password_from_rfc(&rfc))?;
                std::fs::rename(&tmp, &path)?;
                Ok(n)
            } else {
                Ok(count_entries(&path)?)
            }
        })
        .await
        .map_err(|e| EngineError::Invalid(e.to_string()))??;
        sqlx::query(
            "UPDATE paquetes SET i_estatus_descarga = 3, b_descarga = 1, s_ruta_descarga = ?, d_fecha_descarga = NOW(), \
             i_num_registros = ?, s_codigo = 5000, s_mensaje = NULL WHERE id = ?",
        )
        .bind(dest.to_string_lossy().as_ref())
        .bind(n as i32)
        .bind(it.paquete_id)
        .execute(&self.pool)
        .await?;
        self.log("INFO", "paquete", it.paquete_id, &format!("descargado {} ({n} archivos)", it.s_paquete)).await;
        Ok(Res::Ok)
    }
}
