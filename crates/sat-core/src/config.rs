//! Configuración (F0.3): config.toml + directorios de app-data por OS.
use crate::error::ConfigError;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub mysql_dsn: String,
    pub descargas_dir: Option<PathBuf>,
    pub poll_interval_secs: u64,
    pub asegurar_met_pet: bool,
    pub max_concurrent_downloads: usize,
    /// Importar automáticamente cada paquete tras descargarlo (F3.2).
    pub import_auto: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mysql_dsn: "mysql://root@127.0.0.1:3306/descarga_sat".into(),
            descargas_dir: None,
            poll_interval_secs: 300,
            asegurar_met_pet: false,
            max_concurrent_downloads: 3,
            import_auto: true,
        }
    }
}

impl Config {
    pub fn from_toml(s: &str) -> Result<Self, ConfigError> {
        Ok(toml::from_str(s)?)
    }

    /// Guarda en TOML (crea el directorio si falta).
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let s = toml::to_string_pretty(self).map_err(|e| ConfigError::Invalid(e.to_string()))?;
        Ok(std::fs::write(path, s)?)
    }

    /// Carga `path`; si no existe devuelve los defaults.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(s) => Self::from_toml(&s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }
}

/// Rutas de app-data (§7 design).
#[derive(Debug, Clone)]
pub struct AppDirs {
    pub root: PathBuf,
}

impl AppDirs {
    /// `DESCARGA_SAT_DATA_DIR` sustituye al directorio del SO (desarrollo, pruebas, instalaciones portátiles).
    pub fn system() -> Result<Self, ConfigError> {
        if let Some(d) = std::env::var_os("DESCARGA_SAT_DATA_DIR") {
            return Ok(Self { root: d.into() });
        }
        let pd = ProjectDirs::from("", "", "descarga-sat")
            .ok_or_else(|| ConfigError::Invalid("sin directorio de datos".into()))?;
        Ok(Self { root: pd.data_dir().to_path_buf() })
    }
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.toml")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn pfx(&self, contribuyente: &str, asunto: &str) -> PathBuf {
        self.root.join("pfx").join(contribuyente).join(format!("{asunto}.pfx"))
    }
    pub fn descargas(&self, cfg: &Config, contribuyente: &str, id_solicitud: &str) -> PathBuf {
        cfg.descargas_dir
            .clone()
            .unwrap_or_else(|| self.root.join("descargas"))
            .join(contribuyente)
            .join(id_solicitud)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_override() {
        let c = Config::from_toml("poll_interval_secs = 60\nasegurar_met_pet = true").unwrap_or_default();
        assert_eq!(c.poll_interval_secs, 60);
        assert!(c.asegurar_met_pet);
        assert_eq!(c.max_concurrent_downloads, 3);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let c = Config::load(Path::new("/nonexistent/x.toml")).unwrap_or_default();
        assert_eq!(c.poll_interval_secs, 300);
    }
}
