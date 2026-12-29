//! Descarga de metadatos del periodo completo por el portal: partición adaptativa + import a MySQL.
use super::client::{ConsultaXml, PortalClient, PortalError, ResultadoConsulta, TipoPortal};
use super::rango::{meses, partir, Rango};
use crate::db::{Db, IdInsertado};
use crate::en_db;
use crate::error::EngineError;
use crate::import::meta::importar_meta;
use chrono::NaiveDateTime;
use rand::RngCore;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Default)]
pub struct ResumenPortal {
    pub zips: Vec<(TipoPortal, String, PathBuf)>,
    pub consultas: u32,
    pub particiones: u32,
    pub vacias: u32,
    /// Rangos de 1 s con ≥500 CFDI: no se pueden partir más (no debería ocurrir).
    pub sin_resolver: Vec<Rango>,
    pub descargas_pendientes: Vec<String>,
}

pub struct Opciones {
    pub espera_recuperar: Duration,
    pub intentos_recuperar: u32,
    /// Pausa entre consultas para no saturar el portal.
    pub pausa: Duration,
    /// Pausa entre XML descargados uno a uno.
    pub pausa_xml: Duration,
    /// Descargas de comprobantes a la vez dentro de la misma sesión (como las pestañas de un navegador).
    pub paralelo: usize,
    /// Bajar también el PDF (representación impresa) de cada comprobante.
    pub con_pdf: bool,
    /// Si se activa, el trabajo termina limpiamente tras la consulta en curso.
    pub cancelar: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl Opciones {
    fn cancelado(&self) -> bool {
        self.cancelar
            .as_ref()
            .is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
    }
}

impl Default for Opciones {
    fn default() -> Self {
        Self {
            espera_recuperar: Duration::from_secs(10),
            intentos_recuperar: 30,
            pausa: Duration::from_millis(500),
            pausa_xml: Duration::from_millis(100),
            paralelo: 250,
            con_pdf: false,
            cancelar: None,
        }
    }
}

fn nombre(t: TipoPortal) -> &'static str {
    match t {
        TipoPortal::Emitidos => "Emitidos",
        TipoPortal::Recibidos => "Recibidos",
    }
}

/// Un mes calendario entero, de las 00:00:00 del día 1 a las 23:59:59 del último día.
fn es_mes_completo(r: Rango) -> bool {
    use chrono::{Datelike, Timelike};
    let (a, m) = if r.ini.month() == 12 {
        (r.ini.year() + 1, 1)
    } else {
        (r.ini.year(), r.ini.month() + 1)
    };
    let ult = chrono::NaiveDate::from_ymd_opt(a, m, 1).and_then(|d| d.pred_opt());
    r.ini.day() == 1
        && r.ini.time().num_seconds_from_midnight() == 0
        && Some(r.fin.date()) == ult
        && r.fin.time().num_seconds_from_midnight() == 86_399
}

/// Baja los metadatos de todo `[desde, hasta]` para los tipos pedidos y deja los zips en `out`.
pub async fn descargar_meta(
    c: &PortalClient,
    tipos: &[TipoPortal],
    desde: NaiveDateTime,
    hasta: NaiveDateTime,
    out: &Path,
    op: &Opciones,
    progreso: &(dyn Fn(String) + Send + Sync),
) -> Result<ResumenPortal, PortalError> {
    tokio::fs::create_dir_all(out).await?;
    let mut res = ResumenPortal::default();
    let mut guids: Vec<(TipoPortal, String)> = vec![];
    for &t in tipos {
        let mut pend: Vec<Rango> = meses(desde, hasta).into_iter().rev().collect();
        while let Some(r) = pend.pop() {
            if op.cancelado() {
                break;
            }
            // Recibidos consulta un día a la vez en el portal.
            if t == TipoPortal::Recibidos && r.ini.date() != r.fin.date() && !es_mes_completo(r) {
                if let Some(h) = partir(r) {
                    pend.extend(h.into_iter().rev());
                    continue;
                }
            }
            res.consultas += 1;
            let cm = c.consultar_meta(t, r).await?;
            tracing::info!(
                "portal: metadatos {} {} → {}: {}",
                nombre(t),
                r.ini,
                r.fin,
                match &cm {
                    ResultadoConsulta::Vacio => "sin datos",
                    ResultadoConsulta::Tope500 => "tope de 500, se parte",
                    ResultadoConsulta::Descarga(_) => "descarga lista",
                }
            );
            match cm {
                ResultadoConsulta::Vacio => res.vacias += 1,
                ResultadoConsulta::Descarga(g) => {
                    // Tramos de un día o más: solo fechas. Los más cortos (partidos por el tope de 500) llevan hora.
                    let (i, f) = if r.segundos() >= 86_400 {
                        (r.ini.format("%Y-%m-%d"), r.fin.format("%Y-%m-%d"))
                    } else {
                        (
                            r.ini.format("%Y-%m-%d %H:%M"),
                            r.fin.format("%Y-%m-%d %H:%M"),
                        )
                    };
                    progreso(format!("{} {} → {}: metadatos listos", nombre(t), i, f));
                    guids.push((t, g));
                }
                ResultadoConsulta::Tope500 => match partir(r) {
                    Some(h) => {
                        res.particiones += 1;
                        pend.extend(h.into_iter().rev());
                    }
                    None => res.sin_resolver.push(r),
                },
            }
            tokio::time::sleep(op.pausa).await;
        }
    }
    // Todas las descargas de metadatos se recuperan juntas: una lectura de la página por ronda, no una por descarga.
    if !guids.is_empty() {
        if op.cancelado() {
            res.descargas_pendientes
                .extend(guids.iter().map(|(_, g)| g.clone()));
            return Ok(res);
        }
        progreso(format!(
            "Recuperando {} descargas de metadatos del SAT…",
            guids.len()
        ));
        let ids: Vec<String> = guids.iter().map(|(_, g)| g.clone()).collect();
        let recuperadas = c
            .recuperar_todas(
                &ids,
                op.espera_recuperar,
                op.intentos_recuperar,
                &|n, total| {
                    if n % 10 == 0 || n == total {
                        progreso(format!(
                            "  {n} de {total} descargas de metadatos recuperadas"
                        ));
                    }
                },
            )
            .await?;
        for ((t, g), (_, b)) in guids.into_iter().zip(recuperadas) {
            match b {
                Some(b) => {
                    let p = out.join(format!("portal_{}_{g}.zip", nombre(t)));
                    tokio::fs::write(&p, b).await?;
                    res.zips.push((t, g, p));
                }
                None => res.descargas_pendientes.push(g),
            }
        }
    }
    Ok(res)
}

fn id_local() -> String {
    let mut b = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut b);
    hex::encode(b)
}

/// Registra la solicitud (canal portal) y los paquetes, e importa los zips a `cfdi`/`metadatos`.
/// Idempotente por UUID; la solicitud queda cerrada (estado 3, descarga 3).
pub async fn importar_resultado(
    db: &Db,
    contribuyente_id: i64,
    rfc: &str,
    desde: NaiveDateTime,
    hasta: NaiveDateTime,
    zips: &[(TipoPortal, String, PathBuf)],
) -> Result<usize, EngineError> {
    let mut total = 0;
    for (t, guid, ruta) in zips {
        // Idempotente: un GUID del portal ya registrado no se vuelve a importar.
        let existe: Option<i64> = en_db!(db, |p| {
            sqlx::query_scalar("SELECT id FROM solicitudes WHERE canal = 'portal' AND id_sat = ? AND contribuyente_id = ?")
            .bind(guid)
            .bind(contribuyente_id)
            .fetch_optional(p)
            .await?
        });
        if existe.is_some() {
            continue;
        }
        let sid = en_db!(db, |p| {
            sqlx::query(
                    "INSERT INTO solicitudes (contribuyente_id, id_local, id_sat, id_sat_case, i_tipo_tarea, s_tipo_tarea, familia, rfc_solicitante, \
                     fecha_ini, fecha_fin, i_estado_solicitud, s_estatus, i_estatus_descarga, s_descarga, canal) \
                     VALUES (?, ?, ?, ?, 4, 'Metadatos', 'META', ?, ?, ?, 3, ?, 3, 'Descargada', 'portal')",
                )
                .bind(contribuyente_id)
                .bind(id_local())
                .bind(guid)
                .bind(guid)
                .bind(rfc)
                .bind(desde)
                .bind(hasta)
                .bind(format!("Portal {}", nombre(*t)))
                .execute(p)
                .await?
        .id_insertado()
        });
        let rep = importar_meta(db, ruta, sid, Some(contribuyente_id)).await?;
        tracing::info!(
            "portal: metadatos {} importados ({} cancelados, {} con error)",
            rep.importados,
            rep.cancelados,
            rep.errores.len()
        );
        for (donde, m) in rep.errores.iter().take(50) {
            tracing::warn!("portal: metadatos {donde}: {m}");
        }
        en_db!(db, |p| {
            sqlx::query(
            "INSERT INTO paquetes (solicitud_id, s_paquete, i_estatus_descarga, i_num_registros, b_importado, s_ruta_descarga, b_descarga) \
             VALUES (?, ?, 3, ?, 1, ?, 1)",
        )
        .bind(sid)
        .bind(guid)
        .bind(rep.importados as i32)
        .bind(ruta.to_string_lossy().as_ref())
        .execute(p)
        .await?;
        });
        en_db!(db, |p| {
            sqlx::query("UPDATE solicitudes SET numero_cfdis = ? WHERE id = ?")
                .bind(rep.importados as i32)
                .bind(sid)
                .execute(p)
                .await?;
        });
        total += rep.importados;
    }
    Ok(total)
}

// ───────────────────────── XML (CFDI) por comprobante ─────────────────────────

#[derive(Default)]
pub struct ResumenXml {
    /// (tipo, uuid, ruta) de cada XML disponible en disco, nuevo o ya existente.
    pub xmls: Vec<(TipoPortal, String, PathBuf)>,
    pub consultas: u32,
    pub particiones: u32,
    pub vacias: u32,
    pub ya_existian: u32,
    /// PDF bajados / que fallaron (solo si se pidieron).
    /// PDF por bajar (`dir/<uuid>.pdf`): se bajan DESPUÉS de todos los XML con [`descargar_pdfs`].
    pub pendientes_pdf: Vec<(TipoPortal, super::html::FilaCfdi, PathBuf)>,
    pub sin_resolver: Vec<Rango>,
    pub fallidos: Vec<String>,
    /// El SAT dijo «Ya no puedes descargar más documentos»: se reanuda otro día (lo ya bajado no se repite).
    pub cuota_agotada: bool,
    /// Lo que dijo el SAT al negarse (el límite exacto).
    pub mensaje_cuota: Option<String>,
    /// El SAT dejó de entregar XML sin decir que es la cuota (sesión caída, bloqueo…): lo último que respondió.
    pub bloqueo: Option<String>,
}

/// Baja el XML de cada comprobante del periodo. Es reanudable: lo que ya está en `out/xml` se salta.
/// Los cancelados recibidos no traen botón de descarga y quedan solo en los metadatos.
pub async fn descargar_xml(
    c: &PortalClient,
    tipos: &[TipoPortal],
    desde: NaiveDateTime,
    hasta: NaiveDateTime,
    out: &Path,
    op: &Opciones,
    progreso: &(dyn Fn(String) + Send + Sync),
) -> Result<ResumenXml, PortalError> {
    let mut res = ResumenXml::default();
    for &t in tipos {
        let dir = out.join("xml").join(nombre(t));
        tokio::fs::create_dir_all(&dir).await?;
        let mut pend: Vec<Rango> = meses(desde, hasta).into_iter().rev().collect();
        while let Some(r) = pend.pop() {
            if op.cancelado() {
                return Ok(res);
            }
            if t == TipoPortal::Recibidos && r.ini.date() != r.fin.date() && !es_mes_completo(r) {
                if let Some(h) = partir(r) {
                    pend.extend(h.into_iter().rev());
                    continue;
                }
            }
            res.consultas += 1;
            let cx = c.consultar_xml(t, r).await?;
            tracing::info!(
                "portal: XML {} {} → {}: {}",
                nombre(t),
                r.ini,
                r.fin,
                match &cx {
                    ConsultaXml::Vacio => "sin datos".to_string(),
                    ConsultaXml::Tope500 => "tope de 500, se parte".to_string(),
                    ConsultaXml::Filas(f) => format!("{} comprobantes", f.len()),
                }
            );
            match cx {
                ConsultaXml::Vacio => res.vacias += 1,
                ConsultaXml::Tope500 => match partir(r) {
                    Some(h) => {
                        res.particiones += 1;
                        pend.extend(h.into_iter().rev());
                    }
                    None => res.sin_resolver.push(r),
                },
                ConsultaXml::Filas(filas) => {
                    // Tramos de un día o más: solo fechas. Los más cortos (partidos por el tope de 500) llevan hora.
                    let fmt = if r.segundos() >= 86_400 {
                        "%Y-%m-%d"
                    } else {
                        "%Y-%m-%d %H:%M"
                    };
                    progreso(format!(
                        "{} {} → {}: {} comprobantes con XML",
                        nombre(t),
                        r.ini.format(fmt),
                        r.fin.format(fmt),
                        filas.len()
                    ));
                    if op.con_pdf {
                        res.pendientes_pdf.extend(
                            filas
                                .iter()
                                .filter(|f| {
                                    f.pdf.is_some() && !dir.join(format!("{}.pdf", f.uuid)).exists()
                                })
                                .map(|f| (t, f.clone(), dir.clone())),
                        );
                    }
                    let total = filas.len();
                    let hechos = std::sync::atomic::AtomicUsize::new(0);
                    let parar = std::sync::atomic::AtomicBool::new(false);
                    let mut resultados: Vec<Bajada> = Vec::with_capacity(total);
                    let (mut seguidos, mut ultimo) = (0usize, String::new());
                    let mut bloqueo = None;
                    for grupo in filas.chunks(op.paralelo.max(1)) {
                        let futs: Vec<_> = grupo
                            .iter()
                            .map(|f| bajar_uno(c, f, &dir, op, &hechos, &parar, total, progreso))
                            .collect();
                        let rs = futures_util::future::join_all(futs).await;
                        // Varios fallos seguidos = el SAT ya no entrega XML (sesión caída, bloqueo…): no seguir insistiendo.
                        if rs.iter().all(|r| matches!(r, Bajada::Fallo(..))) {
                            seguidos += rs.len();
                            if let Some(Bajada::Fallo(_, m)) = rs.last() {
                                ultimo = m.clone();
                            }
                        } else {
                            seguidos = 0;
                        }
                        resultados.extend(rs);
                        if seguidos >= 8 {
                            bloqueo = Some(ultimo.clone());
                            break;
                        }
                        if parar.load(std::sync::atomic::Ordering::Relaxed) {
                            break;
                        }
                    }
                    if !parar.load(std::sync::atomic::Ordering::Relaxed) && !op.cancelado() {
                        progreso(format!("  {total} de {total} XML…"));
                    }
                    let mut grave = None;
                    for r in resultados {
                        match r {
                            Bajada::Existe(u, ruta) => {
                                res.ya_existian += 1;
                                res.xmls.push((t, u, ruta));
                            }
                            Bajada::Nueva(u, ruta) => {
                                res.xmls.push((t, u, ruta));
                            }
                            Bajada::Fallo(u, _) => {
                                res.fallidos.push(u);
                            }
                            Bajada::Cuota(m) => {
                                res.cuota_agotada = true;
                                res.mensaje_cuota = Some(m);
                            }
                            Bajada::Grave(e) => {
                                grave.get_or_insert(e);
                            }
                            Bajada::Omitida => {}
                        }
                    }
                    if let Some(e) = grave {
                        return Err(e);
                    }
                    if let Some(m) = bloqueo {
                        tracing::error!(
                            "portal: el SAT dejó de entregar XML tras fallos seguidos: {m}"
                        );
                        progreso(format!("El SAT dejó de entregar XML: {m}"));
                        res.bloqueo = Some(m);
                        return Ok(res);
                    }
                    tracing::info!(
                        "portal: tramo terminado: {} XML en disco, {} ya existían, {} fallidos",
                        res.xmls.len(),
                        res.ya_existian,
                        res.fallidos.len()
                    );
                    if res.cuota_agotada {
                        tracing::warn!("portal: el SAT agotó la cuota diaria de XML");
                        progreso(format!(
                            "El SAT indicó: {}",
                            res.mensaje_cuota.clone().unwrap_or_default()
                        ));
                        return Ok(res);
                    }
                    if op.cancelado() {
                        return Ok(res);
                    }
                }
            }
            tokio::time::sleep(op.pausa).await;
        }
    }
    Ok(res)
}

/// Escribe a `.part` y renombra: si la app se cierra a medias no queda un archivo truncado que parezca completo.
async fn escribir_atomico(ruta: &Path, datos: &[u8]) -> std::io::Result<()> {
    let tmp = ruta.with_extension("part");
    tokio::fs::write(&tmp, datos).await?;
    tokio::fs::rename(&tmp, ruta).await
}

/// Resultado de la pasada de PDF.
#[derive(Debug, Default)]
pub struct ResumenPdf {
    pub bajados: u32,
    pub fallidos: u32,
    /// Lo que dijo el SAT si negó más descargas (se detiene al primero).
    pub cuota: Option<String>,
}

/// Segunda pasada: baja los PDF pendientes (`<uuid>.pdf` junto al XML), en grupos de `op.paralelo`.
/// Va después de todos los XML para que la cuota del SAT se gaste primero en lo que importa. Un fallo no detiene el resto.
pub async fn descargar_pdfs(
    c: &PortalClient,
    pendientes: &[(TipoPortal, super::html::FilaCfdi, PathBuf)],
    op: &Opciones,
    progreso: &(dyn Fn(String) + Send + Sync),
) -> ResumenPdf {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
    let mut res = ResumenPdf::default();
    let total = pendientes.len();
    if total == 0 {
        return res;
    }
    progreso(format!("PDF: {total} por descargar"));
    let hechos = AtomicUsize::new(0);
    let parar = AtomicBool::new(false);
    for grupo in pendientes.chunks(op.paralelo.max(1)) {
        let futs = grupo.iter().map(|(t, f, dir)| {
            let (hechos, parar) = (&hechos, &parar);
            async move {
                if op.cancelado() || parar.load(Relaxed) {
                    return None;
                }
                let ruta = dir.join(format!("{}.pdf", f.uuid));
                let r = match (&f.pdf, ruta.exists()) {
                    (None, _) | (_, true) => None,
                    (Some(token), false) => match c.descargar_pdf(*t, token).await {
                        Ok(b) => Some(Ok(escribir_atomico(&ruta, &b).await.is_ok())),
                        Err(PortalError::CuotaAgotada(m)) => {
                            parar.store(true, Relaxed);
                            Some(Err(m))
                        }
                        Err(e) => {
                            tracing::warn!("portal: PDF {} falló: {e}", f.uuid);
                            Some(Ok(false))
                        }
                    },
                };
                let n = hechos.fetch_add(1, Relaxed) + 1;
                if n.is_multiple_of(100) {
                    progreso(format!("  {n} de {total} PDF…"));
                }
                tokio::time::sleep(op.pausa_xml).await;
                r
            }
        });
        for r in futures_util::future::join_all(futs).await {
            match r {
                Some(Ok(true)) => res.bajados += 1,
                Some(Ok(false)) => res.fallidos += 1,
                Some(Err(m)) => res.cuota = Some(m),
                None => {}
            }
        }
        if res.cuota.is_some() || op.cancelado() {
            break;
        }
    }
    tracing::info!(
        "portal: PDF: {} bajados, {} con error, cuota: {:?}",
        res.bajados,
        res.fallidos,
        res.cuota
    );
    res
}

#[allow(clippy::too_many_arguments)]
async fn bajar_uno<'a>(
    c: &'a PortalClient,
    f: &'a super::html::FilaCfdi,
    dir: &'a Path,
    op: &'a Opciones,
    hechos: &'a std::sync::atomic::AtomicUsize,
    parar: &'a std::sync::atomic::AtomicBool,
    total: usize,
    progreso: &'a (dyn Fn(String) + Send + Sync),
) -> Bajada {
    use std::sync::atomic::Ordering::Relaxed;
    if op.cancelado() || parar.load(Relaxed) {
        return Bajada::Omitida;
    }
    let ruta = dir.join(format!("{}.xml", f.uuid));
    let r = if ruta.exists() {
        Bajada::Existe(f.uuid.clone(), ruta)
    } else {
        // Como el original: hasta 3 intentos con espera creciente si la red falla (con muchas conexiones a la vez
        // algunas se caen); un fallo de red agotado cuenta como fallo de ese comprobante, no detiene la corrida.
        let mut intento = 0u64;
        loop {
            intento += 1;
            match c.descargar_cfdi(&f.url).await {
                Ok(b) => {
                    break match escribir_atomico(&ruta, &b).await {
                        Ok(()) => Bajada::Nueva(f.uuid.clone(), ruta),
                        Err(e) => {
                            // Un fallo al escribir no tira la corrida: ese comprobante queda como fallido y si se repite 8 veces seguidas se detiene.
                            tracing::warn!("portal: no se pudo guardar {}: {e}", f.uuid);
                            Bajada::Fallo(
                                f.uuid.clone(),
                                format!("no se pudo guardar el archivo: {e}"),
                            )
                        }
                    };
                }
                Err(PortalError::CuotaAgotada(m)) => {
                    parar.store(true, Relaxed);
                    break Bajada::Cuota(m);
                }
                Err(PortalError::Inesperada(m)) => {
                    tracing::warn!("portal: XML {} falló: {m}", f.uuid);
                    break Bajada::Fallo(f.uuid.clone(), m);
                }
                Err(PortalError::Http(e)) => {
                    let causa = super::client::causa_red(&e);
                    if intento >= 3 {
                        tracing::warn!(
                            "portal: XML {} sin respuesta tras {intento} intentos: {causa}",
                            f.uuid
                        );
                        break Bajada::Fallo(f.uuid.clone(), format!("error de red: {causa}"));
                    }
                    tracing::debug!("portal: XML {} reintento {intento}: {causa}", f.uuid);
                    tokio::time::sleep(Duration::from_millis(400 * intento)).await;
                }
                Err(e) => break Bajada::Grave(e),
            }
        }
    };
    let n = hechos.fetch_add(1, Relaxed) + 1;
    if n.is_multiple_of(25) {
        progreso(format!("  {n} de {total} XML…"));
    }
    tokio::time::sleep(op.pausa_xml).await;
    r
}

/// Resultado de bajar el XML de un comprobante.
enum Bajada {
    Existe(String, PathBuf),
    Nueva(String, PathBuf),
    Fallo(String, String),
    Cuota(String),
    Grave(PortalError),
    Omitida,
}

/// Empaqueta los XML de cada tipo en un zip, lo registra como solicitud de canal portal e importa.
pub async fn importar_xml(
    db: &Db,
    contribuyente_id: i64,
    rfc: &str,
    desde: NaiveDateTime,
    hasta: NaiveDateTime,
    out: &Path,
    xmls: &[(TipoPortal, String, PathBuf)],
) -> Result<usize, EngineError> {
    let mut total = 0;
    for t in [TipoPortal::Emitidos, TipoPortal::Recibidos] {
        let propios: Vec<&(TipoPortal, String, PathBuf)> =
            xmls.iter().filter(|x| x.0 == t).collect();
        if propios.is_empty() {
            continue;
        }
        let zip_path = out.join(format!("portal_xml_{}_{}.zip", nombre(t), id_local()));
        {
            let zp = zip_path.clone();
            let archivos: Vec<(String, PathBuf)> = propios
                .iter()
                .map(|x| (format!("{}.xml", x.1), x.2.clone()))
                .collect();
            tokio::task::spawn_blocking(move || -> Result<(), EngineError> {
                use std::io::Write;
                let mut w = zip::ZipWriter::new(std::fs::File::create(zp)?);
                let o = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated);
                for (nombre, ruta) in archivos {
                    w.start_file(nombre, o)
                        .map_err(|e| EngineError::Invalid(e.to_string()))?;
                    w.write_all(&std::fs::read(ruta)?)?;
                }
                w.finish()
                    .map_err(|e| EngineError::Invalid(e.to_string()))?;
                Ok(())
            })
            .await
            .map_err(|e| EngineError::Invalid(e.to_string()))??;
        }
        let id = id_local();
        let tarea = if t == TipoPortal::Emitidos { 1 } else { 2 };
        let sid = en_db!(db, |p| {
            sqlx::query(
                    "INSERT INTO solicitudes (contribuyente_id, id_local, id_sat, id_sat_case, i_tipo_tarea, s_tipo_tarea, familia, rfc_solicitante, \
                     fecha_ini, fecha_fin, i_estado_solicitud, s_estatus, i_estatus_descarga, s_descarga, canal) \
                     VALUES (?, ?, ?, ?, ?, 'CFDI', 'CFDI', ?, ?, ?, 3, ?, 3, 'Descargada', 'portal')",
                )
                .bind(contribuyente_id)
                .bind(&id)
                .bind(format!("PORTAL-XML-{id}"))
                .bind(format!("PORTAL-XML-{id}"))
                .bind(tarea)
                .bind(rfc)
                .bind(desde)
                .bind(hasta)
                .bind(format!("Portal {} XML", nombre(t)))
                .execute(p)
                .await?
        .id_insertado()
        });
        let rep = crate::import::importar_zip(db, &zip_path, Some(contribuyente_id), rfc).await?;
        tracing::info!(
            "portal: importados {} CFDI de {} XML ({})",
            rep.importados,
            rep.total,
            nombre(t)
        );
        for (archivo, m) in rep.errores.iter().take(50) {
            tracing::warn!("portal: no se pudo importar {archivo}: {m}");
        }
        en_db!(db, |p| {
            sqlx::query(
            "INSERT INTO paquetes (solicitud_id, s_paquete, i_estatus_descarga, i_num_registros, b_importado, s_ruta_descarga, b_descarga) \
             VALUES (?, ?, 3, ?, 1, ?, 1)",
        )
        .bind(sid)
        .bind(format!("PORTAL-XML-{id}"))
        .bind(rep.importados as i32)
        .bind(zip_path.to_string_lossy().as_ref())
        .execute(p)
        .await?;
        });
        en_db!(db, |p| {
            sqlx::query("UPDATE solicitudes SET numero_cfdis = ? WHERE id = ?")
                .bind(rep.importados as i32)
                .bind(sid)
                .execute(p)
                .await?;
        });
        total += rep.importados;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(a: &str, b: &str) -> Rango {
        Rango {
            ini: NaiveDateTime::parse_from_str(a, "%Y-%m-%dT%H:%M:%S").expect("ini"),
            fin: NaiveDateTime::parse_from_str(b, "%Y-%m-%dT%H:%M:%S").expect("fin"),
        }
    }

    #[test]
    fn mes_completo_solo_si_abarca_todo_el_mes() {
        assert!(es_mes_completo(r(
            "2026-02-01T00:00:00",
            "2026-02-28T23:59:59"
        )));
        assert!(es_mes_completo(r(
            "2026-12-01T00:00:00",
            "2026-12-31T23:59:59"
        )));
        assert!(
            !es_mes_completo(r("2026-12-01T00:00:00", "2026-12-18T23:59:59")),
            "mes parcial"
        );
        assert!(
            !es_mes_completo(r("2026-12-02T00:00:00", "2026-12-31T23:59:59")),
            "no empieza el día 1"
        );
    }
}
