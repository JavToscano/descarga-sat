//! Poller (F2.4, FR-07): Verifica las solicitudes 1|2; registra paquetes; re-solicita expiradas.
use super::{Engine, TickStats};
use crate::error::EngineError;
use crate::repo::{row_to_solicitud, SolicitudRow, SOLICITUD_COLS};
use crate::sat::solicita::{SolicitudParams, TipoSolicitud};
use crate::sat::Familia;

pub const MAX_REINTENTOS: i32 = 3;

pub(crate) fn familia_de(s: &str) -> Familia {
    match s {
        "RETENCION" => Familia::Retencion,
        "META" => Familia::Meta,
        _ => Familia::Cfdi,
    }
}

impl Engine {
    pub async fn poll_once(&self) -> Result<TickStats, EngineError> {
        let mut st = TickStats::default();
        let rows = sqlx::query(&format!(
            "SELECT {SOLICITUD_COLS} FROM solicitudes WHERE i_estado_solicitud IN (1, 2) AND id_sat IS NOT NULL ORDER BY id"
        ))
        .fetch_all(&self.pool)
        .await?;
        for r in &rows {
            let s = row_to_solicitud(r)?;
            match self.poll_one(&s).await {
                Ok(listo) => {
                    st.verificadas += 1;
                    st.listas += usize::from(listo);
                }
                // Un error de una solicitud no detiene al resto (NFR-04).
                Err(e) => {
                    st.errores += 1;
                    tracing::warn!(solicitud = s.id, error = %e, "poll falló");
                }
            }
        }
        st.resolicitadas = self.resolicitar_expiradas().await?;
        Ok(st)
    }

    async fn poll_one(&self, s: &SolicitudRow) -> Result<bool, EngineError> {
        let client = self.provider.client(s.contribuyente_id).await?;
        let v = client.verifica(familia_de(&s.familia), &s.id_sat).await?;
        if v.cod_estatus != "5000" {
            // 404 / 5001: no disponible aún; se reintenta en el siguiente ciclo.
            tracing::info!(solicitud = s.id, cod = %v.cod_estatus, "Verifica sin dato aún");
            return Ok(false);
        }
        match v.estado_solicitud {
            3 if v.terminada() => {
                let mut tx = self.pool.begin().await?;
                for p in &v.ids_paquetes {
                    // Estado 2 = paquetes registrados, listos para descargar.
                    sqlx::query("INSERT IGNORE INTO paquetes (solicitud_id, s_paquete, i_estatus_descarga) VALUES (?, ?, 2)")
                        .bind(s.id)
                        .bind(p)
                        .execute(&mut *tx)
                        .await?;
                }
                sqlx::query(
                    "UPDATE solicitudes SET i_estado_solicitud = 3, i_estatus_descarga = 2, s_estatus = 'Terminada', numero_cfdis = ? WHERE id = ?",
                )
                .bind(v.numero_cfdis)
                .bind(s.id)
                .execute(&mut *tx)
                .await?;
                tx.commit().await?;
                self.log("INFO", "solicitud", s.id, &format!("terminada: {} paquete(s), {} CFDI", v.ids_paquetes.len(), v.numero_cfdis)).await;
                Ok(true)
            }
            // Terminada sin paquetes (0 CFDI): se cierra sin descarga.
            3 => {
                sqlx::query(
                    "UPDATE solicitudes SET i_estado_solicitud = 3, i_estatus_descarga = 3, s_estatus = 'Terminada', s_descarga = 'Importada', numero_cfdis = 0 WHERE id = ?",
                )
                .bind(s.id)
                .execute(&self.pool)
                .await?;
                Ok(false)
            }
            e @ (1 | 2) => {
                sqlx::query("UPDATE solicitudes SET i_estado_solicitud = ? WHERE id = ?").bind(e).bind(s.id).execute(&self.pool).await?;
                Ok(false)
            }
            // 4 Error, 5 Rechazada: no se reintenta automáticamente.
            e @ (4 | 5) => {
                sqlx::query("UPDATE solicitudes SET i_estado_solicitud = 6, s_estatus = 'Error', reintentos = ? WHERE id = ?")
                    .bind(MAX_REINTENTOS)
                    .bind(s.id)
                    .execute(&self.pool)
                    .await?;
                tracing::warn!(solicitud = s.id, estado = e, mensaje = %v.mensaje, "solicitud rechazada por el SAT");
                self.log("WARN", "solicitud", s.id, &format!("rechazada por el SAT (estado {e}): {}", v.mensaje)).await;
                Ok(false)
            }
            // 6 Vencida.
            6 => {
                sqlx::query("UPDATE solicitudes SET i_estado_solicitud = 6, s_estatus = 'Vencida' WHERE id = ?")
                    .bind(s.id)
                    .execute(&self.pool)
                    .await?;
                Ok(false)
            }
            other => Err(EngineError::Invalid(format!("EstadoSolicitud desconocido: {other}"))),
        }
    }

    /// Estado 6 → nueva solicitud al SAT (máx. 3 reintentos).
    pub(crate) async fn resolicitar_expiradas(&self) -> Result<usize, EngineError> {
        let rows = sqlx::query(&format!(
            "SELECT {SOLICITUD_COLS} FROM solicitudes WHERE i_estado_solicitud = 6 AND reintentos < ? \
             AND (s_estatus IS NULL OR s_estatus <> 'Error')"
        ))
        .bind(MAX_REINTENTOS)
        .fetch_all(&self.pool)
        .await?;
        let mut n = 0;
        for r in &rows {
            let s = row_to_solicitud(r)?;
            let tipo = match s.i_tipo_tarea {
                2 => TipoSolicitud::Recibidos,
                3 => TipoSolicitud::Retenciones,
                _ => TipoSolicitud::Emitidos,
            };
            let mut p = SolicitudParams::new(tipo, s.fecha_ini, s.fecha_fin);
            p.rfc_emisor = s.rfc_emisor.clone();
            if s.i_tipo_tarea == 4 {
                p.tipo_solicitud = Some("Metadata".into());
            }
            let res = async {
                let c = self.provider.client(s.contribuyente_id).await?;
                Ok::<_, EngineError>(c.solicita(&p).await?)
            }
            .await;
            match res {
                Ok(nueva) => {
                    let mut tx = self.pool.begin().await?;
                    sqlx::query("DELETE FROM paquetes WHERE solicitud_id = ?").bind(s.id).execute(&mut *tx).await?;
                    sqlx::query(
                        "UPDATE solicitudes SET id_sat = ?, id_sat_case = ?, i_estado_solicitud = 1, i_estatus_descarga = 1, \
                         s_estatus = 'Solicitada', s_descarga = 'Pendiente', reintentos = reintentos + 1 WHERE id = ?",
                    )
                    .bind(&nueva.id_solicitud)
                    .bind(&nueva.id_solicitud)
                    .bind(s.id)
                    .execute(&mut *tx)
                    .await?;
                    tx.commit().await?;
                    self.log("INFO", "solicitud", s.id, &format!("re-solicitada (intento {}): nuevo id {}", s.reintentos + 1, nueva.id_solicitud)).await;
                    n += 1;
                }
                Err(e) => tracing::warn!(solicitud = s.id, error = %e, "re-solicitud falló"),
            }
        }
        Ok(n)
    }
}
