use crate::config::AppDirs;
use crate::crypto::{pfx::info_from_pfx, secrets};
use crate::error::{EngineError, SatError};
use crate::sat::{Endpoints, SatClient};
use futures_util::future::BoxFuture;
use sqlx::mysql::MySqlPool;
use sqlx::Row;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Entrega el cliente SAT (con la identidad CSD) de un contribuyente.
pub trait ClientProvider: Send + Sync {
    fn client(&self, contribuyente_id: i64) -> BoxFuture<'_, Result<Arc<SatClient>, SatError>>;
}

/// Producción: PFX en app-data + contraseña en el keyring del SO.
pub struct CredentialProvider {
    pool: MySqlPool,
    _dirs: AppDirs,
    endpoints: Endpoints,
    cache: Mutex<HashMap<i64, Arc<SatClient>>>,
}

impl CredentialProvider {
    pub fn new(pool: MySqlPool, dirs: AppDirs, endpoints: Endpoints) -> Self {
        Self { pool, _dirs: dirs, endpoints, cache: Mutex::new(HashMap::new()) }
    }

    async fn load(&self, id: i64) -> Result<SatClient, EngineError> {
        let row = sqlx::query(
            "SELECT pfx_path, keyring_ref FROM credenciales_csd WHERE contribuyente_id = ? ORDER BY not_after DESC LIMIT 1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| EngineError::Invalid(format!("contribuyente {id} sin CSD cargado")))?;
        let path: String = row.try_get("pfx_path")?;
        let kr: Option<String> = row.try_get("keyring_ref")?;
        let pass = secrets::keyring_get(&kr.ok_or_else(|| EngineError::Invalid("CSD sin keyring_ref".into()))?)?;
        let pfx = std::fs::read(path)?;
        let info = info_from_pfx(&pfx, &pass)?;
        Ok(SatClient::new(&pfx, &pass, &info, self.endpoints.clone())?)
    }
}

impl ClientProvider for CredentialProvider {
    fn client(&self, id: i64) -> BoxFuture<'_, Result<Arc<SatClient>, SatError>> {
        Box::pin(async move {
            if let Some(c) = self.cache.lock().await.get(&id) {
                return Ok(c.clone());
            }
            let c = Arc::new(self.load(id).await.map_err(|e| SatError::Protocol(e.to_string()))?);
            self.cache.lock().await.insert(id, c.clone());
            Ok(c)
        })
    }
}
