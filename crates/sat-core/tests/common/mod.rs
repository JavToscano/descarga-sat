#![allow(clippy::expect_used, dead_code)]
//! Bases desechables: SQLite siempre; MySQL además si `DATABASE_URL` está definida.
use sat_core::db::{self, Db};

pub struct Base {
    pub db: Db,
    _dir: Option<tempfile::TempDir>,
    mysql: Option<(Db, String)>,
}

impl Base {
    pub async fn cerrar(self) {
        self.db.close().await;
        if let Some((Db::MySql(admin), nombre)) = &self.mysql {
            sqlx::query(&format!("DROP DATABASE {nombre}"))
                .execute(admin)
                .await
                .expect("drop");
        }
    }
}

pub async fn bases() -> Vec<Base> {
    let dir = tempfile::tempdir().expect("tmp");
    // Con espacio en la ruta, como «Application Support» en macOS.
    let dsn = format!("sqlite:{}", dir.path().join("con espacio/t.db").display());
    let mut out = vec![Base {
        db: db::cambiar_dsn(&dsn, 4).await.expect("sqlite"),
        _dir: Some(dir),
        mysql: None,
    }];
    let Ok(url) = std::env::var("DATABASE_URL") else {
        eprintln!("DATABASE_URL no definida: solo se prueba SQLite");
        return out;
    };
    let admin = db::connect(&url, 2).await.expect("admin");
    let nombre = format!("t_{:x}", rand::random::<u64>());
    let Db::MySql(p) = &admin else {
        panic!("DATABASE_URL debe ser de MySQL")
    };
    sqlx::query(&format!("CREATE DATABASE {nombre}"))
        .execute(p)
        .await
        .expect("create");
    let dsn = format!("{}/{nombre}", url.rsplit_once('/').expect("dsn").0);
    out.push(Base {
        db: db::cambiar_dsn(&dsn, 4).await.expect("mysql"),
        _dir: None,
        mysql: Some((admin, nombre)),
    });
    out
}
