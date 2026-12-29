use sat_core::config::{AppDirs, Config};
use sat_core::db::Db;
use std::sync::Arc;
use tokio::sync::Mutex;

pub struct Inner {
    pub cfg: Config,
    pub pool: Option<Db>,
}

pub struct Shared {
    pub dirs: AppDirs,
    pub inner: Arc<Mutex<Inner>>,
}

impl Shared {
    pub fn new() -> Result<Self, String> {
        let dirs = AppDirs::system().map_err(|e| e.to_string())?;
        let cfg = Config::load(&dirs.config_file()).map_err(|e| e.to_string())?;
        Ok(Self {
            dirs,
            inner: Arc::new(Mutex::new(Inner { cfg, pool: None })),
        })
    }

    /// Conecta (y migra) la primera vez que se necesita; así la app abre aunque la base no esté.
    pub async fn pool(&self) -> Result<Db, String> {
        // No retener el candado mientras se conecta: con un DSN malo la espera dura 30 s y
        // dejaría la pantalla de Configuración (que lee la config) bloqueada sin poder corregirlo.
        let dsn = {
            let g = self.inner.lock().await;
            if let Some(p) = &g.pool {
                return Ok(p.clone());
            }
            if g.cfg.db_tipo.is_none() {
                return Err("Primero elige la base de datos.".into());
            }
            g.cfg.dsn(&self.dirs)
        };
        let pool = sat_core::db::cambiar_dsn(&dsn, 8)
            .await
            .map_err(|e| format!("No se pudo abrir la base de datos: {e}"))?;
        let mut g = self.inner.lock().await;
        if let Some(p) = &g.pool {
            return Ok(p.clone()); // otro llamador conectó mientras tanto
        }
        g.pool = Some(pool.clone());
        Ok(pool)
    }
}
