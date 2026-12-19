//! Descargar paquete (F1.8, FR-08). Clasifica los códigos del SAT.
use crate::error::SatError;
use crate::sat::auth::truncate;
use crate::sat::client::SatClient;
use crate::sat::endpoints::{Familia, Servicio};
use crate::sat::firma::FirmaTipo;
use crate::sat::xml::{self, escape};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use std::path::Path;

const ACTION: &str = "http://DescargaMasivaTerceros.sat.gob.mx/IDescargaMasivaTercerosService/Descargar";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodigoDescarga {
    Ok,        // 5000 / 5010
    Pendiente, // 5003 / 5001
    Vencido,   // 5007 / 5009
    TokenExpirado, // 300
    NoEncontrado,  // 404
    Otro,
}

pub fn clasifica(code: &str) -> CodigoDescarga {
    match code {
        "5000" | "5010" => CodigoDescarga::Ok,
        "5003" | "5001" => CodigoDescarga::Pendiente,
        "5007" | "5009" => CodigoDescarga::Vencido,
        "300" => CodigoDescarga::TokenExpirado,
        "404" => CodigoDescarga::NoEncontrado,
        _ => CodigoDescarga::Otro,
    }
}

impl SatClient {
    /// Devuelve el zip en claro (sin contraseña, como lo entrega el SAT).
    pub async fn descargar(&self, familia: Familia, id_paquete: &str) -> Result<Vec<u8>, SatError> {
        let mut reauth_done = false;
        let mut resign_done = false;
        loop {
            let token = self.token(familia).await?;
            let body = format!(
                "<des:PeticionDescargaMasivaTercerosEntrada><des:peticionDescarga IdPaquete=\"{}\" RfcSolicitante=\"{}\">{}</des:peticionDescarga></des:PeticionDescargaMasivaTercerosEntrada>",
                escape(id_paquete),
                escape(&self.rfc),
                self.firmador.firma(FirmaTipo::Descargas)
            );
            let (status, text) = self
                .post_soap(&self.url(familia, Servicio::Descarga), ACTION, Some(&token), &body)
                .await?;
            let els = xml::parse(&text)?;
            // El código viaja en <respuesta CodEstatus Mensaje/> (header) o en un Result.
            let r = xml::find(&els, "respuesta").or_else(|| xml::find_suffix(&els, "Result"));
            let cod = r.and_then(|e| e.attr("CodEstatus")).unwrap_or("").to_string();
            let msg = r.and_then(|e| e.attr("Mensaje")).unwrap_or("").to_string();
            let cod = if cod.is_empty() && status == 401 { "300".to_string() } else { cod };
            match clasifica(&cod) {
                CodigoDescarga::Ok => {
                    let b64 = xml::find(&els, "Paquete")
                        .map(|e| e.text.split_whitespace().collect::<String>())
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| SatError::Protocol(format!("Descarga {cod} sin <Paquete>: {}", truncate(&text))))?;
                    return B64.decode(b64).map_err(|e| SatError::Protocol(format!("Paquete base64: {e}")));
                }
                CodigoDescarga::TokenExpirado if !reauth_done => {
                    reauth_done = true;
                    self.invalidar_token(familia).await;
                }
                CodigoDescarga::TokenExpirado => return Err(SatError::TokenExpirado),
                CodigoDescarga::NoEncontrado if !resign_done => resign_done = true, // re-firma + mismo id
                CodigoDescarga::Pendiente => return Err(SatError::PaquetePendiente(cod)),
                CodigoDescarga::Vencido => return Err(SatError::PaqueteVencido(cod)),
                _ => return Err(SatError::Rechazo { code: cod, mensaje: msg }),
            }
        }
    }

    pub async fn descargar_a_archivo(&self, familia: Familia, id_paquete: &str, dest: &Path) -> Result<u64, SatError> {
        let bytes = self.descargar(familia, id_paquete).await?;
        if let Some(dir) = dest.parent() {
            tokio::fs::create_dir_all(dir).await?;
        }
        tokio::fs::write(dest, &bytes).await?;
        Ok(bytes.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_of_codes() {
        use CodigoDescarga::*;
        for (c, e) in [
            ("5000", Ok), ("5010", Ok), ("5003", Pendiente), ("5001", Pendiente),
            ("5007", Vencido), ("5009", Vencido), ("300", TokenExpirado), ("404", NoEncontrado), ("9999", Otro),
        ] {
            assert_eq!(clasifica(c), e, "{c}");
        }
    }
}
