//! Cliente SAT: transporte reqwest + mTLS con el PFX, caché de token (F1.3).
use crate::crypto::pfx::CsdInfo;
use crate::error::SatError;
use crate::sat::endpoints::{Endpoints, Familia, Servicio};
use crate::sat::firma::{Firmador, SkeletonFirmador};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

pub struct SatClient {
    pub(crate) http: reqwest::Client,
    pub(crate) endpoints: Endpoints,
    pub(crate) firmador: Arc<dyn Firmador>,
    pub(crate) rfc: String,
    pub(crate) tokens: Mutex<HashMap<Familia, (String, Instant)>>,
    pub(crate) token_ttl: Duration,
}

impl SatClient {
    /// `pfx`/`pfx_password`: identidad TLS cliente (CSD). Impone TLS ≥ 1.2 (NFR-03).
    pub fn new(pfx: &[u8], pfx_password: &str, info: &CsdInfo, endpoints: Endpoints) -> Result<Self, SatError> {
        let identity = reqwest::Identity::from_pkcs12_der(pfx, pfx_password)?;
        let http = reqwest::Client::builder()
            .identity(identity)
            .min_tls_version(reqwest::tls::Version::TLS_1_2)
            .timeout(Duration::from_secs(120))
            .build()?;
        Ok(Self {
            http,
            endpoints,
            firmador: Arc::new(SkeletonFirmador::new(info)),
            rfc: info.rfc.clone(),
            tokens: Mutex::new(HashMap::new()),
            token_ttl: Duration::from_secs(270), // < ~5 min de vida del token SAT
        })
    }

    pub fn with_token_ttl(mut self, ttl: Duration) -> Self {
        self.token_ttl = ttl;
        self
    }

    pub fn with_firmador(mut self, f: Arc<dyn Firmador>) -> Self {
        self.firmador = f;
        self
    }

    pub fn rfc(&self) -> &str {
        &self.rfc
    }

    pub(crate) fn url(&self, f: Familia, s: Servicio) -> String {
        self.endpoints.url(f, s)
    }

    /// POST SOAP. No falla por HTTP 4xx/5xx: los SOAP Fault se interpretan arriba.
    pub(crate) async fn post_soap(
        &self,
        url: &str,
        action: &str,
        token: Option<&str>,
        body: &str,
    ) -> Result<(u16, String), SatError> {
        let envelope = format!(
            concat!(
                "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" ",
                "xmlns:des=\"{ns}\"><s:Header/><s:Body>{body}</s:Body></s:Envelope>"
            ),
            ns = crate::sat::NS_DESCARGA,
            body = body
        );
        let mut req = self
            .http
            .post(url)
            .header("Content-Type", "text/xml;charset=utf-8")
            .header("SOAPAction", action);
        if let Some(t) = token {
            req = req.header("Authorization", format!("WRAP access_token=\"{t}\""));
        }
        let resp = req.body(envelope).send().await?;
        let status = resp.status().as_u16();
        let text = resp.text().await?;
        tracing::debug!(url, action, status, "SOAP");
        Ok((status, text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{pfx::build_csd, testutil::gen_csd};

    /// Verifica que el PFX 3DES generado se importa como identidad TLS en este OS (R-3).
    #[tokio::test]
    async fn identity_loads_from_generated_pfx() {
        let t = gen_csd("AAA010101AAA", "pw", 30);
        let csd = build_csd(&t.cer_der, &t.key_der, "pw").expect("csd");
        let c = SatClient::new(&csd.pfx, "pw", &csd.info, Endpoints::Sat);
        assert!(c.is_ok(), "identidad mTLS debe cargar desde PFX: {:?}", c.err().map(|e| e.to_string()));
    }
}
