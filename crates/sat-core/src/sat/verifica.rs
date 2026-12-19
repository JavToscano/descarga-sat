//! VerificaSolicitudDescarga (F1.7, FR-07).
use crate::error::SatError;
use crate::sat::auth::truncate;
use crate::sat::client::SatClient;
use crate::sat::endpoints::{Familia, Servicio};
use crate::sat::firma::FirmaTipo;
use crate::sat::xml::{self, escape};

const ACTION: &str =
    "http://DescargaMasivaTerceros.sat.gob.mx/IVerificaSolicitudDescargaService/VerificaSolicitudDescarga";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RespuestaVerifica {
    pub cod_estatus: String,
    pub estado_solicitud: i32,
    pub codigo_estado_solicitud: String,
    pub numero_cfdis: i32,
    pub mensaje: String,
    pub ids_paquetes: Vec<String>,
}

impl RespuestaVerifica {
    /// 5000/5010 + EstadoSolicitud 3 con paquetes → listo para descargar.
    pub fn terminada(&self) -> bool {
        self.estado_solicitud == 3
            && matches!(self.codigo_estado_solicitud.as_str(), "5000" | "5010")
            && !self.ids_paquetes.is_empty()
    }
}

impl SatClient {
    async fn verifica_una(&self, familia: Familia, id: &str) -> Result<RespuestaVerifica, SatError> {
        let mut retried = false;
        loop {
            let token = self.token(familia).await?;
            let body = format!(
                "<des:VerificaSolicitudDescarga><des:solicitud IdSolicitud=\"{}\" RfcSolicitante=\"{}\">{}</des:solicitud></des:VerificaSolicitudDescarga>",
                escape(id),
                escape(&self.rfc),
                self.firmador.firma(FirmaTipo::Verificacion)
            );
            let (status, text) = self
                .post_soap(&self.url(familia, Servicio::Verifica), ACTION, Some(&token), &body)
                .await?;
            let els = xml::parse(&text)?;
            let res = xml::find_suffix(&els, "Result").ok_or_else(|| {
                SatError::Protocol(format!("Verifica sin Result (HTTP {status}): {}", truncate(&text)))
            })?;
            let cod = res.attr("CodEstatus").unwrap_or("").to_string();
            if (cod == "300" || status == 401) && !retried {
                retried = true;
                self.invalidar_token(familia).await;
                continue;
            }
            return Ok(RespuestaVerifica {
                cod_estatus: cod,
                estado_solicitud: res.attr("EstadoSolicitud").and_then(|v| v.parse().ok()).unwrap_or(0),
                codigo_estado_solicitud: res.attr("CodigoEstadoSolicitud").unwrap_or("").to_string(),
                numero_cfdis: res.attr("NumeroCFDIs").and_then(|v| v.parse().ok()).unwrap_or(0),
                mensaje: res.attr("Mensaje").unwrap_or("").to_string(),
                ids_paquetes: xml::texts(&els, "IdsPaquetes").into_iter().filter(|s| !s.is_empty()).collect(),
            });
        }
    }

    /// Primero el id en MAYÚSCULAS; si el SAT contesta 404, reintenta con el case
    /// original devuelto por Solicita (pitfall #2).
    pub async fn verifica(&self, familia: Familia, id_original: &str) -> Result<RespuestaVerifica, SatError> {
        let r = self.verifica_una(familia, &id_original.to_uppercase()).await?;
        if r.cod_estatus == "404" && id_original != id_original.to_uppercase() {
            tracing::debug!(id_original, "Verifica 404 con mayúsculas; reintento con case original");
            return self.verifica_una(familia, id_original).await;
        }
        Ok(r)
    }

    /// Varias solicitudes de una familia (cada una con su propio retry de case).
    pub async fn verifica_batch(
        &self,
        familia: Familia,
        ids: &[String],
    ) -> Vec<(String, Result<RespuestaVerifica, SatError>)> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            out.push((id.clone(), self.verifica(familia, id).await));
        }
        out
    }
}
