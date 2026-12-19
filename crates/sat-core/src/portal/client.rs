//! Cliente del portal CFDI del SAT con sesión RFC + CIEC (+ captcha resuelto por el usuario).
//! Ver docs/04-canal-ciec.md. Todo lo marcado «?» allí se ajusta con la traza (`PORTAL_TRACE_DIR`).
use super::html::{self, Recuperacion};
use super::rango::Rango;
use async_trait::async_trait;
use base64::Engine;
use chrono::{Datelike, Timelike};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum PortalError {
    #[error("http: {0}")]
    Http(#[from] reqwest::Error),
    #[error("RFC o contraseña incorrectos")]
    Credenciales,
    #[error("captcha incorrecto")]
    Captcha,
    #[error("el usuario canceló el captcha")]
    Cancelado,
    #[error("el SAT limitó los inicios de sesión; espere 5 minutos")]
    LimiteSesiones,
    #[error("sesión no iniciada en el portal: {0}")]
    Sesion(String),
    #[error("respuesta inesperada del portal: {0}")]
    Inesperada(String),
    #[error("cuota diaria de descargas del SAT agotada: {0}")]
    CuotaAgotada(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// Quien muestra la imagen al usuario y devuelve el texto (UI Tauri, CLI…). `None` = cancelar.
#[async_trait]
pub trait CaptchaResolver: Send + Sync {
    async fn resolver(&self, imagen: &[u8], intento: u32) -> Option<String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoPortal {
    Emitidos,
    Recibidos,
}

impl TipoPortal {
    fn pagina(self) -> &'static str {
        match self {
            TipoPortal::Emitidos => "ConsultaEmisor.aspx",
            TipoPortal::Recibidos => "ConsultaReceptor.aspx",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PortalUrls {
    pub auth: String,
    pub portal: String,
}

impl PortalUrls {
    pub fn sat() -> Self {
        Self {
            auth: "https://cfdiau.sat.gob.mx".into(),
            portal: "https://portalcfdi.facturaelectronica.sat.gob.mx".into(),
        }
    }
    /// Un solo host (mock de pruebas).
    pub fn unico(base: &str) -> Self {
        let b = base.trim_end_matches('/').to_string();
        Self {
            auth: b.clone(),
            portal: b,
        }
    }
}

pub struct PortalClient {
    http: reqwest::Client,
    urls: PortalUrls,
    trace: Option<PathBuf>,
    n: std::sync::atomic::AtomicU32,
    /// Carpeta donde se vuelcan los diagnósticos automáticos (respuesta que falló + últimas peticiones).
    diag: Option<PathBuf>,
    /// Últimas peticiones (método, URL, estado, tamaño, ms), sin cuerpos ni contraseñas.
    hist: std::sync::Mutex<std::collections::VecDeque<String>>,
    volcados: std::sync::atomic::AtomicU32,
    por_motivo: std::sync::Mutex<std::collections::HashMap<String, u32>>,
    pub sesion_abierta: bool,
}

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";
const MAX_REINTENTOS_PAGINA: u32 = 3;

impl PortalClient {
    pub fn new(urls: PortalUrls) -> Result<Self, PortalError> {
        let http = reqwest::Client::builder()
            .cookie_store(true)
            .user_agent(UA)
            .timeout(Duration::from_secs(120))
            .min_tls_version(reqwest::tls::Version::TLS_1_2)
            .build()?;
        let trace = std::env::var_os("PORTAL_TRACE_DIR").map(PathBuf::from);
        if let Some(t) = &trace {
            let _ = std::fs::create_dir_all(t);
        }
        Ok(Self {
            http,
            urls,
            trace,
            n: 0.into(),
            diag: None,
            hist: Default::default(),
            volcados: 0.into(),
            por_motivo: Default::default(),
            sesion_abierta: false,
        })
    }

    /// Activa los diagnósticos automáticos en `dir` (p. ej. `<logs>/diagnostico`).
    pub fn con_diagnostico(mut self, dir: PathBuf) -> Self {
        self.diag = Some(dir);
        self
    }

    fn anotar(&self, metodo: &str, url: &str, cuerpo: &str, estado: u16, bytes: usize, ms: u128) {
        // Solo los NOMBRES de los campos enviados, nunca sus valores (ahí va la contraseña).
        let campos: Vec<&str> = if metodo == "POST" {
            cuerpo
                .split('&')
                .filter_map(|p| p.split('=').next())
                .filter(|k| !k.starts_with("__"))
                .take(12)
                .collect()
        } else {
            vec![]
        };
        let l = format!(
            "{} {metodo} {url} → {estado} {bytes}B {ms}ms{}",
            chrono::Local::now().format("%H:%M:%S%.3f"),
            if campos.is_empty() {
                String::new()
            } else {
                format!(" [{}]", campos.join(","))
            }
        );
        tracing::debug!("portal: {l}");
        if estado >= 400 {
            tracing::warn!("portal: respuesta HTTP {estado} en {metodo} {url}");
        }
        if let Ok(mut h) = self.hist.lock() {
            if h.len() >= 60 {
                h.pop_front();
            }
            h.push_back(l);
        }
    }

    /// Guarda en disco la respuesta que falló y las últimas peticiones, para poder arreglar el fallo después.
    fn volcar(&self, motivo: &str, cuerpo: &[u8]) {
        let Some(dir) = &self.diag else { return };
        // Con varias descargas en paralelo el mismo fallo llega varias veces: máximo 2 volcados por motivo.
        if let Ok(mut m) = self.por_motivo.lock() {
            let n = m.entry(motivo.to_string()).or_insert(0);
            *n += 1;
            if *n > 2 {
                return;
            }
        }
        if self
            .volcados
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            >= 30
        {
            return; // tope por sesión
        }
        let nombre = format!(
            "{}_{}",
            chrono::Local::now().format("%Y%m%d-%H%M%S%.3f"),
            motivo.replace([' ', '/', ':'], "_")
        );
        let d = dir.join(&nombre);
        if std::fs::create_dir_all(&d).is_err() {
            return;
        }
        let hist = self
            .hist
            .lock()
            .map(|h| h.iter().cloned().collect::<Vec<_>>().join("\n"))
            .unwrap_or_default();
        let _ = std::fs::write(
            d.join("historial.txt"),
            format!("motivo: {motivo}\n\n{hist}\n"),
        );
        let _ = std::fs::write(
            d.join("respuesta.bin"),
            &cuerpo[..cuerpo.len().min(2_000_000)],
        );
        tracing::warn!("portal: diagnóstico guardado en {} ({motivo})", d.display());
        // Se conservan solo los 60 más recientes.
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut v: Vec<_> = rd.flatten().map(|e| e.path()).collect();
            v.sort();
            let sobran = v.len().saturating_sub(60);
            for p in v.into_iter().take(sobran) {
                let _ = std::fs::remove_dir_all(p);
            }
        }
    }

    /// Registra, vuelca y devuelve el error: un solo punto para todos los fallos del portal.
    fn fallo<T>(&self, motivo: &str, cuerpo: &[u8], e: PortalError) -> Result<T, PortalError> {
        tracing::warn!("portal: {motivo}: {e}");
        self.volcar(motivo, cuerpo);
        Err(e)
    }

    /// Guarda cada intercambio (sin contraseña) para depurar contra el portal real.
    fn traza(&self, metodo: &str, url: &str, cuerpo: &str, estado: u16, resp: &[u8]) {
        let Some(dir) = &self.trace else { return };
        let n = self.n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let cuerpo = redactar(cuerpo);
        let cab = format!("{metodo} {url}\n\n{cuerpo}\n\n-> {estado}\n");
        let _ = std::fs::write(dir.join(format!("{n:03}_req.txt")), cab);
        let _ = std::fs::write(dir.join(format!("{n:03}_resp.html")), resp);
    }

    async fn enviar(
        &self,
        req: reqwest::RequestBuilder,
        metodo: &str,
        cuerpo: &str,
    ) -> Result<(u16, Vec<u8>), PortalError> {
        let r = req.build()?;
        let url = r.url().to_string();
        let t0 = std::time::Instant::now();
        let resp = match self.http.execute(r).await {
            Ok(x) => x,
            Err(e) => {
                tracing::warn!(
                    "portal: fallo de red en {metodo} {}: {}",
                    url.split('?').next().unwrap_or(&url),
                    causa_red(&e)
                );
                return Err(e.into());
            }
        };
        let st = resp.status().as_u16();
        let b = resp.bytes().await?.to_vec();
        self.anotar(metodo, &url, cuerpo, st, b.len(), t0.elapsed().as_millis());
        self.traza(metodo, &url, cuerpo, st, &b);
        Ok((st, b))
    }

    async fn get(&self, url: &str) -> Result<String, PortalError> {
        let (_, b) = self.enviar(self.http.get(url), "GET", "").await?;
        Ok(String::from_utf8_lossy(&b).into_owned())
    }

    /// GET que devuelve también la URL final tras las redirecciones HTTP.
    async fn get_con_url(&self, url: &str) -> Result<(String, String), PortalError> {
        let r = self.http.get(url).build()?;
        let t0 = std::time::Instant::now();
        let resp = self.http.execute(r).await?;
        let st = resp.status().as_u16();
        let final_url = resp.url().to_string();
        let b = resp.bytes().await?.to_vec();
        self.anotar("GET", &final_url, "", st, b.len(), t0.elapsed().as_millis());
        self.traza("GET", &final_url, "", st, &b);
        Ok((final_url, String::from_utf8_lossy(&b).into_owned()))
    }

    async fn get_bytes(&self, url: &str) -> Result<(u16, Vec<u8>), PortalError> {
        self.enviar(self.http.get(url), "GET", "").await
    }

    async fn post_form(
        &self,
        url: &str,
        campos: &[(String, String)],
        ajax: bool,
    ) -> Result<String, PortalError> {
        let cuerpo = campos
            .iter()
            .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        let mut rb = self
            .http
            .post(url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(cuerpo.clone());
        if ajax {
            rb = rb
                .header("X-MicrosoftAjax", "Delta=true")
                .header("X-Requested-With", "XMLHttpRequest");
        }
        let (_, b) = self.enviar(rb, "POST", &cuerpo).await?;
        Ok(String::from_utf8_lossy(&b).into_owned())
    }

    // ───────────────────────── login ─────────────────────────

    /// Inicia sesión; pide el captcha hasta 3 veces si el SAT lo rechaza.
    pub async fn login(
        &mut self,
        rfc: &str,
        ciec: &str,
        captcha: &dyn CaptchaResolver,
    ) -> Result<(), PortalError> {
        let a = self.urls.auth.clone();
        for intento in 1..=3u32 {
            // El flujo WS-Federation lo inicia el portal: al pedir su raíz el SAT redirige al login
            // con el contexto de la petición. Publicar el formulario en esa misma URL.
            let login_base =
                format!("{a}/nidp/app/login?id=SATUPCFDiCon&sid=0&option=credential&sid=0");
            let (mut url_login, mut pagina) =
                self.get_con_url(&format!("{}/", self.urls.portal)).await?;
            if !pagina.contains("Ecom_User_ID") {
                url_login = login_base.clone();
                pagina = self.get(&login_base).await?;
            }
            let imagen = match html::captcha_embebido(&pagina) {
                Some(i) => Some(i),
                None => match self.get_bytes(&format!("{a}/nidp/jcaptcha.jpg")).await {
                    Ok((200, b)) if b.starts_with(&[0xFF, 0xD8]) || b.starts_with(b"\x89PNG") => {
                        Some(b)
                    }
                    _ => None,
                },
            };
            let texto = match imagen {
                Some(img) => Some(
                    captcha
                        .resolver(&img, intento)
                        .await
                        .ok_or(PortalError::Cancelado)?,
                ),
                None => None,
            };
            let mut campos = vec![
                ("option".to_string(), "credential".to_string()),
                ("Ecom_User_ID".into(), rfc.replace('&', "%26")),
                ("Ecom_Password".into(), ciec.to_string()),
            ];
            if let Some(t) = texto {
                campos.push(("userCaptcha".into(), t));
            }
            campos.push(("submit".into(), "Enviar".into()));
            // El formulario real no trae `action`: el navegador publica en la misma URL del login.
            let r = self.post_form(&url_login, &campos, false).await?;
            if r.contains("Captcha no v") || r.contains("captcha") && r.contains("var error") {
                tracing::warn!("portal: captcha rechazado (intento {intento} de 3)");
                if intento == 3 {
                    return Err(PortalError::Captcha);
                }
                continue;
            }
            if let Some(m) = html::mensaje_error(&r) {
                return self.fallo(
                    "login_rechazado",
                    r.as_bytes(),
                    PortalError::Sesion(format!("el SAT rechazó el acceso: {m}")),
                );
            }
            if r.contains("Credenciales invalidas") {
                tracing::warn!("portal: el SAT rechazó RFC o contraseña");
                return Err(PortalError::Credenciales);
            }
            // El SAT responde con una redirección JS (p. ej. a /nidp/app?sid=0); hay que seguirla.
            let mut actual = r;
            for _ in 0..5 {
                let Some(dest) = html::redireccion_js(&actual) else {
                    break;
                };
                // Una dirección absoluta del servidor de acceso se reescribe sobre `urls.auth`: con el SAT real es la
                // misma, y en las pruebas (mock) evita salir a internet.
                let dest = match reqwest::Url::parse(&dest) {
                    Ok(u) if u.host_str() == Some("cfdiau.sat.gob.mx") => {
                        let q = u.query().map(|q| format!("?{q}")).unwrap_or_default();
                        format!("{a}{}{q}", u.path())
                    }
                    Ok(_) => dest,
                    Err(_) => format!("{a}{dest}"),
                };
                actual = self.get(&dest).await?;
                if html::form_wsfed(&actual).is_some() {
                    break;
                }
            }
            return self.completar_wsfed_con(actual).await;
        }
        Err(PortalError::Captcha)
    }

    async fn completar_wsfed_con(&mut self, inicial: String) -> Result<(), PortalError> {
        let a = self.urls.auth.clone();
        let p = self.urls.portal.clone();
        let mut pag = inicial;
        if html::form_wsfed(&pag).is_none() {
            pag = self.get(&format!("{a}/nidp/wsfed/ep?sid=0")).await?;
        }
        if html::form_wsfed(&pag).is_none() {
            pag = self.get(&format!("{a}/nidp/wsfed/ep?sid=0")).await?;
        }
        let Some((action, campos)) = html::form_wsfed(&pag) else {
            return self.fallo(
                "login_sin_wsfed",
                pag.as_bytes(),
                PortalError::Sesion("sin formulario WS-Federation".into()),
            );
        };
        let campos: Vec<(String, String)> = ["wa", "wresult", "wctx"]
            .iter()
            .map(|k| {
                (
                    (*k).to_string(),
                    campos.get(*k).cloned().unwrap_or_default(),
                )
            })
            .collect();
        let destino = if action.starts_with("http") {
            action
        } else {
            format!("{p}{action}")
        };
        let r = self.post_form(&destino, &campos, false).await?;
        if r.contains("cantidad máxima de inicio de sesi") {
            return self.fallo("limite_sesiones", r.as_bytes(), PortalError::LimiteSesiones);
        }
        let mut ultima = String::new();
        for _ in 0..3 {
            ultima = self.get(&format!("{p}/")).await?;
            if html::sesion_portal_activa(&ultima) {
                self.sesion_abierta = true;
                tracing::info!("portal: sesión iniciada");
                return Ok(());
            }
        }
        self.fallo(
            "sin_menu_tras_login",
            ultima.as_bytes(),
            PortalError::Sesion("el portal no mostró el menú tras autenticar".into()),
        )
    }

    /// Cierra sesión (siempre llamar, también tras un error).
    pub async fn logout(&mut self) {
        let (a, p) = (self.urls.auth.clone(), self.urls.portal.clone());
        for u in [
            format!("{p}/logout.aspx?salir=y"),
            format!("{a}/nidp/wsfed/loreply"),
            format!(
                "{p}/logout.aspx?wa=wsignoutcleanup1.0&wreply={}",
                urlencoding::encode(&format!("{a}/nidp/wsfed/loreply"))
            ),
            format!("{a}/nidp/wsfed/loreply"),
        ] {
            let _ = self.get(&u).await;
        }
        self.sesion_abierta = false;
    }

    // ───────────────────── consulta de metadatos ─────────────────────

    /// Resultado de consultar un rango.
    pub async fn consultar_meta(
        &self,
        tipo: TipoPortal,
        r: Rango,
    ) -> Result<ResultadoConsulta, PortalError> {
        let url = format!("{}/{}", self.urls.portal, tipo.pagina());
        let mut intento = 0;
        loop {
            intento += 1;
            match self.consultar_una_vez(&url, tipo, r).await {
                Err(PortalError::Inesperada(m)) if intento < MAX_REINTENTOS_PAGINA => {
                    tracing::warn!("portal: reintentando consulta ({m})");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                o => return o,
            }
        }
    }

    async fn buscar(&self, url: &str, tipo: TipoPortal, r: Rango) -> Result<Busqueda, PortalError> {
        let pagina = self.get(url).await?;
        if html::pagina_error(&pagina) {
            return self.fallo(
                "pagina_error_consulta",
                pagina.as_bytes(),
                PortalError::Inesperada("página de error al abrir la consulta".into()),
            );
        }
        let mut ocultos = html::campos_ocultos(&pagina);

        // 1) Postback del UpdatePanel para cambiar a búsqueda por fechas.
        let mut c1: Vec<(String, String)> = vec![
            (
                "ctl00$ScriptManager1".into(),
                "ctl00$MainContent$UpnlBusqueda|ctl00$MainContent$RdoFechas".into(),
            ),
            ("__EVENTTARGET".into(), "ctl00$MainContent$RdoFechas".into()),
            ("__EVENTARGUMENT".into(), String::new()),
            ("ctl00$MainContent$FiltroCentral".into(), "RdoFechas".into()),
        ];
        c1.extend(
            ocultos
                .iter()
                .filter(|(k, _)| !k.starts_with("__EVENT"))
                .map(|(k, v)| (k.clone(), v.clone())),
        );
        let d1 = self.post_form(url, &c1, true).await?;
        let (nuevos, _) = html::delta_ajax(&d1);
        ocultos.extend(nuevos);

        // 2) Búsqueda.
        let mut c2: Vec<(String, String)> = ocultos
            .iter()
            .filter(|(k, _)| !k.starts_with("__EVENT"))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        c2.push((
            "ctl00$ScriptManager1".into(),
            "ctl00$MainContent$UpnlBusqueda|ctl00$MainContent$BtnBusqueda".into(),
        ));
        c2.push(("ctl00$MainContent$FiltroCentral".into(), "RdoFechas".into()));
        c2.extend(campos_fecha(tipo, r));
        c2.push(("ctl00$MainContent$DdlEstadoComprobante".into(), "-1".into()));
        c2.push(("ctl00$MainContent$ddlComplementos".into(), "-1".into()));
        c2.push(("ctl00$MainContent$BtnBusqueda".into(), "Buscar CFDI".into()));
        let d2 = self.post_form(url, &c2, true).await?;
        if html::pagina_error(&d2) {
            return self.fallo(
                "pagina_error_busqueda",
                d2.as_bytes(),
                PortalError::Inesperada("página de error en la búsqueda".into()),
            );
        }
        let (_, paneles) = html::delta_ajax(&d2);
        let texto = if paneles.is_empty() {
            d2.clone()
        } else {
            format!("{d2}{paneles}")
        };
        if html::tope_500(&texto) {
            return Ok(Busqueda::Tope500);
        }
        if !html::hay_resultados(&texto) {
            return Ok(Busqueda::Vacio);
        }
        Ok(Busqueda::Resultados(texto))
    }

    async fn consultar_una_vez(
        &self,
        url: &str,
        tipo: TipoPortal,
        r: Rango,
    ) -> Result<ResultadoConsulta, PortalError> {
        let texto = match self.buscar(url, tipo, r).await? {
            Busqueda::Tope500 => return Ok(ResultadoConsulta::Tope500),
            Busqueda::Vacio => return Ok(ResultadoConsulta::Vacio),
            Busqueda::Resultados(texto) => texto,
        };
        let Some(params) = html::parametros_metadata(&texto) else {
            return self.fallo(
                "sin_parametros_metadata",
                texto.as_bytes(),
                PortalError::Inesperada("sin hfParametrosMetadata".into()),
            );
        };

        // 3) Solicitud de metadatos (JSON).
        let cuerpo = format!(
            "{{\"Parametros\":\"{}\"}}",
            base64::engine::general_purpose::STANDARD.encode(params)
        );
        let rb = self
            .http
            .post(format!("{url}/DescargaMetadatos"))
            .header("Content-Type", "application/json; charset=utf-8")
            .header("X-Requested-With", "XMLHttpRequest")
            .body(cuerpo.clone());
        let (_, b) = self.enviar(rb, "POST", &cuerpo).await?;
        let txt = String::from_utf8_lossy(&b).into_owned();
        if txt.contains("{\"Message\":") || txt.contains("{\"d\":\"Error:") {
            return self.fallo(
                "descarga_metadatos",
                &b,
                PortalError::Inesperada(format!(
                    "DescargaMetadatos: {}",
                    txt.chars().take(200).collect::<String>()
                )),
            );
        }
        let v: serde_json::Value =
            serde_json::from_str(&txt).map_err(|e| PortalError::Inesperada(e.to_string()))?;
        let msg = v.get("d").and_then(|d| d.as_str()).unwrap_or_default();
        match html::guid_descarga(msg) {
            Some(g) => Ok(ResultadoConsulta::Descarga(g)),
            None => self.fallo(
                "sin_guid_metadatos",
                &b,
                PortalError::Inesperada(format!("sin GUID en: {msg}")),
            ),
        }
    }

    // ───────────────────── XML por comprobante ─────────────────────

    /// Busca el rango y devuelve las filas con botón de descarga de XML (máx. 500 por consulta).
    pub async fn consultar_xml(
        &self,
        tipo: TipoPortal,
        r: Rango,
    ) -> Result<ConsultaXml, PortalError> {
        let url = format!("{}/{}", self.urls.portal, tipo.pagina());
        let mut intento = 0;
        loop {
            intento += 1;
            match self.buscar(&url, tipo, r).await {
                Ok(Busqueda::Vacio) => return Ok(ConsultaXml::Vacio),
                Ok(Busqueda::Tope500) => return Ok(ConsultaXml::Tope500),
                Ok(Busqueda::Resultados(texto)) => {
                    return Ok(ConsultaXml::Filas(html::filas_cfdi(&texto)))
                }
                Err(PortalError::Inesperada(m)) if intento < MAX_REINTENTOS_PAGINA => {
                    tracing::warn!("portal: reintentando consulta ({m})");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Baja el XML de una fila. Cada uno cuenta contra la cuota diaria del SAT (`CuotaAgotada`).
    pub async fn descargar_cfdi(&self, url_relativa: &str) -> Result<Vec<u8>, PortalError> {
        let url = if url_relativa.starts_with("http") {
            url_relativa.to_string()
        } else {
            format!(
                "{}/{}",
                self.urls.portal,
                url_relativa.trim_start_matches('/')
            )
        };
        let (st, b) = self.get_bytes(&url).await?;
        // El SAT antepone una marca BOM (EF BB BF) al XML.
        let b = b
            .strip_prefix(&[0xEF, 0xBB, 0xBF][..])
            .map(<[u8]>::to_vec)
            .unwrap_or(b);
        let txt = String::from_utf8_lossy(&b);
        if html::cuota_agotada(&txt) {
            return self.fallo(
                "cuota_xml",
                &b,
                PortalError::CuotaAgotada(html::mensaje_cuota(&txt)),
            );
        }
        let t = txt.trim_start();
        if st == 200
            && (t.starts_with("<?xml") || t.starts_with("<cfdi:") || t.starts_with("<Comprobante"))
        {
            return Ok(b);
        }
        let visto: String = html::texto_visible(&txt).chars().take(160).collect();
        self.fallo(
            "xml_inesperado",
            &b,
            PortalError::Inesperada(format!("el SAT no devolvió un XML (HTTP {st}): {visto}")),
        )
    }

    /// PDF (representación impresa) de un comprobante: el portal lo genera con un PageMethod
    /// (`…aspx/RecuperaRepresentacionImpresa`) que devuelve la URL del archivo.
    pub async fn descargar_pdf(
        &self,
        tipo: TipoPortal,
        token: &str,
    ) -> Result<Vec<u8>, PortalError> {
        let url = format!(
            "{}/{}/RecuperaRepresentacionImpresa",
            self.urls.portal,
            tipo.pagina()
        );
        let cuerpo = serde_json::json!({ "datos": token }).to_string();
        let rb = self
            .http
            .post(url)
            .header("Content-Type", "application/json; charset=utf-8")
            .header("X-Requested-With", "XMLHttpRequest")
            .body(cuerpo.clone());
        let (st, b) = self.enviar(rb, "POST", &cuerpo).await?;
        let txt = String::from_utf8_lossy(&b).into_owned();
        if html::cuota_agotada(&txt) {
            return self.fallo(
                "cuota_pdf",
                &b,
                PortalError::CuotaAgotada(html::mensaje_cuota(&txt)),
            );
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else {
            return self.fallo(
                "pdf_respuesta_inesperada",
                &b,
                PortalError::Inesperada(format!("PDF: respuesta inesperada (HTTP {st})")),
            );
        };
        let dest = v.get("d").and_then(|d| d.as_str()).unwrap_or_default();
        if dest.is_empty() {
            return self.fallo(
                "pdf_sin_direccion",
                &b,
                PortalError::Inesperada("PDF: el SAT no devolvió la dirección del archivo".into()),
            );
        }
        let dest = if dest.starts_with("http") {
            dest.to_string()
        } else {
            format!("{}/{}", self.urls.portal, dest.trim_start_matches('/'))
        };
        let (st, pdf) = self.get_bytes(&dest).await?;
        if st == 200 && pdf.starts_with(b"%PDF") {
            return Ok(pdf);
        }
        self.fallo(
            "pdf_no_es_pdf",
            &pdf,
            PortalError::Inesperada(format!("PDF: el SAT no devolvió un PDF (HTTP {st})")),
        )
    }

    // ───────────────────── recuperar descargas ─────────────────────

    /// Baja el zip de una descarga ya lista (enlace directo o postback de ASP.NET).
    async fn bajar_recuperacion(
        &self,
        pag: &str,
        guid: &str,
        rec: Recuperacion,
    ) -> Result<Vec<u8>, PortalError> {
        let url = format!("{}/ConsultaDescargaMasiva.aspx", self.urls.portal);
        match rec {
            Recuperacion::Lista(u) => {
                let u = if u.starts_with("http") {
                    u
                } else {
                    format!("{}/{}", self.urls.portal, u.trim_start_matches('/'))
                };
                let (st, b) = self.get_bytes(&u).await?;
                if st == 200 && b.starts_with(b"PK") {
                    return Ok(b);
                }
                if html::cuota_agotada(&String::from_utf8_lossy(&b)) {
                    return self.fallo(
                        "cuota_zip",
                        &b,
                        PortalError::CuotaAgotada(html::mensaje_cuota(&String::from_utf8_lossy(
                            &b,
                        ))),
                    );
                }
                self.fallo(
                    "zip_inesperado",
                    &b,
                    PortalError::Inesperada(format!(
                        "la descarga {guid} no devolvió un zip (HTTP {st})"
                    )),
                )
            }
            Recuperacion::Postback { folio, token } => {
                // Lo mismo que hace el navegador: llena los dos campos ocultos y «pulsa» el LinkButton.
                let mut campos = html::campos_ocultos(pag);
                campos.insert("ctl00$MainContent$hfFolioDescargaActual".into(), folio);
                campos.insert("ctl00$MainContent$hfUrlDescargaActual".into(), token);
                campos.insert(
                    "__EVENTTARGET".into(),
                    "ctl00$MainContent$setLinkButtonDescarga".into(),
                );
                campos.insert("__EVENTARGUMENT".into(), String::new());
                campos.retain(|k, _| k.contains('$') || k.starts_with("__"));
                let campos: Vec<(String, String)> = campos.into_iter().collect();
                let cuerpo = campos
                    .iter()
                    .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
                    .collect::<Vec<_>>()
                    .join("&");
                let rb = self
                    .http
                    .post(&url)
                    .header("Content-Type", "application/x-www-form-urlencoded")
                    .body(cuerpo.clone());
                let (st, mut b) = self.enviar(rb, "POST", &cuerpo).await?;
                if !b.starts_with(b"PK") {
                    // Algunas respuestas devuelven una página que redirige al archivo.
                    let txt = String::from_utf8_lossy(&b).into_owned();
                    if let Some(dest) = html::redireccion_js(&txt) {
                        let dest = if dest.starts_with("http") {
                            dest
                        } else {
                            format!("{}/{}", self.urls.portal, dest.trim_start_matches('/'))
                        };
                        b = self.get_bytes(&dest).await?.1;
                    } else if html::cuota_agotada(&txt) {
                        return self.fallo(
                            "cuota_zip",
                            txt.as_bytes(),
                            PortalError::CuotaAgotada(html::mensaje_cuota(&txt)),
                        );
                    }
                }
                if b.starts_with(b"PK") {
                    return Ok(b);
                }
                self.fallo(
                    "zip_inesperado",
                    &b,
                    PortalError::Inesperada(format!(
                        "la descarga {guid} no devolvió un zip (HTTP {st})"
                    )),
                )
            }
            Recuperacion::Pendiente | Recuperacion::NoListada => Err(PortalError::Inesperada(
                "la descarga aún no está lista".into(),
            )),
        }
    }

    /// Espera y baja una descarga del portal (`None` = no estuvo lista a tiempo).
    pub async fn recuperar(
        &self,
        guid: &str,
        espera: Duration,
        max_intentos: u32,
    ) -> Result<Option<Vec<u8>>, PortalError> {
        let r = self
            .recuperar_todas(&[guid.to_string()], espera, max_intentos, &|_, _| {})
            .await?;
        Ok(r.into_iter().next().and_then(|(_, b)| b))
    }

    /// Recupera VARIAS descargas con una sola lectura de la página por ronda (en vez de una por descarga):
    /// en cada ronda baja las que ya están listas y espera por las demás. `avance(listas, total)`.
    pub async fn recuperar_todas(
        &self,
        guids: &[String],
        espera: Duration,
        max_intentos: u32,
        avance: &(dyn Fn(usize, usize) + Send + Sync),
    ) -> Result<Vec<(String, Option<Vec<u8>>)>, PortalError> {
        let url = format!("{}/ConsultaDescargaMasiva.aspx", self.urls.portal);
        let mut salida: Vec<(String, Option<Vec<u8>>)> =
            guids.iter().map(|g| (g.clone(), None)).collect();
        let total = guids.len();
        for ronda in 1..=max_intentos {
            let mut pag = self.get(&url).await?;
            let (mut pendientes, mut listas) = (0usize, 0usize);
            for i in 0..salida.len() {
                if salida[i].1.is_some() {
                    listas += 1;
                    continue;
                }
                let rec = html::buscar_descarga(&pag, &salida[i].0);
                if matches!(rec, Recuperacion::Pendiente | Recuperacion::NoListada) {
                    pendientes += 1;
                    continue;
                }
                let b = self
                    .bajar_recuperacion(&pag, &salida[i].0.clone(), rec)
                    .await?;
                salida[i].1 = Some(b);
                listas += 1;
                avance(listas, total);
                // El postback gasta el estado de la página: se vuelve a leer para la siguiente.
                if i + 1 < salida.len() {
                    pag = self.get(&url).await?;
                }
            }
            tracing::info!("portal: recuperación, ronda {ronda}: {listas} de {total} listas, {pendientes} pendientes");
            if pendientes == 0 {
                break;
            }
            tokio::time::sleep(espera).await;
        }
        Ok(salida)
    }
}

enum Busqueda {
    Vacio,
    Tope500,
    Resultados(String),
}

/// Resultado de buscar CFDI con XML descargable.
#[derive(Debug, PartialEq, Eq)]
pub enum ConsultaXml {
    Vacio,
    Tope500,
    Filas(Vec<html::FilaCfdi>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ResultadoConsulta {
    Vacio,
    /// El portal truncó a 500: hay que partir el rango.
    Tope500,
    Descarga(String),
}

fn campos_fecha(tipo: TipoPortal, r: Rango) -> Vec<(String, String)> {
    let f = |k: &str, v: String| (format!("ctl00$MainContent${k}"), v);
    match tipo {
        // Rango de fechas con calendario (inferido de los nombres del original).
        TipoPortal::Emitidos => vec![
            f(
                "CldFechaInicial2$Calendario_text",
                r.ini.format("%d/%m/%Y").to_string(),
            ),
            f("CldFechaInicial2$DdlHora", r.ini.hour().to_string()),
            f("CldFechaInicial2$DdlMinuto", r.ini.minute().to_string()),
            f("CldFechaInicial2$DdlSegundo", r.ini.second().to_string()),
            f(
                "CldFechaFinal2$Calendario_text",
                r.fin.format("%d/%m/%Y").to_string(),
            ),
            f("CldFechaFinal2$DdlHora", r.fin.hour().to_string()),
            f("CldFechaFinal2$DdlMinuto", r.fin.minute().to_string()),
            f("CldFechaFinal2$DdlSegundo", r.fin.second().to_string()),
        ],
        // Año/mes/día + hora inicio/fin (el portal de recibidos consulta un día a la vez).
        TipoPortal::Recibidos => vec![
            f("CldFecha$DdlAnio", r.ini.year().to_string()),
            f("CldFecha$DdlMes", r.ini.month().to_string()),
            // Día «0» = todo el mes (el portal lo ofrece); un rango de varios días solo llega aquí si es un mes completo.
            f(
                "CldFecha$DdlDia",
                if r.ini.date() == r.fin.date() {
                    format!("{:02}", r.ini.day())
                } else {
                    "0".to_string()
                },
            ),
            f("CldFecha$DdlHora", r.ini.hour().to_string()),
            f("CldFecha$DdlMinuto", r.ini.minute().to_string()),
            f("CldFecha$DdlSegundo", r.ini.second().to_string()),
            f("CldFecha$DdlHoraFin", r.fin.hour().to_string()),
            f("CldFecha$DdlMinutoFin", r.fin.minute().to_string()),
            f("CldFecha$DdlSegundoFin", r.fin.second().to_string()),
        ],
    }
}

fn redactar(cuerpo: &str) -> String {
    cuerpo
        .split('&')
        .map(|p| {
            if p.starts_with("Ecom_Password=") {
                "Ecom_Password=***"
            } else {
                p
            }
        })
        .collect::<Vec<_>>()
        .join("&")
}

pub type Campos = BTreeMap<String, String>;

/// Cadena completa de causas de un error de red (el mensaje de `reqwest` solo dice «error sending request»).
pub(crate) fn causa_red(e: &reqwest::Error) -> String {
    use std::error::Error;
    let mut v = vec![if e.is_timeout() {
        "tiempo agotado".to_string()
    } else if e.is_connect() {
        "no se pudo conectar".to_string()
    } else {
        "no se pudo enviar la petición".to_string()
    }];
    let mut src = e.source();
    while let Some(x) = src {
        v.push(x.to_string());
        src = x.source();
    }
    v.join(" ← ")
}
