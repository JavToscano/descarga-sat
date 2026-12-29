//! Configuración (F0.3): config.toml + directorios de app-data por OS.
use crate::error::ConfigError;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DbTipo {
    Mysql,
    Sqlite,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// `None` = todavía no se elige (primer arranque).
    pub db_tipo: Option<DbTipo>,
    /// Archivo SQLite; `None` = `descarga-sat.db` en los datos de la app.
    pub sqlite_path: Option<PathBuf>,
    pub mysql_dsn: String,
    pub descargas_dir: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            db_tipo: None,
            sqlite_path: None,
            mysql_dsn: "mysql://root@127.0.0.1:3306/descarga_sat".into(),
            descargas_dir: None,
        }
    }
}

impl Config {
    pub fn from_toml(s: &str) -> Result<Self, ConfigError> {
        Ok(toml::from_str(s)?)
    }

    /// Archivo SQLite en uso. Una ruta relativa cuelga de los datos de la app (instalación portátil).
    pub fn sqlite_file(&self, dirs: &AppDirs) -> PathBuf {
        match &self.sqlite_path {
            Some(p) if !p.as_os_str().is_empty() => dirs.root.join(p),
            _ => dirs.root.join("descarga-sat.db"),
        }
    }

    /// Cadena de conexión del motor elegido (MySQL si no se ha elegido).
    pub fn dsn(&self, dirs: &AppDirs) -> String {
        match self.db_tipo {
            Some(DbTipo::Sqlite) => format!("sqlite:{}", self.sqlite_file(dirs).display()),
            _ => self.mysql_dsn.clone(),
        }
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
            Ok(s) => {
                let mut c = Self::from_toml(&s)?;
                // Un config.toml anterior a la elección de motor es de una instalación con MySQL.
                c.db_tipo.get_or_insert(DbTipo::Mysql);
                Ok(c)
            }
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
        Ok(Self {
            root: pd.data_dir().to_path_buf(),
        })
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
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn defaults_and_override() {
        let c = Config::from_toml(
            "mysql_dsn = \"mysql://x@h/d\"\n# claves viejas se ignoran\npoll_interval_secs = 60",
        )
        .unwrap_or_default();
        assert_eq!(c.mysql_dsn, "mysql://x@h/d");
    }

    #[test]
    fn eleccion_de_motor() {
        let dir = tempfile::tempdir().expect("tmp");
        let dirs = AppDirs::at(dir.path());
        let nuevo = Config::load(&dirs.config_file()).expect("sin archivo");
        assert_eq!(nuevo.db_tipo, None, "primer arranque: hay que preguntar");

        std::fs::write(dirs.config_file(), "mysql_dsn = \"mysql://x@h/d\"").expect("w");
        let previo = Config::load(&dirs.config_file()).expect("previo");
        assert_eq!(previo.db_tipo, Some(DbTipo::Mysql));
        assert_eq!(previo.dsn(&dirs), "mysql://x@h/d");

        let c = Config {
            db_tipo: Some(DbTipo::Sqlite),
            ..Config::default()
        };
        c.save(&dirs.config_file()).expect("save");
        let c = Config::load(&dirs.config_file()).expect("load");
        assert_eq!(
            c.dsn(&dirs),
            format!("sqlite:{}", dir.path().join("descarga-sat.db").display())
        );
    }

    #[test]
    fn missing_file_gives_defaults() {
        let c = Config::load(Path::new("/nonexistent/x.toml")).unwrap_or_default();
        assert!(c.mysql_dsn.starts_with("mysql://"));
    }
}
