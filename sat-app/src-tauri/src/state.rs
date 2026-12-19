use sat_core::config::{AppDirs, Config};
use sqlx::mysql::MySqlPool;
use std::sync::Arc;
use tokio::sync::Mutex;

pub struct Inner {
    pub cfg: Config,
    pub pool: Option<MySqlPool>,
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

    /// Conecta (y migra) la primera vez que se necesita; así la app abre aunque MySQL no esté.
    pub async fn pool(&self) -> Result<MySqlPool, String> {
        // No retener el candado mientras se conecta: con un DSN malo la espera dura 30 s y
        // dejaría la pantalla de Configuración (que lee la config) bloqueada sin poder corregirlo.
        let dsn = {
            let g = self.inner.lock().await;
            if let Some(p) = &g.pool {
                return Ok(p.clone());
            }
            g.cfg.mysql_dsn.clone()
        };
        let pool = sat_core::db::cambiar_dsn(&dsn, 8)
            .await
            .map_err(|e| format!("No se pudo conectar a MySQL: {e}"))?;
        let mut g = self.inner.lock().await;
        if let Some(p) = &g.pool {
            return Ok(p.clone()); // otro llamador conectó mientras tanto
        }
        g.pool = Some(pool.clone());
        Ok(pool)
    }
}
