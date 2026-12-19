//! Nueva solicitud (F2.6, FR-06, FR-12): valida, llama al SAT y persiste.
use super::Engine;
use crate::domain::metasplit::segmentar;
use crate::error::EngineError;
use crate::repo::contribuyente_rfc;
use crate::sat::solicita::{SolicitudParams, TipoSolicitud};
use chrono::NaiveDateTime;

pub(crate) fn tipo_tarea(p: &SolicitudParams) -> (i8, &'static str, &'static str) {
    if p.tipo_solicitud.as_deref() == Some("Metadata") {
        return (4, "Metadatos", "META");
    }
    match p.tipo {
        TipoSolicitud::Emitidos => (1, "Emitidos", "CFDI"),
        TipoSolicitud::Recibidos => (2, "Recibidos", "CFDI"),
        TipoSolicitud::Retenciones => (3, "Retenciones", "RETENCION"),
    }
}

/// Una solicitud CFDI/retenciones: rango máximo configurable (U-2: el SAT limita el rango).
pub const MAX_RANGO_DIAS_CFDI: i64 = 92;

impl Engine {
    pub async fn solicitar(&self, contribuyente_id: i64, p: &SolicitudParams) -> Result<i64, EngineError> {
        if p.fecha_inicial > p.fecha_final {
            return Err(EngineError::Invalid("la fecha inicial es posterior a la final".into()));
        }
        let metadata = p.tipo_solicitud.as_deref() == Some("Metadata");
        if !metadata && (p.fecha_final - p.fecha_inicial).num_days() > MAX_RANGO_DIAS_CFDI {
            return Err(EngineError::Invalid(format!(
                "el rango excede {MAX_RANGO_DIAS_CFDI} días; divídelo en solicitudes más cortas"
            )));
        }
        let rfc = contribuyente_rfc(&self.pool, contribuyente_id).await?;
        let client = self.provider.client(contribuyente_id).await?;
        let r = client.solicita(p).await?;
        let (i_tipo, s_tipo, familia) = tipo_tarea(p);
        let res = sqlx::query(
            "INSERT INTO solicitudes (contribuyente_id, id_local, id_sat, id_sat_case, i_tipo_tarea, s_tipo_tarea, familia, \
             rfc_solicitante, rfc_emisor, fecha_ini, fecha_fin, i_estado_solicitud, s_estatus, s_descarga) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, 'Solicitada', 'Pendiente')",
        )
        .bind(contribuyente_id)
        .bind(format!("{:032x}", rand_u128()))
        .bind(&r.id_solicitud)
        .bind(&r.id_solicitud)
        .bind(i_tipo)
        .bind(s_tipo)
        .bind(familia)
        .bind(&rfc)
        .bind(p.rfc_emisor.clone())
        .bind(p.fecha_inicial)
        .bind(p.fecha_final)
        .execute(&self.pool)
        .await?;
        let id = res.last_insert_id() as i64;
        self.log("INFO", "solicitud", id, &format!("{s_tipo} {} → {} aceptada por el SAT ({})", p.fecha_inicial, p.fecha_final, r.id_solicitud)).await;
        Ok(id)
    }

    /// Metadatos de un rango largo: una solicitud por segmento (FR-12).
    pub async fn solicitar_meta(
        &self,
        contribuyente_id: i64,
        tipo: TipoSolicitud,
        ini: NaiveDateTime,
        fin: NaiveDateTime,
    ) -> Result<Vec<i64>, EngineError> {
        let mut ids = vec![];
        for (a, b) in segmentar(ini, fin) {
            let mut p = SolicitudParams::new(tipo, a, b);
            p.tipo_solicitud = Some("Metadata".into());
            ids.push(self.solicitar(contribuyente_id, &p).await?);
        }
        Ok(ids)
    }
}

fn rand_u128() -> u128 {
    use rand::RngCore;
    let mut b = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut b);
    u128::from_be_bytes(b)
}
