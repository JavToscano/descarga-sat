#![allow(clippy::expect_used)] // helper solo para tests/mock

//! Generador de CSD de prueba (CER DER + KEY PKCS#8 cifrado DER). Solo para tests/mock.
use openssl::asn1::Asn1Time;
use openssl::bn::BigNum;
use openssl::hash::MessageDigest;
use openssl::pkey::PKey;
use openssl::rsa::Rsa;
use openssl::symm::Cipher;
use openssl::x509::{X509Builder, X509NameBuilder};

pub struct TestCsd {
    pub cer_der: Vec<u8>,
    pub key_der: Vec<u8>,
}

/// `days` negativo → ya vencido.
pub fn gen_csd(rfc: &str, password: &str, days: i32) -> TestCsd {
    gen(rfc, password, days).expect("gen_csd")
}

fn gen(rfc: &str, password: &str, days: i32) -> Result<TestCsd, openssl::error::ErrorStack> {
    let rsa = Rsa::generate(2048)?;
    let pkey = PKey::from_rsa(rsa)?;
    let mut name = X509NameBuilder::new()?;
    name.append_entry_by_text("CN", "CSD PRUEBA")?;
    name.append_entry_by_text("O", "PRUEBA SA DE CV")?;
    let oid = openssl::asn1::Asn1Object::from_str("2.5.4.45")?;
    name.append_entry_by_nid(oid.nid(), &format!("{rfc} / XXXX010101HDFXXX00"))
        .or_else(|_| name.append_entry_by_text("serialNumber", &format!("{rfc} / XXXX010101HDFXXX00")))?;
    let name = name.build();
    let mut b = X509Builder::new()?;
    b.set_version(2)?;
    let serial = BigNum::from_u32(0x1234_5678)?.to_asn1_integer()?;
    b.set_serial_number(&serial)?;
    b.set_subject_name(&name)?;
    b.set_issuer_name(&name)?;
    b.set_pubkey(&pkey)?;
    let (nb, na) = if days >= 0 {
        (Asn1Time::days_from_now(0)?, Asn1Time::days_from_now(days as u32)?)
    } else {
        // vencido: rango en el pasado vía string ASN.1
        (Asn1Time::from_str("20150101000000Z")?, Asn1Time::from_str("20160101000000Z")?)
    };
    b.set_not_before(&nb)?;
    b.set_not_after(&na)?;
    b.sign(&pkey, MessageDigest::sha256())?;
    let cer_der = b.build().to_der()?;
    let key_der = pkey.private_key_to_pkcs8_passphrase(Cipher::aes_256_cbc(), password.as_bytes())?;
    Ok(TestCsd { cer_der, key_der })
}
