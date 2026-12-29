//! Errores del workspace (F0.5). Todo `Result` público mapea a uno de estos enums.
use thiserror::Error;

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
    Import(#[from] ImportError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Invalid(String),
}

impl EngineError {
    fn db_error(&self) -> Option<&dyn sqlx::error::DatabaseError> {
        match self {
            EngineError::Db(DbError::Sqlx(e)) => e.as_database_error(),
            _ => None,
        }
    }
    /// Se violó una llave única (registro duplicado), en cualquiera de los motores.
    pub fn es_duplicado(&self) -> bool {
        self.db_error().is_some_and(|e| e.is_unique_violation())
    }
    /// Se violó una llave foránea (hay registros que dependen de este).
    pub fn es_referencia(&self) -> bool {
        self.db_error()
            .is_some_and(|e| e.is_foreign_key_violation())
    }
}

impl From<sqlx::Error> for EngineError {
    fn from(e: sqlx::Error) -> Self {
        EngineError::Db(e.into())
    }
}
