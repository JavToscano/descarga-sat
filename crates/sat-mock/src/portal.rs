//! Simulador del portal CFDI del SAT (login RFC+CIEC con captcha, consulta con tope de 500,
//! DescargaMetadatos y recuperación). Reproduce el flujo de docs/04-canal-ciec.md.
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use chrono::NaiveDateTime;
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};
use wiremock::{matchers::any, Mock, MockServer, Request, Respond, ResponseTemplate};

pub const CAPTCHA_OK: &str = "AB12";
pub const CIEC_OK: &str = "secreto";

#[derive(Clone)]
pub struct Cfdi {
    pub uuid: String,
    pub fecha: NaiveDateTime,
}

#[derive(Default)]
pub struct PortalState {
    pub cfdis: Vec<Cfdi>,
    /// Máximo de filas que el portal muestra (500 en el SAT real; pequeño en pruebas).
    pub tope: usize,
    pub descargas: HashMap<String, Vec<u8>>,
    pub polls: HashMap<String, u32>,
    /// Consultas de búsqueda recibidas (rango ini|fin).
    pub busquedas: Vec<(NaiveDateTime, NaiveDateTime)>,
    pub logins_ok: u32,
    pub captchas_pedidos: u32,
    pub sesion: bool,
    pub captcha_mal_primero: bool,
    /// Cuota diaria de XML (None = sin límite) y cuántos se han servido.
    pub cuota_xml: Option<usize>,
    pub xml_servidos: usize,
}

pub struct MockPortal {
    pub server: MockServer,
    pub state: Arc<Mutex<PortalState>>,
}

impl MockPortal {
    pub async fn start(cfdis: Vec<Cfdi>, tope: usize) -> Self {
        let server = MockServer::start().await;
        let state = Arc::new(Mutex::new(PortalState {
            cfdis,
            tope,
            ..Default::default()
        }));
        Mock::given(any())
            .respond_with(Handler(state.clone()))
            .mount(&server)
            .await;
        Self { server, state }
    }
    pub fn url(&self) -> String {
        self.server.uri()
    }
}

struct Handler(Arc<Mutex<PortalState>>);

fn form(body: &[u8]) -> HashMap<String, String> {
    String::from_utf8_lossy(body)
        .split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| {
            (
                urlencoding::decode(k)
                    .map(|s| s.into_owned())
                    .unwrap_or_default(),
                urlencoding::decode(&v.replace('+', " "))
                    .map(|s| s.into_owned())
                    .unwrap_or_default(),
            )
        })
        .collect()
}

fn html(s: impl Into<String>) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "text/html; charset=utf-8")
        .set_body_string(s.into())
}

fn campo(f: &HashMap<String, String>, k: &str) -> u32 {
    f.get(&format!("ctl00$MainContent${k}"))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn rango(f: &HashMap<String, String>, recibidos: bool) -> Option<(NaiveDateTime, NaiveDateTime)> {
    let fecha = |k: &str| {
        let v = f.get(&format!("ctl00$MainContent${k}"))?;
        chrono::NaiveDate::parse_from_str(v, "%d/%m/%Y").ok()
    };
    if recibidos {
        let (anio, mes, dia) = (
            campo(f, "CldFecha$DdlAnio") as i32,
            campo(f, "CldFecha$DdlMes"),
            campo(f, "CldFecha$DdlDia"),
        );
        if dia == 0 {
            // Como el portal real: día 0 = todo el mes.
            let ini = chrono::NaiveDate::from_ymd_opt(anio, mes, 1)?.and_hms_opt(0, 0, 0)?;
            let sig = if mes == 12 {
                chrono::NaiveDate::from_ymd_opt(anio + 1, 1, 1)?
            } else {
                chrono::NaiveDate::from_ymd_opt(anio, mes + 1, 1)?
            };
            return Some((ini, sig.pred_opt()?.and_hms_opt(23, 59, 59)?));
        }
        let d = chrono::NaiveDate::from_ymd_opt(anio, mes, dia)?;
        let ini = d.and_hms_opt(
            campo(f, "CldFecha$DdlHora"),
            campo(f, "CldFecha$DdlMinuto"),
            campo(f, "CldFecha$DdlSegundo"),
        )?;
        let fin = d.and_hms_opt(
            campo(f, "CldFecha$DdlHoraFin"),
            campo(f, "CldFecha$DdlMinutoFin"),
            campo(f, "CldFecha$DdlSegundoFin"),
        )?;
        Some((ini, fin))
    } else {
        let ini = fecha("CldFechaInicial2$Calendario_text")?.and_hms_opt(
            campo(f, "CldFechaInicial2$DdlHora"),
            campo(f, "CldFechaInicial2$DdlMinuto"),
            campo(f, "CldFechaInicial2$DdlSegundo"),
        )?;
        let fin = fecha("CldFechaFinal2$Calendario_text")?.and_hms_opt(
            campo(f, "CldFechaFinal2$DdlHora"),
            campo(f, "CldFechaFinal2$DdlMinuto"),
            campo(f, "CldFechaFinal2$DdlSegundo"),
        )?;
        Some((ini, fin))
    }
}

fn zip_meta(rows: &[Cfdi]) -> Vec<u8> {
    let mut txt = String::from("Uuid~RfcEmisor~NombreEmisor~RfcReceptor~NombreReceptor~RfcPac~FechaEmision~FechaCertificacionSat~Monto~EfectoComprobante~Estatus~FechaCancelacion\n");
    for c in rows {
        let f = c.fecha.format("%Y-%m-%d %H:%M:%S");
        txt.push_str(&format!(
            "{}~AAA010101AAA~Emisor~BBB020202BBB~Receptor~PAC010101AAA~{f}~{f}~100.00~I~1~\n",
            c.uuid
        ));
    }
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let _ = w.start_file("meta.txt", zip::write::SimpleFileOptions::default());
        let _ = w.write_all(txt.as_bytes());
        let _ = w.finish();
    }
    buf.into_inner()
}

impl Respond for Handler {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        let path = req.url.path().to_string();
        let query = req.url.query().unwrap_or_default().to_string();
        let post = req.method.as_str() == "POST";
        let Ok(mut st) = self.0.lock() else {
            return ResponseTemplate::new(500);
        };
        match path.as_str() {
            "/nidp/app/login" if !post => {
                st.captchas_pedidos += 1;
                let img = B64.encode([0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3]);
                html(format!("<html><label><img src=\"data:image/jpeg;base64,{img}\"></label></html>"))
            }
            "/nidp/wsfed/ep" | "/nidp/app/login" if post => {
                let f = form(&req.body);
                if f.get("Ecom_Password").map(String::as_str) != Some(CIEC_OK) {
                    return html("<html>Credenciales invalidas</html>");
                }
                let mal = st.captcha_mal_primero && st.captchas_pedidos < 2;
                if f.get("userCaptcha").map(String::as_str) != Some(CAPTCHA_OK) || mal {
                    return html("<script>var error = 'Captcha no v\u{e1}lido';</script>");
                }
                st.logins_ok += 1;
                html("<script>window.location.href='https://cfdiau.sat.gob.mx:443/nidp/wsfed/ep?sid=0'</script> nidp/wsfed/ep?sid=0")
            }
            "/nidp/wsfed/ep" => html("<form method=\"post\" action=\"/ep-final\"><input name=\"wa\" value=\"wsignin1.0\"><input name=\"wresult\" value=\"&lt;token&gt;\"><input name=\"wctx\" value=\"ctx\"></form>"),
            "/ep-final" => {
                st.sesion = true;
                html("")
            }
            "/" => html(if st.sesion { "Seleccione la opci&oacute;n deseada:" } else { "login" }),
            "/logout.aspx" | "/nidp/wsfed/loreply" => {
                st.sesion = false;
                html("bye")
            }
            "/ConsultaEmisor.aspx" | "/ConsultaReceptor.aspx" => {
                if !st.sesion {
                    return html("<html>Error.aspx?aspxerrorpath=/Consulta</html>");
                }
                if !post {
                    return html("<form><input type=\"hidden\" name=\"__VIEWSTATE\" value=\"vs0\"><input type=\"hidden\" name=\"ctl00$MainContent$hfInicial\" value=\"\"></form>");
                }
                let f = form(&req.body);
                if f.get("__EVENTTARGET").is_some_and(|t| t.ends_with("RdoFechas")) {
                    return html("3|hiddenField|__VIEWSTATE|vs1|");
                }
                let recibidos = path.contains("Receptor");
                let Some((a, b)) = rango(&f, recibidos) else { return html("Error.aspx?aspxerrorpath=/Consulta") };
                st.busquedas.push((a, b));
                let n = st.cfdis.iter().filter(|c| c.fecha >= a && c.fecha <= b).count();
                if n == 0 {
                    return html("<div id=\"ctl00_MainContent_PnlNoResultados\" style=\"text-align:center;\">No existen registros</div>");
                }
                let aviso = if n > st.tope { "La consulta realizada solo muestra los primeros 500 registros" } else { "" };
                let params = format!("{}|{}", a.format("%Y-%m-%dT%H:%M:%S"), b.format("%Y-%m-%dT%H:%M:%S"));
                // Como el portal real: una fila por comprobante con casilla (UUID sin comillas) y botón de descarga.
                let filas: String = st
                    .cfdis
                    .iter()
                    .filter(|c| c.fecha >= a && c.fecha <= b)
                    .take(st.tope)
                    .map(|c| format!("<tr><td><input id=\"ListaFolios\" name =\"ListaFolios\" type=\"checkbox\" value={} /></td><td><span id=\"BtnDescarga\" name=\"BtnDescarga\" onclick=\"return AccionCfdi('RecuperaCfdi.aspx?Datos=tok-{}','Recuperacion');\"></span><span name=\"BtnRI\" onclick=\"recuperaRepresentacionImpresa('ri-{}');\"></span></td></tr>", c.uuid, c.uuid, c.uuid))
                    .collect();
                html(format!("{aviso}<table>{filas}</table><div id=\"ctl00_MainContent_PnlNoResultados\" style=\"text-align:center;display:none;\"></div><input type=\"hidden\" id=\"hfParametrosMetadata\" name=\"hfParametrosMetadata\" value=\"{params}\">"))
            }
            "/ConsultaEmisor.aspx/RecuperaRepresentacionImpresa" | "/ConsultaReceptor.aspx/RecuperaRepresentacionImpresa" => {
                let cuerpo = String::from_utf8_lossy(&req.body).into_owned();
                let uuid = cuerpo.split("ri-").nth(1).and_then(|r| r.split('"').next()).unwrap_or_default().to_string();
                ResponseTemplate::new(200).insert_header("content-type", "application/json").set_body_string(format!("{{\"d\":\"/RI/{uuid}.pdf\"}}"))
            }
            p if p.starts_with("/RI/") => ResponseTemplate::new(200).insert_header("content-type", "application/pdf").set_body_bytes(b"%PDF-1.4 mock".to_vec()),
            "/RecuperaCfdi.aspx" => {
                if !st.sesion {
                    return html("<html>Error.aspx?aspxerrorpath=/RecuperaCfdi.aspx</html>");
                }
                if st.cuota_xml.is_some_and(|q| st.xml_servidos >= q) {
                    return html("<html>Ya no puedes descargar m\u{e1}s documentos</html>");
                }
                let uuid = query.trim_start_matches("Datos=tok-").to_string();
                if !st.cfdis.iter().any(|c| c.uuid == uuid) {
                    return ResponseTemplate::new(404);
                }
                st.xml_servidos += 1;
                ResponseTemplate::new(200).insert_header("content-type", "text/xml").set_body_string(format!("\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?><cfdi:Comprobante xmlns:cfdi=\"http://www.sat.gob.mx/cfd/4\" Version=\"4.0\" Fecha=\"2025-01-05T10:30:00\" Total=\"100.00\" TipoDeComprobante=\"I\"><cfdi:Emisor Rfc=\"AAA010101AAA\" Nombre=\"E\"/><cfdi:Receptor Rfc=\"BBB010101BBB\" Nombre=\"R\"/><cfdi:Complemento><tfd:TimbreFiscalDigital xmlns:tfd=\"http://www.sat.gob.mx/TimbreFiscalDigital\" UUID=\"{uuid}\" FechaTimbrado=\"2025-01-05T10:31:02\" RfcProvCertif=\"SPR190613I52\"/></cfdi:Complemento></cfdi:Comprobante>"))
            }
            "/ConsultaEmisor.aspx/DescargaMetadatos" | "/ConsultaReceptor.aspx/DescargaMetadatos" => {
                let v: serde_like::Body = serde_like::parse(&req.body);
                let Some(p) = v.parametros.and_then(|b| B64.decode(b).ok()).and_then(|b| String::from_utf8(b).ok()) else {
                    return ResponseTemplate::new(500).set_body_string("{\"Message\":\"bad\"}");
                };
                let Some((a, b)) = p.split_once('|') else { return ResponseTemplate::new(500).set_body_string("{\"Message\":\"bad\"}") };
                let (Ok(a), Ok(b)) = (NaiveDateTime::parse_from_str(a, "%Y-%m-%dT%H:%M:%S"), NaiveDateTime::parse_from_str(b, "%Y-%m-%dT%H:%M:%S")) else {
                    return ResponseTemplate::new(500).set_body_string("{\"Message\":\"bad\"}");
                };
                let rows: Vec<Cfdi> = st.cfdis.iter().filter(|c| c.fecha >= a && c.fecha <= b).cloned().collect();
                let guid = format!("G-{:04}", st.descargas.len() + 1);
                st.descargas.insert(guid.clone(), zip_meta(&rows));
                ResponseTemplate::new(200).insert_header("content-type", "application/json").set_body_string(format!("{{\"d\":\"Se ha generado la descarga:{guid}, en la opci\u{f3}n: Recuperar descargas de CFDI\"}}"))
            }
            "/ConsultaDescargaMasiva.aspx" if post => {
                // Postback del LinkButton «setLinkButtonDescarga»: devuelve el zip del folio indicado.
                let f = form(&req.body);
                let g = f.get("ctl00$MainContent$hfFolioDescargaActual").cloned().unwrap_or_default();
                let tok = f.get("ctl00$MainContent$hfUrlDescargaActual").cloned().unwrap_or_default();
                if f.get("__EVENTTARGET").map(String::as_str) != Some("ctl00$MainContent$setLinkButtonDescarga") || tok != "token-blob" {
                    return ResponseTemplate::new(400);
                }
                match st.descargas.get(&g) {
                    Some(b) => ResponseTemplate::new(200).insert_header("content-type", "application/zip").set_body_bytes(b.clone()),
                    None => ResponseTemplate::new(404),
                }
            }
            "/ConsultaDescargaMasiva.aspx" => {
                let mut filas = String::new();
                let guids: Vec<String> = st.descargas.keys().cloned().collect();
                for g in guids {
                    let n = st.polls.entry(g.clone()).or_insert(0);
                    *n += 1;
                    // Primer sondeo: en proceso; después, lista con enlace.
                    if *n >= 2 {
                        filas.push_str(&format!("<tr><td><span onclick=\"return AccionRetencion('{g}','token-blob','Recuperacion');\" title=\"Descargar\"></span></td><td>{g}</td></tr>"));
                    } else {
                        filas.push_str(&format!("<tr><td>{g}</td><td>En proceso</td></tr>"));
                    }
                }
                html(format!("<form><input type=\"hidden\" name=\"__VIEWSTATE\" value=\"vs\"><input type=\"hidden\" name=\"ctl00$MainContent$hfFolioDescargaActual\" id=\"hfFolioDescargaActual\"><input type=\"hidden\" name=\"ctl00$MainContent$hfUrlDescargaActual\" id=\"hfUrlDescargaActual\"><table>{filas}</table></form>"))
            }
            p if p.starts_with("/Descargas/") => {
                let g = p.trim_start_matches("/Descargas/").trim_end_matches(".zip");
                match st.descargas.get(g) {
                    Some(b) => ResponseTemplate::new(200).insert_header("content-type", "application/zip").set_body_bytes(b.clone()),
                    None => ResponseTemplate::new(404),
                }
            }
            "/nidp/jcaptcha.jpg" => ResponseTemplate::new(404),
            _ => {
                let _ = query;
                ResponseTemplate::new(404)
            }
        }
    }
}

/// Mini-parser del JSON `{"Parametros":"..."}` (evita depender de serde en el mock).
mod serde_like {
    pub struct Body {
        pub parametros: Option<String>,
    }
    pub fn parse(b: &[u8]) -> Body {
        let s = String::from_utf8_lossy(b);
        let parametros = s
            .split("\"Parametros\":\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .map(str::to_string);
        Body { parametros }
    }
}
