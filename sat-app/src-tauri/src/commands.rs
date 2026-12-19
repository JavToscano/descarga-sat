use crate::state::Shared;
use sat_core::config::Config;
use sat_core::repo::{self, Contribuyente};
use sat_core::reportes::{self, FiltroBitacora, FiltroSolicitudes, Tabla};
use tauri::State;

type R<T> = Result<T, String>;
fn s<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[tauri::command]
pub async fn contribuyentes_list(
    st: State<'_, Shared>,
    buscar: Option<String>,
) -> R<Vec<Contribuyente>> {
    let pool = st.pool().await?;
    repo::contribuyente_list(&pool, buscar.as_deref())
        .await
        .map_err(s)
}

#[tauri::command]
pub async fn contribuyente_save(st: State<'_, Shared>, rfc: String, nombre: String) -> R<i64> {
    let pool = st.pool().await?;
    repo::contribuyente_create(&pool, &rfc, &nombre)
        .await
        .map_err(|e| match e.to_string() {
            m if m.contains("Duplicate") => format!("El RFC {rfc} ya está registrado"),
            m => m,
        })
}

#[tauri::command]
pub async fn contribuyente_delete(st: State<'_, Shared>, id: i64) -> R<()> {
    let pool = st.pool().await?;
    repo::contribuyente_delete(&pool, id)
        .await
        .map(|_| ())
        .map_err(|e| {
            let m = e.to_string();
            if m.contains("foreign key") {
                "Tiene solicitudes registradas; no se puede eliminar.".into()
            } else {
                m
            }
        })
}

#[tauri::command]
pub async fn solicitudes_list(
    st: State<'_, Shared>,
    estado: Option<i8>,
    contribuyente_id: Option<i64>,
) -> R<Tabla> {
    let pool = st.pool().await?;
    reportes::solicitudes(
        &pool,
        &FiltroSolicitudes {
            contribuyente_id,
            estado,
            ..Default::default()
        },
    )
    .await
    .map_err(s)
}

#[tauri::command]
pub async fn paquetes_list(st: State<'_, Shared>, solicitud_id: i64) -> R<Tabla> {
    let pool = st.pool().await?;
    reportes::paquetes(&pool, solicitud_id).await.map_err(s)
}

async fn tabla_de(st: &Shared, tipo: &str, contribuyente_id: Option<i64>) -> R<Tabla> {
    let pool = st.pool().await?;
    match tipo {
        "solicitudes" => {
            reportes::solicitudes(
                &pool,
                &FiltroSolicitudes {
                    contribuyente_id,
                    ..Default::default()
                },
            )
            .await
        }
        "no-importados" => reportes::no_importados(&pool, contribuyente_id).await,
        "resumen" => reportes::resumen(&pool).await,
        "listas" => sat_core::listas::emisores_en_listas(&pool, contribuyente_id).await,
        "bitacora" => reportes::bitacora(&pool, &FiltroBitacora::default()).await,
        o => return Err(format!("Reporte desconocido: {o}")),
    }
    .map_err(s)
}

#[tauri::command]
pub async fn reporte(
    st: State<'_, Shared>,
    tipo: String,
    contribuyente_id: Option<i64>,
) -> R<Tabla> {
    tabla_de(&st, &tipo, contribuyente_id).await
}

#[tauri::command]
pub async fn reporte_exportar(st: State<'_, Shared>, tipo: String, path: String) -> R<usize> {
    let t = tabla_de(&st, &tipo, None).await?;
    std::fs::write(&path, t.to_csv()).map_err(|e| format!("No se pudo escribir {path}: {e}"))?;
    Ok(t.rows.len())
}

#[tauri::command]
pub async fn bitacora(
    st: State<'_, Shared>,
    entidad: Option<String>,
    limite: Option<u32>,
) -> R<Tabla> {
    let pool = st.pool().await?;
    reportes::bitacora(
        &pool,
        &FiltroBitacora {
            entidad: entidad.filter(|e| !e.is_empty()),
            limite,
            ..Default::default()
        },
    )
    .await
    .map_err(s)
}

#[tauri::command]
pub async fn config_get(st: State<'_, Shared>) -> R<Config> {
    Ok(st.inner.lock().await.cfg.clone())
}

/// Guarda config.toml, reconecta (y migra) al DSN nuevo sin reiniciar la app.
#[tauri::command]
pub async fn config_set(st: State<'_, Shared>, cfg: Config) -> R<()> {
    let pool = sat_core::db::cambiar_dsn(&cfg.mysql_dsn, 8)
        .await
        .map_err(|e| format!("No se pudo conectar a MySQL: {e}"))?;
    cfg.save(&st.dirs.config_file()).map_err(s)?;
    let mut g = st.inner.lock().await;
    g.cfg = cfg;
    g.pool = Some(pool);
    Ok(())
}

#[tauri::command]
pub async fn db_probar(dsn: String) -> R<()> {
    sat_core::db::probar_dsn(&dsn).await.map_err(s)
}

/// Descarga y actualiza los listados del SAT. Devuelve una línea por lista.
#[tauri::command]
pub async fn listas_actualizar(st: State<'_, Shared>) -> R<Vec<String>> {
    use sat_core::listas::{descargar_y_actualizar, Lista};
    let pool = st.pool().await?;
    let mut out = vec![];
    for l in Lista::TODAS {
        out.push(match descargar_y_actualizar(&pool, l, None).await {
            Ok(r) => format!(
                "{}: {} registros{}",
                r.lista,
                r.registros,
                if r.cambiado { "" } else { " (sin cambios)" }
            ),
            Err(e) => format!("{}: error — {e}", l.codigo()),
        });
    }
    Ok(out)
}

#[tauri::command]
pub async fn listas_estado(st: State<'_, Shared>) -> R<Tabla> {
    let pool = st.pool().await?;
    sat_core::listas::estado(&pool).await.map_err(s)
}

/// Errores de la interfaz (JS) al archivo de registro, para poder diagnosticarlos después.
#[tauri::command]
pub fn log_frontend(nivel: String, mensaje: String) {
    match nivel.as_str() {
        "error" => tracing::error!(target: "ui", "{mensaje}"),
        "warn" => tracing::warn!(target: "ui", "{mensaje}"),
        _ => tracing::info!(target: "ui", "{mensaje}"),
    }
}

/// Carpeta de registros y diagnósticos (para mostrarla en Configuración).
#[tauri::command]
pub fn logs_dir(st: State<'_, Shared>) -> String {
    st.dirs.logs().to_string_lossy().into_owned()
}

/// Abre la carpeta de registros en el explorador del sistema.
#[tauri::command]
pub fn logs_abrir(st: State<'_, Shared>) -> R<()> {
    let d = st.dirs.logs();
    std::fs::create_dir_all(&d).map_err(s)?;
    let visor = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(visor)
        .arg(&d)
        .spawn()
        .map(|_| ())
        .map_err(s)
}
