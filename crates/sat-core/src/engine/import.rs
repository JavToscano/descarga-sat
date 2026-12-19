//! Importer (F3.1/F3.2): paquetes descargados → tabla `cfdi`.
use super::Engine;
use crate::error::EngineError;
use crate::import::{importar_zip, meta::importar_meta, ImportReport};
use sqlx::Row;
use std::path::Path;

impl Engine {
    /// Importa todos los paquetes descargados y aún no importados (no metadatos).
    pub async fn import_once(&self) -> Result<usize, EngineError> {
        let ids: Vec<i64> = sqlx::query(
            "SELECT p.id FROM paquetes p JOIN solicitudes s ON s.id = p.solicitud_id \
             WHERE p.b_descarga = 1 AND p.b_importado = 0 AND p.s_ruta_descarga IS NOT NULL ORDER BY p.id",
        )
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(|r| r.get::<i64, _>(0))
        .collect();
        let mut n = 0;
        for id in ids {
            match self.importar_paquete(id).await {
                Ok(rep) => n += rep.importados,
                Err(e) => {
                    tracing::warn!(paquete = id, error = %e, "importación falló; se reintenta");
                    sqlx::query("UPDATE paquetes SET s_mensaje = ? WHERE id = ?")
                        .bind(e.to_string().chars().take(250).collect::<String>())
                        .bind(id)
                        .execute(&self.pool)
                        .await?;
                }
            }
        }
        self.cerrar_solicitudes_importadas().await?;
        Ok(n)
    }

    /// Importación manual de un paquete (botón "Importar"). Idempotente por UUID.
    pub async fn importar_paquete(&self, paquete_id: i64) -> Result<ImportReport, EngineError> {
        let r = sqlx::query(
            "SELECT p.s_ruta_descarga, p.solicitud_id, s.i_tipo_tarea, s.contribuyente_id, s.rfc_solicitante FROM paquetes p \
             JOIN solicitudes s ON s.id = p.solicitud_id WHERE p.id = ?",
        )
        .bind(paquete_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| EngineError::Invalid(format!("paquete {paquete_id} no existe")))?;
        let ruta: Option<String> = r.try_get("s_ruta_descarga")?;
        let ruta = ruta.ok_or_else(|| EngineError::Invalid("el paquete aún no se descarga".into()))?;
        if r.try_get::<i8, _>("i_tipo_tarea")? == 4 {
            return self.importar_paquete_meta(paquete_id, Path::new(&ruta), &r).await;
        }
        let rep = importar_zip(&self.pool, Path::new(&ruta), Some(r.try_get("contribuyente_id")?), &r.try_get::<String, _>("rfc_solicitante")?).await?;
        for (archivo, motivo) in rep.errores.iter().take(50) {
            crate::db::audit(&self.pool, "WARN", "importacion", Some(&paquete_id.to_string()), &format!("{archivo}: {motivo}")).await?;
        }
        let msg = (!rep.errores.is_empty()).then(|| format!("{} de {} archivos con error", rep.errores.len(), rep.total));
        sqlx::query("UPDATE paquetes SET b_importado = 1, s_mensaje = ? WHERE id = ?")
            .bind(msg)
            .bind(paquete_id)
            .execute(&self.pool)
            .await?;
        self.cerrar_solicitudes_importadas().await?;
        Ok(rep)
    }

    /// Metadatos (tipo 4): siempre planos; llena `metadatos` y el estatus de cancelación en `cfdi`.
    async fn importar_paquete_meta(
        &self,
        paquete_id: i64,
        ruta: &Path,
        r: &sqlx::mysql::MySqlRow,
    ) -> Result<ImportReport, EngineError> {
        let rep = importar_meta(&self.pool, ruta, r.try_get("solicitud_id")?, Some(r.try_get("contribuyente_id")?)).await?;
        for (donde, motivo) in rep.errores.iter().take(50) {
            crate::db::audit(&self.pool, "WARN", "importacion_meta", Some(&paquete_id.to_string()), &format!("{donde}: {motivo}")).await?;
        }
        let msg = (!rep.errores.is_empty()).then(|| format!("{} líneas con error", rep.errores.len()));
        sqlx::query("UPDATE paquetes SET b_importado = 1, s_mensaje = ? WHERE id = ?")
            .bind(msg)
            .bind(paquete_id)
            .execute(&self.pool)
            .await?;
        self.cerrar_solicitudes_importadas().await?;
        Ok(ImportReport {
            total: rep.archivos,
            importados: rep.importados,
            errores: rep.errores,
        })
    }

    async fn cerrar_solicitudes_importadas(&self) -> Result<(), EngineError> {
        sqlx::query(
            "UPDATE solicitudes s SET s_descarga = 'Importada', s_estatus = 'Terminada' \
             WHERE s.i_estatus_descarga = 3 AND COALESCE(s.s_descarga, '') <> 'Importada' \
             AND NOT EXISTS (SELECT 1 FROM paquetes p WHERE p.solicitud_id = s.id AND p.b_importado = 0)",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
