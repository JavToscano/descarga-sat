//! Motor de orquestación (F2.3–F2.6, F2.8, F2.9). Todo estado vive en MySQL (NFR-04):
//! el motor no guarda nada en memoria que no pueda reconstruirse desde la BD.
mod download;
mod import;
mod poll;
mod provider;
mod solicitar;

pub use provider::{ClientProvider, CredentialProvider};

use crate::config::{AppDirs, Config};
use crate::error::EngineError;
use sqlx::mysql::MySqlPool;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

pub struct Engine {
    pub(crate) pool: MySqlPool,
    pub(crate) provider: Arc<dyn ClientProvider>,
    pub(crate) cfg: Config,
    pub(crate) dirs: AppDirs,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TickStats {
    pub verificadas: usize,
    pub listas: usize,
    pub resolicitadas: usize,
    pub paquetes_descargados: usize,
    pub cfdi_importados: usize,
    pub errores: usize,
}

impl Engine {
    /// Escribe en `audit_trail`; un fallo de bitácora nunca interrumpe la operación.
    pub(crate) async fn log(&self, nivel: &str, entidad: &str, id: impl std::fmt::Display, msg: &str) {
        if let Err(e) = crate::db::audit(&self.pool, nivel, entidad, Some(&id.to_string()), msg).await {
            tracing::warn!(error = %e, "no se pudo escribir audit_trail");
        }
    }

    pub fn new(pool: MySqlPool, provider: Arc<dyn ClientProvider>, cfg: Config, dirs: AppDirs) -> Self {
        Self { pool, provider, cfg, dirs }
    }

    /// Un ciclo: sondear → re-solicitar expiradas → descargar.
    pub async fn tick(&self) -> Result<TickStats, EngineError> {
        let mut st = self.poll_once().await?;
        let d = self.download_once().await?;
        st.paquetes_descargados = d.descargados;
        st.errores += d.errores;
        if self.cfg.import_auto {
            st.cfdi_importados = self.import_once().await?;
        }
        Ok(st)
    }

    /// Bucle en background (FR-17). Termina cuando `stop` pasa a `true`.
    /// Ante ciclos fallidos seguidos espacia los reintentos (ver [`espera_con_backoff`]).
    pub async fn run(self: Arc<Self>, mut stop: watch::Receiver<bool>) {
        let every = Duration::from_secs(self.cfg.poll_interval_secs.max(1));
        let mut fallos = 0u32;
        loop {
            match self.tick().await {
                Ok(s) => {
                    fallos = 0;
                    tracing::info!(?s, "tick");
                }
                Err(e) => {
                    fallos = fallos.saturating_add(1);
                    tracing::error!(error = %e, fallos, "tick falló; se reintenta con backoff");
                }
            }
            tokio::select! {
                _ = tokio::time::sleep(espera_con_backoff(every, fallos)) => {}
                r = stop.changed() => { if r.is_err() || *stop.borrow() { break; } }
            }
        }
    }
}

/// Tope del backoff entre ciclos fallidos.
pub const BACKOFF_MAX: Duration = Duration::from_secs(30 * 60);

/// Espera hasta el siguiente ciclo: `base` si todo va bien; con `fallos` seguidos se duplica por fallo
/// hasta [`BACKOFF_MAX`] (nunca menos que `base`). Evita martillar al SAT o a un MySQL caído.
pub fn espera_con_backoff(base: Duration, fallos: u32) -> Duration {
    if fallos == 0 {
        return base;
    }
    let f = 1u32 << fallos.min(10);
    base.saturating_mul(f).min(BACKOFF_MAX.max(base))
}

#[cfg(test)]
mod backoff_tests {
    use super::*;

    #[test]
    fn sin_fallos_es_la_base_y_crece_hasta_el_tope() {
        let b = Duration::from_secs(300);
        assert_eq!(espera_con_backoff(b, 0), b);
        assert_eq!(espera_con_backoff(b, 1), Duration::from_secs(600));
        assert_eq!(espera_con_backoff(b, 2), Duration::from_secs(1200));
        assert_eq!(espera_con_backoff(b, 3), BACKOFF_MAX);
        assert_eq!(espera_con_backoff(b, u32::MAX), BACKOFF_MAX);
    }

    #[test]
    fn nunca_baja_de_la_base_aunque_supere_el_tope() {
        let b = Duration::from_secs(3600);
        assert_eq!(espera_con_backoff(b, 0), b);
        assert_eq!(espera_con_backoff(b, 4), b);
    }
}
