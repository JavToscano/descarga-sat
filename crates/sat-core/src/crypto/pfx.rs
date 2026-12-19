//! CER + KEY + password → PFX y datos del CSD (F1.1, FR-02).
use crate::error::CryptoError;
use openssl::hash::MessageDigest;
use openssl::nid::Nid;
use openssl::pkcs12::Pkcs12;
use openssl::pkey::{PKey, Public};
use openssl::x509::X509;

#[derive(Debug, Clone)]
pub struct CsdInfo {
    pub rfc: String,
    /// SHA-1 del certificado (DER), 20 bytes. Es el `DigestValue` de la firma esqueleto.
    pub sha1: Vec<u8>,
    /// Serial en decimal.
    pub serial: String,
    pub issuer: String,
    pub not_before: String,
    pub not_after: String,
    pub not_before_ts: i64,
    pub not_after_ts: i64,
    pub vencido: bool,
    pub public_key_der: Vec<u8>,
    pub cert_der: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Csd {
    pub pfx: Vec<u8>,
    pub info: CsdInfo,
}

/// RFC desde el subject: OID 2.5.4.45 (x500UniqueIdentifier, "RFC / CURP");
/// fallback al `serialNumber`.
pub fn rfc_from_cert(cert: &X509) -> Result<String, CryptoError> {
    let mut serial_fallback = None;
    for e in cert.subject_name().entries() {
        let val = String::from_utf8_lossy(e.data().as_slice()).into_owned();
        if e.object().nid().as_raw() == 503 || e.object().to_string() == "2.5.4.45" {
            let rfc = val.split('/').next().unwrap_or("").trim().to_string();
            if !rfc.is_empty() {
                return Ok(rfc);
            }
        }
        if e.object().nid() == Nid::SERIALNUMBER && serial_fallback.is_none() {
            serial_fallback = Some(val);
        }
    }
    serial_fallback
        .and_then(|s| s.split('/').next().map(|x| x.trim().to_string()))
        .filter(|s| !s.is_empty())
        .ok_or(CryptoError::NoRfc)
}

/// Formato estilo .NET `IssuerName.Name`: componentes en orden inverso, ", ".
pub fn issuer_dotnet(cert: &X509) -> String {
    let mut parts: Vec<String> = cert
        .issuer_name()
        .entries()
        .map(|e| {
            let k = e.object().nid().short_name().map(str::to_string).unwrap_or_else(|_| e.object().to_string());
            let v = String::from_utf8_lossy(e.data().as_slice()).into_owned();
            format!("{k}={v}")
        })
        .collect();
    parts.reverse();
    parts.join(", ")
}

fn epoch_secs(t: &openssl::asn1::Asn1TimeRef) -> Result<i64, CryptoError> {
    let epoch = openssl::asn1::Asn1Time::from_unix(0).map_err(|e| CryptoError::Cert(e.to_string()))?;
    let d = epoch.diff(t).map_err(|e| CryptoError::Cert(e.to_string()))?;
    Ok(i64::from(d.days) * 86_400 + i64::from(d.secs))
}

pub fn info_from_cert(cert: &X509) -> Result<CsdInfo, CryptoError> {
    let cert_der = cert.to_der().map_err(|e| CryptoError::Cert(e.to_string()))?;
    let sha1 = cert
        .digest(MessageDigest::sha1())
        .map_err(|e| CryptoError::Cert(e.to_string()))?
        .to_vec();
    let serial = cert
        .serial_number()
        .to_bn()
        .and_then(|b| b.to_dec_str())
        .map_err(|e| CryptoError::Cert(e.to_string()))?
        .to_string();
    let pubkey: PKey<Public> = cert.public_key().map_err(|e| CryptoError::Cert(e.to_string()))?;
    let public_key_der = pubkey.public_key_to_der().map_err(|e| CryptoError::Cert(e.to_string()))?;
    let now = openssl::asn1::Asn1Time::days_from_now(0).map_err(|e| CryptoError::Cert(e.to_string()))?;
    let vencido = cert.not_after() < now;
    Ok(CsdInfo {
        not_before_ts: epoch_secs(cert.not_before())?,
        not_after_ts: epoch_secs(cert.not_after())?,
        rfc: rfc_from_cert(cert)?,
        sha1,
        serial,
        issuer: issuer_dotnet(cert),
        not_before: cert.not_before().to_string(),
        not_after: cert.not_after().to_string(),
        vencido,
        public_key_der,
        cert_der,
    })
}

/// Construye el PFX. Usa 3DES/SHA1 (formato legacy) porque Security.framework
/// (macOS) y Schannel no importan el AES-256 por defecto de OpenSSL 3 (R-3).
pub fn build_csd(cer_der: &[u8], key_der: &[u8], password: &str) -> Result<Csd, CryptoError> {
    let cert = X509::from_der(cer_der).map_err(|e| CryptoError::Cert(e.to_string()))?;
    let pkey = PKey::private_key_from_pkcs8_passphrase(key_der, password.as_bytes())
        .map_err(|e| CryptoError::Key(e.to_string()))?;
    if !cert
        .public_key()
        .map_err(|e| CryptoError::Cert(e.to_string()))?
        .public_eq(&pkey)
    {
        return Err(CryptoError::PairMismatch);
    }
    let info = info_from_cert(&cert)?;
    let pfx = Pkcs12::builder()
        .name("csd")
        .pkey(&pkey)
        .cert(&cert)
        .key_algorithm(Nid::PBE_WITHSHA1AND3_KEY_TRIPLEDES_CBC)
        .cert_algorithm(Nid::PBE_WITHSHA1AND3_KEY_TRIPLEDES_CBC)
        .mac_md(MessageDigest::sha1())
        .build2(password)
        .map_err(|e| CryptoError::Pfx(e.to_string()))?
        .to_der()
        .map_err(|e| CryptoError::Pfx(e.to_string()))?;
    Ok(Csd { pfx, info })
}

/// Lee info de un PFX existente (para reabrir credenciales guardadas).
pub fn info_from_pfx(pfx: &[u8], password: &str) -> Result<CsdInfo, CryptoError> {
    let p = Pkcs12::from_der(pfx)
        .and_then(|p| p.parse2(password))
        .map_err(|e| CryptoError::Pfx(e.to_string()))?;
    let cert = p.cert.ok_or_else(|| CryptoError::Pfx("PFX sin certificado".into()))?;
    info_from_cert(&cert)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::testutil::gen_csd;

    #[test]
    fn extracts_rfc_hash_and_expiry() {
        let t = gen_csd("AAA010101AAA", "secreto123", 365);
        let csd = build_csd(&t.cer_der, &t.key_der, "secreto123").expect("build");
        assert_eq!(csd.info.rfc, "AAA010101AAA");
        assert_eq!(csd.info.sha1.len(), 20);
        assert!(!csd.info.vencido);
        let again = info_from_pfx(&csd.pfx, "secreto123").expect("parse pfx");
        assert_eq!(again.sha1, csd.info.sha1);
    }

    #[test]
    fn expired_flagged() {
        let t = gen_csd("AAA010101AAA", "x", -2);
        let csd = build_csd(&t.cer_der, &t.key_der, "x").expect("build");
        assert!(csd.info.vencido);
    }

    #[test]
    fn mismatched_pair_is_readable_error() {
        let a = gen_csd("AAA010101AAA", "p", 365);
        let b = gen_csd("BBB010101BBB", "p", 365);
        let err = build_csd(&a.cer_der, &b.key_der, "p").expect_err("mismatch");
        assert!(matches!(err, CryptoError::PairMismatch));
        assert!(err.to_string().contains("CER/KEY"));
    }

    #[test]
    fn wrong_password() {
        let a = gen_csd("AAA010101AAA", "p", 365);
        assert!(matches!(build_csd(&a.cer_der, &a.key_der, "q"), Err(CryptoError::Key(_))));
    }
}

