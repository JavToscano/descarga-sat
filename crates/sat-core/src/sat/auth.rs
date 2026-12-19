//! Autenticación WRAP (F1.4, FR-04).
use crate::error::SatError;
use crate::sat::client::SatClient;
use crate::sat::endpoints::{Familia, Servicio};
use crate::sat::xml;
use std::time::Instant;

const ACTION: &str = "http://DescargaMasivaTerceros.gob.mx/IAutenticacion/Autentica";

/// El token llega URL-encoded; hay que decodificarlo antes del header (pitfall #1).
pub fn decode_token(raw: &str) -> String {
    urlencoding::decode(raw.trim()).map(|c| c.into_owned()).unwrap_or_else(|_| raw.trim().to_string())
}

impl SatClient {
    /// `Autentica()` sin argumentos: la identidad va en el TLS cliente.
    pub async fn autentica(&self, familia: Familia) -> Result<String, SatError> {
        let url = self.url(familia, Servicio::Autenticacion);
        let (status, body) = self.post_soap(&url, ACTION, None, "<des:Autentica/>").await?;
        let els = xml::parse(&body)?;
        let raw = xml::find(&els, "AutenticaResult")
            .map(|e| e.text.trim().to_string())
            .filter(|t| !t.is_empty())
            .ok_or_else(|| SatError::Protocol(format!("Autentica sin token (HTTP {status}): {}", truncate(&body))))?;
        Ok(decode_token(&raw))
    }

    /// Token en caché por familia; re-autentica si expiró (~5 min).
    pub async fn token(&self, familia: Familia) -> Result<String, SatError> {
        {
            let g = self.tokens.lock().await;
            if let Some((t, at)) = g.get(&familia) {
                if at.elapsed() < self.token_ttl {
                    return Ok(t.clone());
                }
            }
        }
        let t = self.autentica(familia).await?;
        self.tokens.lock().await.insert(familia, (t.clone(), Instant::now()));
        Ok(t)
    }

    pub async fn invalidar_token(&self, familia: Familia) {
        self.tokens.lock().await.remove(&familia);
    }
}

pub(crate) fn truncate(s: &str) -> String {
    s.chars().take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_urlencoded_token() {
        assert_eq!(decode_token("abc%2Bdef%3D%3D"), "abc+def==");
        assert_eq!(decode_token("plain"), "plain");
    }
}
