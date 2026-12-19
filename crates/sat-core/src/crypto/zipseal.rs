//! Re-cifrado ASEGURAR_MET_PET (F2.8, FR-09). FLUJO §7.
use crate::error::ImportError;
use std::io::{Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{AesMode, ZipArchive, ZipWriter};

/// Password derivada del RFC (Sesion.cs:2646): caracteres en los índices 0,2,4,6,8,10
/// concatenados + suma de los bytes ASCII del RFC.
pub fn password_from_rfc(rfc: &str) -> String {
    let chars: Vec<char> = rfc.chars().collect();
    let head: String = [0usize, 2, 4, 6, 8, 10]
        .iter()
        .filter_map(|&i| chars.get(i))
        .collect();
    let sum: u32 = rfc.bytes().map(u32::from).sum();
    format!("{head}{sum}")
}

fn zerr<E: std::fmt::Display>(e: E) -> ImportError {
    ImportError::Zip(e.to_string())
}

/// Re-escribe `src` en `dst` con cada entrada cifrada (AES-256). Devuelve nº de entradas.
pub fn reseal(src: &Path, dst: &Path, password: &str) -> Result<usize, ImportError> {
    let mut ar = ZipArchive::new(std::fs::File::open(src)?).map_err(zerr)?;
    let mut w = ZipWriter::new(std::fs::File::create(dst)?);
    let opts = SimpleFileOptions::default().with_aes_encryption(AesMode::Aes256, password);
    let mut n = 0;
    for i in 0..ar.len() {
        let mut f = ar.by_index(i).map_err(zerr)?;
        if f.is_dir() {
            continue;
        }
        w.start_file(f.name().to_string(), opts).map_err(zerr)?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let k = f.read(&mut buf)?;
            if k == 0 {
                break;
            }
            w.write_all(&buf[..k])?;
        }
        n += 1;
    }
    w.finish().map_err(zerr)?;
    Ok(n)
}

/// Cuenta entradas (archivos) de un zip sin descomprimir.
pub fn count_entries(path: &Path) -> Result<usize, ImportError> {
    let mut ar = ZipArchive::new(std::fs::File::open(path)?).map_err(zerr)?;
    let mut n = 0;
    for i in 0..ar.len() {
        if !ar.by_index_raw(i).map_err(zerr)?.is_dir() {
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_fixture() {
        // AAA010101AAA → "AA111A" + (6*65 + 3*48 + 3*49 = 681)
        assert_eq!(password_from_rfc("AAA010101AAA"), "AA111A681");
        // persona física (13): índices 0,2,4,6,8,10 de "XAXX010101000"
        assert_eq!(
            password_from_rfc("XAXX010101000"),
            format!(
                "XX0000{}",
                "XAXX010101000".bytes().map(u32::from).sum::<u32>()
            )
        );
    }

    #[test]
    fn reseal_roundtrip_needs_password() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.zip");
        {
            let mut w = ZipWriter::new(std::fs::File::create(&src).unwrap());
            w.start_file("uno.xml", SimpleFileOptions::default())
                .unwrap();
            w.write_all(b"<a/>").unwrap();
            w.start_file("dos.xml", SimpleFileOptions::default())
                .unwrap();
            w.write_all(b"<b/>").unwrap();
            w.finish().unwrap();
        }
        let dst = dir.path().join("b.zip");
        let pw = password_from_rfc("AAA010101AAA");
        assert_eq!(reseal(&src, &dst, &pw).unwrap(), 2);
        let mut ar = ZipArchive::new(std::fs::File::open(&dst).unwrap()).unwrap();
        assert!(ar.by_index(0).is_err(), "sin password no abre");
        let mut s = String::new();
        ar.by_index_decrypt(0, pw.as_bytes())
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        assert_eq!(s, "<a/>");
        assert_eq!(count_entries(&src).unwrap(), 2);
    }
}
