//! Canal portal (RFC + CIEC) para la UI: el captcha viaja por eventos y la CIEC nunca se guarda.
use crate::state::Shared;
use async_trait::async_trait;
use base64::Engine;
use chrono::NaiveDateTime;
use sat_core::portal::sync::{
    descargar_meta, descargar_pdfs, descargar_xml, importar_resultado, importar_xml, Opciones,
};
use sat_core::portal::{CaptchaResolver, PortalClient, PortalUrls, TipoPortal};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::oneshot;
use tracing::Instrument;

type R<T> = Result<T, String>;

/// Estado del trabajo en curso (como mucho uno: el SAT limita las sesiones).
#[derive(Default)]
pub struct PortalJob {
    activo: AtomicBool,
    cancelar: Arc<AtomicBool>,
    captcha: Mutex<Option<oneshot::Sender<Option<String>>>>,
}

#[derive(Serialize, Clone)]
struct EvCaptcha {
    imagen: String,
    intento: u32,
}

#[derive(Serialize, Clone)]
struct EvProgreso {
    texto: String,
}

#[derive(Serialize, Clone)]
struct EvFin {
    ok: bool,
    mensaje: String,
}

struct CaptchaUi {
    app: AppHandle,
    job: Arc<PortalJob>,
}

#[async_trait]
impl CaptchaResolver for CaptchaUi {
    async fn resolver(&self, imagen: &[u8], intento: u32) -> Option<String> {
        let (tx, rx) = oneshot::channel();
        *self.job.captcha.lock().ok()? = Some(tx);
        let ev = EvCaptcha {
            imagen: format!(
                "data:image/jpeg;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(imagen)
            ),
            intento,
        };
        self.app.emit("portal://captcha", ev).ok()?;
        // Si el usuario no responde en 3 minutos se cancela (la sesión del SAT caduca).
        tokio::time::timeout(Duration::from_secs(180), rx)
            .await
            .ok()?
            .ok()?
    }
}

#[derive(Deserialize)]
pub struct PortalParams {
    pub contribuyente_id: i64,
    pub ciec: String,
    /// emitidos | recibidos | ambos
    pub tipo: String,
    pub desde: NaiveDateTime,
    pub hasta: NaiveDateTime,
}

/// Arranca la descarga en segundo plano; el avance llega por `portal://progreso|captcha|fin`.
#[tauri::command]
pub async fn portal_iniciar(
    app: AppHandle,
    st: State<'_, Shared>,
    job: State<'_, Arc<PortalJob>>,
    p: PortalParams,
) -> R<()> {
    if p.ciec.is_empty() {
        return Err("Falta la contraseña (CIEC).".into());
    }
    if p.desde > p.hasta {
        return Err("La fecha final es anterior a la inicial.".into());
    }
    let tipos = match p.tipo.as_str() {
        "emitidos" => vec![TipoPortal::Emitidos],
        "recibidos" => vec![TipoPortal::Recibidos],
        "ambos" => vec![TipoPortal::Emitidos, TipoPortal::Recibidos],
        o => return Err(format!("tipo desconocido: {o}")),
    };
    if job.activo.swap(true, Ordering::SeqCst) {
        return Err("Ya hay una descarga por portal en curso.".into());
    }
    job.cancelar.store(false, Ordering::SeqCst);
    let pool = match st.pool().await {
        Ok(x) => x,
        Err(e) => {
            job.activo.store(false, Ordering::SeqCst);
            return Err(e);
        }
    };
    let rfc = sat_core::repo::contribuyente_rfc(&pool, p.contribuyente_id)
        .await
        .map_err(|e| {
            job.activo.store(false, Ordering::SeqCst);
            e.to_string()
        })?;
    // Una carpeta por RFC: <descargas>/<RFC>/portal/xml/<Recibidos|Emitidos>/<UUID>.xml|pdf
    let (out, anterior) = {
        let g = st.inner.lock().await;
        let anterior = g
            .cfg
            .descargas_dir
            .clone()
            .unwrap_or_else(|| st.dirs.root.join("portal"));
        let base = g
            .cfg
            .descargas_dir
            .clone()
            .unwrap_or_else(|| st.dirs.root.join("descargas"));
        (base.join(&rfc).join("portal"), anterior)
    };
    // Las versiones anteriores guardaban todo junto: se mueve la carpeta xml/ para no volver a bajar (y gastar cuota).
    if !out.join("xml").exists()
        && anterior.join("xml").is_dir()
        && tokio::fs::create_dir_all(&out).await.is_ok()
    {
        tokio::fs::rename(anterior.join("xml"), out.join("xml"))
            .await
            .ok();
    }
    let job: Arc<PortalJob> = job.inner().clone();
    let diag = st.dirs.logs().join("diagnostico");
    let id = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let span = tracing::info_span!("corrida", id = %id);
    // Nunca se registra la contraseña (CIEC); solo con qué parámetros corrió.
    tracing::info!(parent: &span, "corrida iniciada: rfc={rfc} tipo={} desde={} hasta={} carpeta={}", p.tipo, p.desde, p.hasta, out.display());
    tauri::async_runtime::spawn(
        async move {
            let t0 = std::time::Instant::now();
            let fin = ejecutar(&app, &job, &pool, &out, &diag, p, tipos).await;
            job.activo.store(false, Ordering::SeqCst);
            let ev = match fin {
                Ok(m) => {
                    tracing::info!("corrida terminada en {} s: {m}", t0.elapsed().as_secs());
                    EvFin {
                        ok: true,
                        mensaje: m,
                    }
                }
                Err(m) => {
                    tracing::error!("corrida fallida tras {} s: {m}", t0.elapsed().as_secs());
                    EvFin {
                        ok: false,
                        mensaje: m,
                    }
                }
            };
            app.emit("portal://fin", ev).ok();
        }
        .instrument(span),
    );
    Ok(())
}

async fn ejecutar(
    app: &AppHandle,
    job: &Arc<PortalJob>,
    pool: &sqlx::MySqlPool,
    out: &std::path::Path,
    diag: &std::path::Path,
    p: PortalParams,
    tipos: Vec<TipoPortal>,
) -> Result<String, String> {
    let rfc = sat_core::repo::contribuyente_rfc(pool, p.contribuyente_id)
        .await
        .map_err(|e| e.to_string())?;
    let say = |t: String| {
        tracing::info!("{t}");
        app.emit("portal://progreso", EvProgreso { texto: t }).ok();
    };
    let mut c = PortalClient::new(PortalUrls::sat())
        .map_err(|e| e.to_string())?
        .con_diagnostico(diag.to_path_buf());
    say("Iniciando sesión en el portal del SAT…".into());
    let cap = CaptchaUi {
        app: app.clone(),
        job: job.clone(),
    };
    c.login(&rfc, &p.ciec, &cap).await.map_err(|e| {
        tracing::error!("login fallido: {e}");
        e.to_string()
    })?;
    say("Sesión iniciada. Consultando…".into());
    let op = Opciones {
        cancelar: Some(job.cancelar.clone()),
        con_pdf: true,
        ..Opciones::default()
    };
    let progreso = |t: String| {
        tracing::info!("{t}");
        app.emit("portal://progreso", EvProgreso { texto: t }).ok();
    };
    let cancelado = || job.cancelar.load(Ordering::SeqCst);
    let mut partes: Vec<String> = vec![];
    let r = ejecutar_pasos(
        &c,
        &p,
        &tipos,
        out,
        &op,
        &progreso,
        pool,
        &rfc,
        &cancelado,
        &mut partes,
        &say,
    )
    .await;
    c.logout().await;
    if let Err(e) = &r {
        tracing::error!("corrida interrumpida por un error: {e}");
    }
    r?;
    Ok(format!(
        "{}{}",
        if cancelado() { "Cancelado. " } else { "" },
        partes.join(" · ")
    ))
}

#[allow(clippy::too_many_arguments)]
async fn ejecutar_pasos(
    c: &PortalClient,
    p: &PortalParams,
    tipos: &[TipoPortal],
    out: &std::path::Path,
    op: &Opciones,
    progreso: &(dyn Fn(String) + Send + Sync),
    pool: &sqlx::MySqlPool,
    rfc: &str,
    cancelado: &(dyn Fn() -> bool + Send + Sync),
    partes: &mut Vec<String>,
    say: &(dyn Fn(String) + Send + Sync),
) -> Result<(), String> {
    // 1) XML y PDF de cada comprobante: lo que se usa en contabilidad.
    say("Descargando XML y PDF de cada comprobante…".into());
    // Los zips intermedios van a una carpeta temporal que se borra al terminar: en disco solo quedan XML y PDF.
    let tmp = std::env::temp_dir().join(format!("descarga-sat-{}", std::process::id()));
    tokio::fs::create_dir_all(&tmp)
        .await
        .map_err(|e| e.to_string())?;
    let r = pasos_con_tmp(
        c, p, tipos, out, &tmp, op, progreso, pool, rfc, cancelado, partes, say,
    )
    .await;
    tokio::fs::remove_dir_all(&tmp).await.ok();
    r
}

#[allow(clippy::too_many_arguments)]
async fn pasos_con_tmp(
    c: &PortalClient,
    p: &PortalParams,
    tipos: &[TipoPortal],
    out: &std::path::Path,
    tmp: &std::path::Path,
    op: &Opciones,
    progreso: &(dyn Fn(String) + Send + Sync),
    pool: &sqlx::MySqlPool,
    rfc: &str,
    cancelado: &(dyn Fn() -> bool + Send + Sync),
    partes: &mut Vec<String>,
    say: &(dyn Fn(String) + Send + Sync),
) -> Result<(), String> {
    // Mes por mes: cada mes se importa a la base en cuanto termina, así un cierre inesperado no deja nada sin registrar.
    let (mut nuevos, mut existian, mut importados) = (0u32, 0u32, 0usize);
    let mut pendientes_pdf = vec![];
    let (mut consultas, mut particiones, mut vacias, mut con_error, mut sin_resolver, mut cuota) =
        (0u32, 0u32, 0u32, 0usize, 0usize, false);
    let mut dijo_sat = String::new();
    let mut bloqueo: Option<String> = None;
    for mes in sat_core::portal::rango::meses(p.desde, p.hasta) {
        if cancelado() || cuota {
            break;
        }
        let x = descargar_xml(c, tipos, mes.ini, mes.fin, out, op, progreso)
            .await
            .map_err(|e| e.to_string())?;
        importados += importar_xml(
            pool,
            p.contribuyente_id,
            rfc,
            mes.ini,
            mes.fin,
            tmp,
            &x.xmls,
        )
        .await
        .map_err(|e| e.to_string())?;
        nuevos += x.xmls.len() as u32 - x.ya_existian;
        existian += x.ya_existian;
        pendientes_pdf.extend(x.pendientes_pdf);
        (consultas, particiones, vacias) = (
            consultas + x.consultas,
            particiones + x.particiones,
            vacias + x.vacias,
        );
        con_error += x.fallidos.len();
        sin_resolver += x.sin_resolver.len();
        cuota = x.cuota_agotada;
        if let Some(m) = x.mensaje_cuota {
            dijo_sat = m;
        }
        if x.bloqueo.is_some() {
            bloqueo = x.bloqueo;
            break;
        }
    }
    partes.push(format!(
        "{nuevos} XML nuevos ({existian} ya estaban), {importados} CFDI importados"
    ));
    if cuota {
        partes.push(format!("el SAT negó más descargas: «{dijo_sat}». Vuelve a correrlo después y continúa donde se quedó"));
    }
    let bloqueo_xml = bloqueo.clone();
    if let Some(m) = bloqueo {
        partes.push(format!(
            "el SAT dejó de entregar XML y se detuvo (no dijo que fuera la cuota). Respuesta: {m}"
        ));
    }
    if con_error > 0 {
        partes.push(format!("{con_error} XML con error"));
    }
    if sin_resolver > 0 {
        partes.push(format!("{sin_resolver} rangos sin resolver"));
    }
    partes.push(format!(
        "{consultas} consultas, {particiones} particiones, {vacias} sin datos"
    ));
    // 2) Metadatos: solo a la base de datos (estado vigente/cancelado, incluso de los que no traen XML).
    if !cancelado() {
        say("Descargando metadatos (estado de cada comprobante)…".into());
        let r = descargar_meta(c, tipos, p.desde, p.hasta, tmp, op, progreso)
            .await
            .map_err(|e| e.to_string())?;
        let n = importar_resultado(pool, p.contribuyente_id, rfc, p.desde, p.hasta, &r.zips)
            .await
            .map_err(|e| e.to_string())?;
        partes.push(format!("{n} metadatos importados"));
        if !r.descargas_pendientes.is_empty() {
            partes.push(format!(
                "{} descargas de metadatos pendientes",
                r.descargas_pendientes.len()
            ));
        }
    }
    // 3) PDF al final: primero lo fiscal (XML) y los metadatos; si el SAT corta, los PDF esperan al siguiente día.
    if op.con_pdf && bloqueo_xml.is_none() && !cancelado() {
        say("Descargando PDF…".into());
        let r = descargar_pdfs(c, &pendientes_pdf, op, progreso).await;
        partes.push(format!(
            "{} PDF{}",
            r.bajados,
            if r.fallidos > 0 {
                format!(" ({} con error)", r.fallidos)
            } else {
                String::new()
            }
        ));
        if let Some(m) = r.cuota {
            partes.push(format!(
                "el SAT negó más PDF: «{m}». Quedan {} por bajar; vuelve a correrlo después",
                pendientes_pdf.len() as u32 - r.bajados - r.fallidos
            ));
        }
    }
    Ok(())
}

/// Respuesta del usuario al captcha (`None` = cancelar).
#[tauri::command]
pub fn portal_captcha(job: State<'_, Arc<PortalJob>>, texto: Option<String>) -> R<()> {
    let tx = job.captcha.lock().map_err(|e| e.to_string())?.take();
    if let Some(tx) = tx {
        tx.send(
            texto
                .filter(|t| !t.trim().is_empty())
                .map(|t| t.trim().to_string()),
        )
        .ok();
    }
    Ok(())
}

#[tauri::command]
pub fn portal_cancelar(job: State<'_, Arc<PortalJob>>) -> R<()> {
    job.cancelar.store(true, Ordering::SeqCst);
    // Si está esperando captcha, se cancela también.
    if let Some(tx) = job.captcha.lock().map_err(|e| e.to_string())?.take() {
        tx.send(None).ok();
    }
    Ok(())
}

#[tauri::command]
pub fn portal_activo(job: State<'_, Arc<PortalJob>>) -> bool {
    job.activo.load(Ordering::SeqCst)
}
