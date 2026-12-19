//! Errores del workspace (F0.5). Todo `Result` público mapea a uno de estos enums.
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("certificado inválido: {0}")]
    Cert(String),
    #[error("llave privada inválida o contraseña incorrecta: {0}")]
    Key(String),
    #[error("el par CER/KEY no corresponde (llave pública distinta)")]
    PairMismatch,
    #[error("no se pudo extraer el RFC del certificado")]
    NoRfc,
    #[error("PFX: {0}")]
    Pfx(String),
    #[error("secreto: {0}")]
    Secret(String),
}

#[derive(Debug, Error)]
pub enum DbError {
    #[error("base de datos: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("migración: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("parámetro '{0}' con valor inválido: {1}")]
    Param(String, String),
}

#[derive(Debug, Error)]
pub enum ImportError {
    #[error("zip: {0}")]
    Zip(String),
    #[error("xml: {0}")]
    Xml(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Error)]
pub enum SatError {
    #[error("transporte HTTP: {0}")]
    Http(#[from] reqwest::Error),
    #[error("respuesta SOAP inválida: {0}")]
    Protocol(String),
    #[error("SAT rechazó la operación: código {code} — {mensaje}")]
    Rechazo { code: String, mensaje: String },
    #[error("paquete vencido (código {0}); hay que re-solicitar")]
    PaqueteVencido(String),
    #[error("paquete aún no disponible (código {0})")]
    PaquetePendiente(String),
    #[error("token expirado y el reintento también falló")]
    TokenExpirado,
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("config: {0}")]
    Invalid(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("toml: {0}")]
    Toml(#[from] toml::de::Error),
}

#[derive(Debug, Error)]
pub enum EngineError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Sat(#[from] SatError),
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error(transparent)]
    Import(#[from] ImportError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Invalid(String),
}

impl From<sqlx::Error> for EngineError {
    fn from(e: sqlx::Error) -> Self {
        EngineError::Db(e.into())
    }
}
