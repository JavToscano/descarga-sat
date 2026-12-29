//! Base de datos (MySQL o SQLite), migraciones y parámetros tipados (F0.2, F0.3).
use crate::error::DbError;
use serde::{de::DeserializeOwned, Serialize};
use sqlx::mysql::{MySqlPool, MySqlPoolOptions, MySqlQueryResult};
use sqlx::sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteQueryResult,
    SqliteSynchronous,
};
use sqlx::Row;
use std::path::Path;
use std::time::Duration;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");
pub static MIGRATOR_SQLITE: sqlx::migrate::Migrator = sqlx::migrate!("./migrations_sqlite");

/// Conexión a cualquiera de los dos motores soportados.
#[derive(Debug, Clone)]
pub enum Db {
    MySql(MySqlPool),
    Sqlite(SqlitePool),
}

/// Ejecuta el mismo bloque con el pool concreto: el código se compila una vez por motor, así las
/// consultas comunes se escriben una sola vez.
#[macro_export]
macro_rules! en_db {
    ($db:expr, |$pool:ident| $cuerpo:expr) => {
        match $db {
            $crate::db::Db::MySql($pool) => $cuerpo,
            $crate::db::Db::Sqlite($pool) => $cuerpo,
        }
    };
}

/// Id autonumérico de la fila recién insertada.
pub trait IdInsertado {
    fn id_insertado(&self) -> i64;
}
impl IdInsertado for MySqlQueryResult {
    fn id_insertado(&self) -> i64 {
        self.last_insert_id() as i64
    }
}
impl IdInsertado for SqliteQueryResult {
    fn id_insertado(&self) -> i64 {
        self.last_insert_rowid()
    }
}

impl Db {
    pub fn es_sqlite(&self) -> bool {
        matches!(self, Db::Sqlite(_))
    }

    /// Elige la versión de una consulta cuando el dialecto difiere.
    pub fn sql<'a>(&self, mysql: &'a str, sqlite: &'a str) -> &'a str {
        if self.es_sqlite() {
            sqlite
        } else {
            mysql
        }
    }

    /// Cola de un `INSERT` que actualiza `columnas` si ya existe la llave única `llave`.
    pub fn al_duplicar(&self, llave: &str, columnas: &[&str]) -> String {
        let set = |f: &dyn Fn(&str) -> String| {
            columnas.iter().map(|c| f(c)).collect::<Vec<_>>().join(", ")
        };
        match self {
            Db::MySql(_) => format!(
                "ON DUPLICATE KEY UPDATE {}",
                set(&|c| format!("{c}=VALUES({c})"))
            ),
            Db::Sqlite(_) => format!(
                "ON CONFLICT({llave}) DO UPDATE SET {}",
                set(&|c| format!("{c}=excluded.{c}"))
            ),
        }
    }

    pub async fn close(&self) {
        en_db!(self, |p| p.close().await)
    }
}

/// `sqlite:<ruta del archivo>` abre (o crea) una base SQLite; cualquier otra cadena es un DSN de MySQL.
pub async fn connect(dsn: &str, max_conns: u32) -> Result<Db, DbError> {
    if let Some(ruta) = dsn.strip_prefix("sqlite:") {
        let ruta = Path::new(ruta);
        if let Some(d) = ruta.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(d).map_err(|e| DbError::Sqlx(e.into()))?;
        }
        // WAL: los reportes pueden leer mientras una descarga importa; busy_timeout: los
        // escritores esperan su turno en vez de fallar.
        let op = SqliteConnectOptions::new()
            .filename(ruta)
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(60));
        let pool = SqlitePoolOptions::new()
            .max_connections(max_conns)
            .connect_with(op)
            .await?;
        return Ok(Db::Sqlite(pool));
    }
    Ok(Db::MySql(
        MySqlPoolOptions::new()
            .max_connections(max_conns)
            .connect(dsn)
            .await?,
    ))
}

/// Idempotente: re-ejecutar no falla.
pub async fn migrate(db: &Db) -> Result<(), DbError> {
    match db {
        Db::MySql(p) => MIGRATOR.run(p).await?,
        Db::Sqlite(p) => MIGRATOR_SQLITE.run(p).await?,
    }
    Ok(())
}

/// `contribuyente_id = None` → alcance APP. El override por contribuyente gana.
pub async fn param_get<T: DeserializeOwned>(
    db: &Db,
    clave: &str,
    contribuyente_id: Option<i64>,
) -> Result<Option<T>, DbError> {
    let ids: Vec<i64> = match contribuyente_id {
        Some(id) => vec![id, 0],
        None => vec![0],
    };
    for id in ids {
        let fila: Option<String> = en_db!(db, |p| {
            sqlx::query("SELECT CAST(valor AS CHAR) AS v FROM parametros WHERE clave = ? AND contribuyente_id = ?")
                .bind(clave)
                .bind(id)
                .fetch_optional(p)
                .await?
                .map(|r| r.try_get("v"))
                .transpose()?
        });
        if let Some(s) = fila {
            let v = serde_json::from_str(&s)
                .map_err(|e| DbError::Param(clave.into(), e.to_string()))?;
            return Ok(Some(v));
        }
    }
    Ok(None)
}

pub async fn param_set<T: Serialize>(
    db: &Db,
    clave: &str,
    contribuyente_id: Option<i64>,
    valor: &T,
) -> Result<(), DbError> {
    let json =
        serde_json::to_string(valor).map_err(|e| DbError::Param(clave.into(), e.to_string()))?;
    let (id, alcance) = match contribuyente_id {
        Some(id) => (id, "CONTRIBUYENTE"),
        None => (0, "APP"),
    };
    let sql = format!(
        "INSERT INTO parametros (clave, contribuyente_id, valor, alcance) VALUES (?, ?, {}, ?) {}",
        db.sql("CAST(? AS JSON)", "?"),
        db.al_duplicar("clave, contribuyente_id", &["valor"]),
    );
    en_db!(db, |p| {
        sqlx::query(&sql)
            .bind(clave)
            .bind(id)
            .bind(json)
            .bind(alcance)
            .execute(p)
            .await?;
    });
    Ok(())
}

pub async fn audit(
    db: &Db,
    nivel: &str,
    entidad: &str,
    entidad_id: Option<&str>,
    mensaje: &str,
) -> Result<(), DbError> {
    en_db!(db, |p| {
        sqlx::query(
            "INSERT INTO audit_trail (nivel, entidad, entidad_id, mensaje) VALUES (?, ?, ?, ?)",
        )
        .bind(nivel)
        .bind(entidad)
        .bind(entidad_id)
        .bind(mensaje)
        .execute(p)
        .await?;
    });
    Ok(())
}

/// Prueba un DSN (pantalla de configuración): conecta y ejecuta `SELECT 1`.
pub async fn probar_dsn(dsn: &str) -> Result<(), DbError> {
    let db = connect(dsn, 1).await?;
    en_db!(&db, |p| {
        sqlx::query("SELECT 1").execute(p).await?;
    });
    db.close().await;
    Ok(())
}

/// Cambia de base sin reiniciar: conecta al DSN nuevo, migra y devuelve la conexión lista.
pub async fn cambiar_dsn(dsn: &str, max_conns: u32) -> Result<Db, DbError> {
    let db = connect(dsn, max_conns).await?;
    migrate(&db).await?;
    Ok(db)
}
