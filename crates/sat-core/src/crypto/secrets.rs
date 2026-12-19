//! Almacén de secretos (F1.2, FR-03, NFR-07): keyring del SO + fallback AES-256-GCM.
use crate::error::CryptoError;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use rand::RngCore;

pub const SERVICE: &str = "descarga-sat";

pub fn keyring_user(contribuyente_id: i64, asunto: &str) -> String {
    format!("csd-{contribuyente_id}-{asunto}")
}

fn entry(user: &str) -> Result<keyring::Entry, CryptoError> {
    keyring::Entry::new(SERVICE, user).map_err(|e| CryptoError::Secret(e.to_string()))
}

pub fn keyring_set(user: &str, secret: &str) -> Result<(), CryptoError> {
    entry(user)?.set_password(secret).map_err(|e| CryptoError::Secret(e.to_string()))
}

pub fn keyring_get(user: &str) -> Result<String, CryptoError> {
    entry(user)?.get_password().map_err(|e| CryptoError::Secret(e.to_string()))
}

pub fn keyring_delete(user: &str) -> Result<(), CryptoError> {
    entry(user)?.delete_credential().map_err(|e| CryptoError::Secret(e.to_string()))
}

/// Cifra con AES-256-GCM; salida = nonce(12) || ciphertext. Cabe en `pass_cifrado VARBINARY(256)`.
pub fn encrypt(key: &[u8; 32], plaintext: &str) -> Result<Vec<u8>, CryptoError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| CryptoError::Secret(e.to_string()))?;
    let mut nonce = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce);
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce), plaintext.as_bytes())
        .map_err(|e| CryptoError::Secret(e.to_string()))?;
    let mut out = nonce.to_vec();
    out.extend(ct);
    Ok(out)
}

pub fn decrypt(key: &[u8; 32], blob: &[u8]) -> Result<String, CryptoError> {
    if blob.len() < 13 {
        return Err(CryptoError::Secret("blob demasiado corto".into()));
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| CryptoError::Secret(e.to_string()))?;
    let (nonce, ct) = blob.split_at(12);
    let pt = cipher
        .decrypt(Nonce::from_slice(nonce), ct)
        .map_err(|_| CryptoError::Secret("no se pudo descifrar (clave incorrecta)".into()))?;
    String::from_utf8(pt).map_err(|e| CryptoError::Secret(e.to_string()))
}

/// Secret de instalación (32 bytes aleatorios) guardado en el keyring, o creado.
/// NOTA: el diseño pedía derivar con Argon2 de un secret; al ser ya 32 bytes
/// aleatorios no hace falta KDF.
pub fn install_key() -> Result<[u8; 32], CryptoError> {
    const USER: &str = "install-key";
    if let Ok(h) = keyring_get(USER) {
        if let Ok(v) = hex::decode(h) {
            if let Ok(k) = <[u8; 32]>::try_from(v.as_slice()) {
                return Ok(k);
            }
        }
    }
    let mut k = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut k);
    keyring_set(USER, &hex::encode(k))?;
    Ok(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_roundtrip_and_not_plaintext() {
        let key = [7u8; 32];
        let blob = encrypt(&key, "mi-password").expect("enc");
        assert!(!blob.windows(11).any(|w| w == b"mi-password"));
        assert_eq!(decrypt(&key, &blob).expect("dec"), "mi-password");
        assert!(decrypt(&[8u8; 32], &blob).is_err());
        assert!(blob.len() < 256);
    }

    /// Toca el keychain real (puede pedir permiso en macOS): `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn keyring_roundtrip() {
        let u = keyring_user(999, "test");
        keyring_set(&u, "pw").expect("set");
        assert_eq!(keyring_get(&u).expect("get"), "pw");
        keyring_delete(&u).expect("del");
    }
}
