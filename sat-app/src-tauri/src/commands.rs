use crate::state::{MotorStatus, Shared};
use chrono::NaiveDateTime;
use sat_core::config::Config;
use sat_core::reportes::{self, FiltroBitacora, FiltroSolicitudes, Tabla};
use sat_core::repo::{self, Contribuyente, CsdImportado};
use sat_core::sat::solicita::{SolicitudParams, TipoSolicitud};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};

type R<T> = Result<T, String>;
fn s<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[tauri::command]
pub async fn contribuyentes_list(st: State<'_, Shared>, buscar: Option<String>) -> R<Vec<Contribuyente>> {
    let (pool, _) = st.engine().await?;
    repo::contribuyente_list(&pool, buscar.as_deref()).await.map_err(s)
}

#[tauri::command]
pub async fn contribuyente_save(st: State<'_, Shared>, rfc: String, nombre: String) -> R<i64> {
    let (pool, _) = st.engine().await?;
    repo::contribuyente_create(&pool, &rfc, &nombre).await.map_err(|e| match e.to_string() {
        m if m.contains("Duplicate") => format!("El RFC {rfc} ya está registrado"),
        m => m,
    })
}

#[tauri::command]
pub async fn contribuyente_delete(st: State<'_, Shared>, id: i64) -> R<()> {
    let (pool, _) = st.engine().await?;
    repo::contribuyente_delete(&pool, id).await.map(|_| ()).map_err(|e| {
        let m = e.to_string();
        if m.contains("foreign key") { "Tiene solicitudes registradas; no se puede eliminar.".into() } else { m }
    })
}

#[tauri::command]
pub async fn csd_importar(
    st: State<'_, Shared>,
    contribuyente_id: i64,
    cer: String,
    key: String,
    password: String,
) -> R<CsdImportado> {
    let (pool, _) = st.engine().await?;
    repo::csd_importar(&pool, &st.dirs, contribuyente_id, &PathBuf::from(cer), &PathBuf::from(key), &password)
        .await
        .map_err(s)
}

#[derive(Deserialize)]
pub struct NuevaSolicitud {
    contribuyente_id: i64,
    tipo: String,
    desde: String,
    hasta: String,
    meta: bool,
    rfc_receptores: Vec<String>,
    complemento: Option<String>,
}

fn fecha(v: &str) -> R<NaiveDateTime> {
    NaiveDateTime::parse_from_str(v, "%Y-%m-%dT%H:%M:%S").map_err(|_| format!("Fecha inválida: {v}"))
}

#[tauri::command]
pub async fn solicitud_crear(st: State<'_, Shared>, solicitud: NuevaSolicitud) -> R<Vec<i64>> {
    let (_, eng) = st.engine().await?;
    let tipo = match solicitud.tipo.as_str() {
        "emitidos" => TipoSolicitud::Emitidos,
        "recibidos" => TipoSolicitud::Recibidos,
        "retenciones" => TipoSolicitud::Retenciones,
        o => return Err(format!("Tipo desconocido: {o}")),
    };
    let (ini, fin) = (fecha(&solicitud.desde)?, fecha(&solicitud.hasta)?);
    if solicitud.meta {
        return eng.solicitar_meta(solicitud.contribuyente_id, tipo, ini, fin).await.map_err(s);
    }
    let mut p = SolicitudParams::new(tipo, ini, fin);
    p.rfc_receptores = solicitud.rfc_receptores;
    p.complemento = solicitud.complemento;
    eng.solicitar(solicitud.contribuyente_id, &p).await.map(|id| vec![id]).map_err(s)
}

#[tauri::command]
pub async fn solicitudes_list(st: State<'_, Shared>, estado: Option<i8>, contribuyente_id: Option<i64>) -> R<Tabla> {
    let (pool, _) = st.engine().await?;
    reportes::solicitudes(&pool, &FiltroSolicitudes { contribuyente_id, estado, ..Default::default() }).await.map_err(s)
}

#[tauri::command]
pub async fn paquetes_list(st: State<'_, Shared>, solicitud_id: i64) -> R<Tabla> {
    let (pool, _) = st.engine().await?;
    reportes::paquetes(&pool, solicitud_id).await.map_err(s)
}

#[derive(Serialize)]
pub struct ResultadoImport {
    total: usize,
    importados: usize,
    errores: usize,
}

#[tauri::command]
pub async fn paquete_importar(st: State<'_, Shared>, paquete_id: i64) -> R<ResultadoImport> {
    let (_, eng) = st.engine().await?;
    let r = eng.importar_paquete(paquete_id).await.map_err(s)?;
    Ok(ResultadoImport { total: r.total, importados: r.importados, errores: r.errores.len() })
}

async fn tabla_de(st: &Shared, tipo: &str, contribuyente_id: Option<i64>) -> R<Tabla> {
    let (pool, _) = st.engine().await?;
    match tipo {
        "solicitudes" => reportes::solicitudes(&pool, &FiltroSolicitudes { contribuyente_id, ..Default::default() }).await,
        "no-importados" => reportes::no_importados(&pool, contribuyente_id).await,
        "resumen" => reportes::resumen(&pool).await,
        "listas" => sat_core::listas::emisores_en_listas(&pool, contribuyente_id).await,
        "bitacora" => reportes::bitacora(&pool, &FiltroBitacora::default()).await,
        o => return Err(format!("Reporte desconocido: {o}")),
    }
    .map_err(s)
}

#[tauri::command]
pub async fn reporte(st: State<'_, Shared>, tipo: String, contribuyente_id: Option<i64>) -> R<Tabla> {
    tabla_de(&st, &tipo, contribuyente_id).await
}

#[tauri::command]
pub async fn reporte_exportar(st: State<'_, Shared>, tipo: String, path: String) -> R<usize> {
    let t = tabla_de(&st, &tipo, None).await?;
    std::fs::write(&path, t.to_csv()).map_err(|e| format!("No se pudo escribir {path}: {e}"))?;
    Ok(t.rows.len())
}

#[tauri::command]
pub async fn bitacora(st: State<'_, Shared>, entidad: Option<String>, limite: Option<u32>) -> R<Tabla> {
    let (pool, _) = st.engine().await?;
    reportes::bitacora(&pool, &FiltroBitacora { entidad: entidad.filter(|e| !e.is_empty()), limite, ..Default::default() })
        .await
        .map_err(s)
}

#[tauri::command]
pub async fn motor_status(st: State<'_, Shared>) -> R<MotorStatus> {
    Ok(st.inner.lock().await.status.clone())
}

fn ahora() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

#[tauri::command]
pub async fn motor_start(app: AppHandle, st: State<'_, Shared>) -> R<()> {
    let (_, eng) = st.engine().await?;
    let mut g = st.inner.lock().await;
    if g.status.running {
        return Ok(());
    }
    let every = Duration::from_secs(g.cfg.poll_interval_secs.max(30));
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    g.stop = Some(tx);
    g.status.running = true;
    let inner = st.inner.clone();
    drop(g);
    // Se emite tras cada ciclo; la UI recarga la bandeja con ese evento (FR-17).
    tauri::async_runtime::spawn(async move {
        let mut fallos = 0u32;
        loop {
            let res = eng.tick().await;
            let snapshot = {
                let mut g = inner.lock().await;
                g.status.last_tick = Some(ahora());
                match res {
                    Ok(stats) => {
                        fallos = 0;
                        g.status.stats = Some(stats);
                        g.status.last_error = None;
                    }
                    Err(e) => {
                        fallos = fallos.saturating_add(1);
                        g.status.last_error = Some(e.to_string());
                    }
                }
                g.status.clone()
            };
            app.emit("engine://progress", snapshot).ok();
            tokio::select! {
                _ = tokio::time::sleep(sat_core::engine::espera_con_backoff(every, fallos)) => {}
                r = rx.changed() => { if r.is_err() || *rx.borrow() { break; } }
            }
        }
        let mut g = inner.lock().await;
        g.status.running = false;
        app.emit("engine://progress", g.status.clone()).ok();
    });
    Ok(())
}

#[tauri::command]
pub async fn motor_stop(st: State<'_, Shared>) -> R<()> {
    let mut g = st.inner.lock().await;
    if let Some(tx) = g.stop.take() {
        tx.send(true).ok();
    }
    g.status.running = false;
    Ok(())
}

/// Un ciclo inmediato (botón "Actualizar ahora").
#[tauri::command]
pub async fn tick_now(app: AppHandle, st: State<'_, Shared>) -> R<()> {
    let (_, eng) = st.engine().await?;
    let stats = eng.tick().await.map_err(s)?;
    let snapshot = {
        let mut g = st.inner.lock().await;
        g.status.last_tick = Some(ahora());
        g.status.stats = Some(stats);
        g.status.clone()
    };
    app.emit("engine://progress", snapshot).ok();
    Ok(())
}

#[tauri::command]
pub async fn config_get(st: State<'_, Shared>) -> R<Config> {
    Ok(st.inner.lock().await.cfg.clone())
}

/// Guarda config.toml, reconecta (y migra) al DSN nuevo sin reiniciar la app.
#[tauri::command]
pub async fn config_set(st: State<'_, Shared>, cfg: Config) -> R<()> {
    let pool = sat_core::db::cambiar_dsn(&cfg.mysql_dsn, 8).await.map_err(|e| format!("No se pudo conectar a MySQL: {e}"))?;
    cfg.save(&st.dirs.config_file()).map_err(s)?;
    let mut g = st.inner.lock().await;
    if let Some(tx) = g.stop.take() {
        tx.send(true).ok();
    }
    g.status.running = false;
    g.cfg = cfg;
    g.pool = Some(pool);
    g.engine = None; // se reconstruye con la config nueva en el siguiente uso
    drop(g);
    st.engine().await.map(|_| ())
}

#[tauri::command]
pub async fn db_probar(dsn: String) -> R<()> {
    sat_core::db::probar_dsn(&dsn).await.map_err(s)
}

/// Descarga y actualiza los listados del SAT. Devuelve una línea por lista.
#[tauri::command]
pub async fn listas_actualizar(st: State<'_, Shared>) -> R<Vec<String>> {
    use sat_core::listas::{descargar_y_actualizar, Lista};
    let (pool, _) = st.engine().await?;
    let mut out = vec![];
    for l in Lista::TODAS {
        out.push(match descargar_y_actualizar(&pool, l, None).await {
            Ok(r) => format!("{}: {} registros{}", r.lista, r.registros, if r.cambiado { "" } else { " (sin cambios)" }),
            Err(e) => format!("{}: error — {e}", l.codigo()),
        });
    }
    Ok(out)
}

#[tauri::command]
pub async fn listas_estado(st: State<'_, Shared>) -> R<Tabla> {
    let (pool, _) = st.engine().await?;
    sat_core::listas::estado(&pool).await.map_err(s)
}
