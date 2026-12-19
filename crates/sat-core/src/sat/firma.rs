//! Firma "esqueleto" (F1.5, FR-05, design §3.3). No es XML-DSig real: el SAT sólo
//! la usa para identificar el certificado (FLUJO §8).
use crate::crypto::pfx::CsdInfo;
use crate::sat::xml::escape;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use openssl::x509::X509;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirmaTipo {
    Consultas,
    Verificacion,
    Descargas,
}

impl FirmaTipo {
    fn id(self) -> &'static str {
        match self {
            FirmaTipo::Consultas => "SignatureConsultas",
            FirmaTipo::Verificacion => "SignatureVerificacion",
            FirmaTipo::Descargas => "SignatureDescargas",
        }
    }
}

/// Aislado tras un trait para poder sustituirlo por XML-DSig real (R-4, unknown U-3).
pub trait Firmador: Send + Sync {
    fn firma(&self, tipo: FirmaTipo) -> String;
}

pub struct SkeletonFirmador {
    digest_b64: String,
    sigvalue_b64: String,
    issuer: String,
    serial: String,
    cert_b64: String,
}

impl SkeletonFirmador {
    pub fn new(info: &CsdInfo) -> Self {
        // SignatureValue = GetPublicKey() de .NET: la clave pública cruda (BIT STRING
        // de SubjectPublicKeyInfo, no el SPKI completo). Se extrae del cert.
        let raw_pub = X509::from_der(&info.cert_der)
            .ok()
            .and_then(|c| c.public_key().ok())
            .and_then(|k| k.rsa().ok())
            .and_then(|r| r.public_key_to_der_pkcs1().ok())
            .unwrap_or_else(|| info.public_key_der.clone());
        Self {
            digest_b64: B64.encode(&info.sha1),
            sigvalue_b64: B64.encode(raw_pub),
            issuer: info.issuer.clone(),
            serial: info.serial.clone(),
            cert_b64: B64.encode(&info.cert_der),
        }
    }
}

impl Firmador for SkeletonFirmador {
    fn firma(&self, tipo: FirmaTipo) -> String {
        format!(
            concat!(
                "<Signature xmlns=\"http://www.w3.org/2000/09/xmldsig#\">",
                "<SignedInfo>",
                "<CanonicalizationMethod Algorithm=\"http://www.w3.org/2001/10/xml-exc-c14n#\"/>",
                "<SignatureMethod Algorithm=\"http://www.w3.org/2000/09/xmldsig#rsa-sha1\"/>",
                "<Reference URI=\"#{id}\">",
                "<DigestMethod Algorithm=\"http://www.w3.org/2000/09/xmldsig#sha1\"/>",
                "<DigestValue>{digest}</DigestValue>",
                "</Reference></SignedInfo>",
                "<SignatureValue>{sig}</SignatureValue>",
                "<KeyInfo><X509Data>",
                "<X509IssuerSerial><X509IssuerName>{issuer}</X509IssuerName>",
                "<X509SerialNumber>{serial}</X509SerialNumber></X509IssuerSerial>",
                "<X509Certificate>{cert}</X509Certificate>",
                "</X509Data></KeyInfo></Signature>"
            ),
            id = tipo.id(),
            digest = self.digest_b64,
            sig = self.sigvalue_b64,
            issuer = escape(&self.issuer),
            serial = escape(&self.serial),
            cert = self.cert_b64,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{pfx::build_csd, testutil::gen_csd};
    use crate::sat::xml::{find, parse};

    #[test]
    fn skeleton_has_expected_parts_per_variant() {
        let t = gen_csd("AAA010101AAA", "p", 30);
        let csd = build_csd(&t.cer_der, &t.key_der, "p").expect("csd");
        let f = SkeletonFirmador::new(&csd.info);
        for tipo in [FirmaTipo::Consultas, FirmaTipo::Verificacion, FirmaTipo::Descargas] {
            let x = f.firma(tipo);
            let els = parse(&x).expect("xml bien formado");
            let digest = find(&els, "DigestValue").expect("digest").text.clone();
            assert_eq!(B64.decode(digest).expect("b64"), csd.info.sha1);
            assert_eq!(find(&els, "X509SerialNumber").expect("serial").text, csd.info.serial);
            assert_eq!(B64.decode(&find(&els, "X509Certificate").expect("cert").text).expect("b64"), csd.info.cert_der);
            assert!(x.contains(&format!("URI=\"#{}\"", tipo.id())));
        }
    }
}
