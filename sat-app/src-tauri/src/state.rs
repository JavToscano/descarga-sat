use sat_core::config::{AppDirs, Config};
use sat_core::engine::{CredentialProvider, Engine};
use sat_core::sat::Endpoints;
use serde::Serialize;
use sqlx::mysql::MySqlPool;
use std::sync::Arc;
use tokio::sync::{watch, Mutex};

#[derive(Debug, Clone, Default, Serialize)]
pub struct MotorStatus {
    pub running: bool,
    pub last_tick: Option<String>,
    pub stats: Option<sat_core::engine::TickStats>,
    pub last_error: Option<String>,
}

pub struct Inner {
    pub cfg: Config,
    pub pool: Option<MySqlPool>,
    pub engine: Option<Arc<Engine>>,
    pub stop: Option<watch::Sender<bool>>,
    pub status: MotorStatus,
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
            inner: Arc::new(Mutex::new(Inner { cfg, pool: None, engine: None, stop: None, status: MotorStatus::default() })),
        })
    }

    /// Conecta (y migra) la primera vez que se necesita; así la app abre aunque MySQL no esté.
    pub async fn engine(&self) -> Result<(MySqlPool, Arc<Engine>), String> {
        // No retener el candado mientras se conecta: con un DSN malo la espera dura 30 s y
        // dejaría la pantalla de Configuración (que lee la config) bloqueada sin poder corregirlo.
        let (dsn, cfg) = {
            let g = self.inner.lock().await;
            if let (Some(p), Some(e)) = (&g.pool, &g.engine) {
                return Ok((p.clone(), e.clone()));
            }
            (g.cfg.mysql_dsn.clone(), g.cfg.clone())
        };
        let pool = sat_core::db::cambiar_dsn(&dsn, 8).await.map_err(|e| format!("No se pudo conectar a MySQL: {e}"))?;
        let provider = Arc::new(CredentialProvider::new(pool.clone(), self.dirs.clone(), Endpoints::Sat));
        let engine = Arc::new(Engine::new(pool.clone(), provider, cfg, self.dirs.clone()));
        let mut g = self.inner.lock().await;
        if let (Some(p), Some(e)) = (&g.pool, &g.engine) {
            return Ok((p.clone(), e.clone())); // otro llamador conectó mientras tanto
        }
        g.pool = Some(pool.clone());
        g.engine = Some(engine.clone());
        Ok((pool, engine))
    }
}
