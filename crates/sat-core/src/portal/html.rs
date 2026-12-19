//! Extracción de datos de las páginas del portal (funciones puras, testeables con fixtures).
use base64::Engine;
use scraper::{Html, Selector};
use std::collections::BTreeMap;

pub const MSG_LIMITE_500: &str = "La consulta realizada solo muestra los primeros 500 registros";
pub const MSG_SIN_SESION: &str = "Seleccione la opci";
pub const MSG_CUOTA_XML: &str = "Ya no puedes descargar más documentos";

/// Texto visible de una página: sin `<script>`/`<style>` ni etiquetas, con espacios colapsados.
/// Importa porque el portal lleva el aviso de cuota dentro de un `<script>` en TODAS sus páginas.
pub fn texto_visible(h: &str) -> String {
    let mut out = String::with_capacity(h.len() / 4);
    let low = h.to_ascii_lowercase();
    let mut i = 0;
    while i < h.len() {
        let resto = &low[i..];
        if resto.starts_with("<script") || resto.starts_with("<style") {
            let cierre = if resto.starts_with("<script") {
                "</script>"
            } else {
                "</style>"
            };
            i += resto
                .find(cierre)
                .map(|p| p + cierre.len())
                .unwrap_or(resto.len());
        } else if resto.starts_with('<') {
            i += resto.find('>').map(|p| p + 1).unwrap_or(resto.len());
            out.push(' ');
        } else {
            let Some(c) = h[i..].chars().next() else {
                break;
            };
            out.push(c);
            i += c.len_utf8();
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// La frase con la que el SAT explica el límite (p. ej. «…máximo de 2,000 archivos por día»), tal cual la muestra.
pub fn mensaje_cuota(h: &str) -> String {
    let v = texto_visible(h);
    match v.find(MSG_CUOTA_XML) {
        Some(i) => v[i..].chars().take(220).collect(),
        None => MSG_CUOTA_XML.to_string(),
    }
}

/// ¿El SAT dice de verdad que se agotó la cuota? Solo cuenta el aviso en el cuerpo visible o el campo
/// oculto marcado por el servidor; el texto dentro del `<script>` está en cualquier página y no prueba nada.
pub fn cuota_agotada(h: &str) -> bool {
    texto_visible(h).contains(MSG_CUOTA_XML) || h.contains("value=\"CuotaCompleta\"")
}

fn sel(s: &str) -> Selector {
    // Los selectores son literales del código; un error aquí es un bug de programación.
    #[allow(clippy::expect_used)]
    Selector::parse(s).expect("selector válido")
}

/// Imagen del captcha embebida en la página de login (`data:image/...;base64,`), si existe.
/// Texto de `var error = '…'` que el SAT incrusta en la página de login cuando rechaza el acceso.
pub fn mensaje_error(pagina: &str) -> Option<String> {
    let i = pagina.find("var error = '")? + "var error = '".len();
    let fin = pagina[i..].find("';")?;
    let m = pagina[i..i + fin].trim();
    (!m.is_empty()).then(|| m.to_string())
}

/// Destino de una redirección `window.location.href='…'` incrustada en la página.
pub fn redireccion_js(pagina: &str) -> Option<String> {
    let k = "window.location.href=";
    let i = pagina.find(k)? + k.len();
    let r = pagina[i..].trim_start();
    let q = r.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let fin = r[1..].find(q)?;
    let u = r[1..1 + fin].trim();
    (!u.is_empty()).then(|| u.to_string())
}

pub fn captcha_embebido(html: &str) -> Option<Vec<u8>> {
    let doc = Html::parse_document(html);
    for img in doc.select(&sel("img")) {
        if let Some(src) = img.value().attr("src") {
            if let Some((_, b64)) = src.split_once("base64,") {
                if let Ok(b) = base64::engine::general_purpose::STANDARD.decode(b64.trim()) {
                    return Some(b);
                }
            }
        }
    }
    None
}

/// Campos `<input>` ocultos del formulario (ViewState y similares).
pub fn campos_ocultos(html: &str) -> BTreeMap<String, String> {
    let doc = Html::parse_document(html);
    let mut m = BTreeMap::new();
    for i in doc.select(&sel("input")) {
        let v = i.value();
        if v.attr("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("hidden"))
        {
            if let Some(n) = v.attr("name").or_else(|| v.attr("id")) {
                m.insert(
                    n.to_string(),
                    v.attr("value").unwrap_or_default().to_string(),
                );
            }
        }
    }
    m
}

/// `action` y campos de un `<form>` WS-Federation (wa, wresult, wctx).
pub fn form_wsfed(html: &str) -> Option<(String, BTreeMap<String, String>)> {
    let doc = Html::parse_document(html);
    let f = doc
        .select(&sel("form"))
        .find(|f| f.html().contains("wresult"))?;
    let action = f.value().attr("action")?.to_string();
    let mut campos = BTreeMap::new();
    for i in f.select(&sel("input")) {
        if let Some(n) = i.value().attr("name") {
            campos.insert(
                n.to_string(),
                i.value().attr("value").unwrap_or_default().to_string(),
            );
        }
    }
    Some((action, campos))
}

/// Valor de `hfParametrosMetadata` (en HTML normal o dentro de un delta de UpdatePanel).
pub fn parametros_metadata(texto: &str) -> Option<String> {
    let doc = Html::parse_document(texto);
    doc.select(&sel("input"))
        .find(|i| {
            i.value().attr("id") == Some("hfParametrosMetadata")
                || i.value()
                    .attr("name")
                    .is_some_and(|n| n.ends_with("hfParametrosMetadata"))
        })
        .and_then(|i| i.value().attr("value").map(str::to_string))
}

/// ¿Hay resultados? El portal deja `PnlNoResultados` oculto (`display:none`) cuando sí los hay.
pub fn hay_resultados(texto: &str) -> bool {
    let doc = Html::parse_document(texto);
    doc.select(&sel("#ctl00_MainContent_PnlNoResultados"))
        .next()
        .is_some_and(|d| {
            d.value()
                .attr("style")
                .unwrap_or_default()
                .replace(' ', "")
                .contains("display:none")
        })
}

pub fn tope_500(texto: &str) -> bool {
    texto.contains(MSG_LIMITE_500)
}

pub fn pagina_error(texto: &str) -> bool {
    texto.contains("Ha ocurrido un error al procesar su &uacute;ltima acci&oacute;n")
        || texto.contains("Ha ocurrido un error al procesar su última acción")
        || texto.contains("Error.aspx?aspxerrorpath=")
}

pub fn sesion_portal_activa(texto: &str) -> bool {
    texto.contains(MSG_SIN_SESION)
}

/// Parsea la respuesta delta de un UpdatePanel de ASP.NET AJAX (`len|tipo|id|contenido|`).
/// Devuelve los `hiddenField` actualizados y el HTML de los paneles concatenado.
pub fn delta_ajax(texto: &str) -> (BTreeMap<String, String>, String) {
    let (mut hidden, mut html) = (BTreeMap::new(), String::new());
    let mut resto = texto;
    while let Some((len, r)) = resto.split_once('|') {
        let Ok(len) = len.trim().parse::<usize>() else {
            break;
        };
        let Some((tipo, r)) = r.split_once('|') else {
            break;
        };
        let Some((id, r)) = r.split_once('|') else {
            break;
        };
        // `len` cuenta caracteres del contenido, no bytes.
        let mut it = r.char_indices();
        let fin = it.nth(len).map_or(r.len(), |(i, _)| i);
        let contenido = &r[..fin];
        match tipo {
            "hiddenField" => {
                hidden.insert(id.to_string(), contenido.to_string());
            }
            "updatePanel" => html.push_str(contenido),
            _ => {}
        }
        resto = r.get(fin + 1..).unwrap_or_default();
    }
    (hidden, html)
}

/// GUID de la descarga de metadatos en `{"d":"…descarga:<guid>, en la opción: …"}`.
pub fn guid_descarga(mensaje: &str) -> Option<String> {
    let (_, r) = mensaje.split_once("descarga:")?;
    let g = r.split(", en la opci").next()?.trim();
    (!g.is_empty()).then(|| g.to_string())
}

/// Fila de resultados con XML descargable: UUID y URL relativa (`RecuperaCfdi.aspx?Datos=…`).
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct FilaCfdi {
    pub uuid: String,
    pub url: String,
    /// Token de `recuperaRepresentacionImpresa('…')` para pedir el PDF, si la fila lo trae.
    pub pdf: Option<String>,
}

/// Filas de la tabla de resultados que traen botón de descarga. Un CFDI cancelado recibido
/// normalmente no lo trae: queda fuera (solo aparece en los metadatos).
pub fn filas_cfdi(texto: &str) -> Vec<FilaCfdi> {
    let doc = Html::parse_document(texto);
    let mut v: Vec<FilaCfdi> = vec![];
    for tr in doc.select(&sel("tr")) {
        let Some(uuid) = tr
            .select(&sel("input[name='ListaFolios']"))
            .next()
            .and_then(|i| i.value().attr("value"))
            .map(|u| u.trim().to_string())
        else {
            continue;
        };
        for e in tr.select(&sel("[name='BtnDescarga']")) {
            let oc = e.value().attr("onclick").unwrap_or_default();
            let Some(i) = oc.find("AccionCfdi('") else {
                continue;
            };
            let r = &oc[i + "AccionCfdi('".len()..];
            if let Some(fin) = r.find("','Recuperacion'") {
                // El texto de resultados llega repetido y con tablas anidadas: un UUID, una sola vez.
                if !v.iter().any(|f| f.uuid == uuid) {
                    v.push(FilaCfdi {
                        uuid: uuid.clone(),
                        url: r[..fin].to_string(),
                        pdf: token_pdf(&tr.html()),
                    });
                }
                break;
            }
        }
    }
    v
}

/// Token del botón «Recuperar Representación Impresa» (PDF) de una fila.
fn token_pdf(fila_html: &str) -> Option<String> {
    let k = "recuperaRepresentacionImpresa('";
    let i = fila_html.find(k)? + k.len();
    let t = &fila_html[i..i + fila_html[i..].find('\'')?];
    (!t.is_empty()).then(|| t.to_string())
}

/// Estado de una descarga en «Recuperar descargas»: URL del zip si ya está lista.
#[derive(Debug, PartialEq, Eq)]
pub enum Recuperacion {
    NoListada,
    Pendiente,
    Lista(String),
    /// Botón `AccionRetencion(folio, token, 'Recuperacion')`: hay que hacer el postback de ASP.NET.
    Postback {
        folio: String,
        token: String,
    },
}

pub fn buscar_descarga(html: &str, guid: &str) -> Recuperacion {
    let doc = Html::parse_document(html);
    let g = guid.to_lowercase();
    for tr in doc.select(&sel("tr")) {
        if !tr.html().to_lowercase().contains(&g) {
            continue;
        }
        for a in tr.select(&sel("a[href]")) {
            let h = a.value().attr("href").unwrap_or_default();
            if !h.is_empty() && !h.starts_with("javascript:") && !h.starts_with('#') {
                return Recuperacion::Lista(h.to_string());
            }
        }
        for e in tr.select(&sel("[onclick]")) {
            let oc = e.value().attr("onclick").unwrap_or_default();
            if let Some((folio, token)) = accion_retencion(oc) {
                return Recuperacion::Postback { folio, token };
            }
            if let Some(u) = url_en_js(oc) {
                return Recuperacion::Lista(u);
            }
        }
        return Recuperacion::Pendiente;
    }
    Recuperacion::NoListada
}

/// `AccionRetencion('folio','token','Recuperacion')` → (folio, token).
fn accion_retencion(oc: &str) -> Option<(String, String)> {
    let i = oc.find("AccionRetencion(")? + "AccionRetencion(".len();
    let mut partes = oc[i..].split('\'').skip(1).step_by(2);
    let folio = partes.next()?.to_string();
    let token = partes.next()?.to_string();
    (partes.next()? == "Recuperacion").then_some((folio, token))
}

fn url_en_js(s: &str) -> Option<String> {
    let ini = s.find(['\'', '"'])?;
    let q = s.as_bytes()[ini] as char;
    let r = &s[ini + 1..];
    let u = &r[..r.find(q)?];
    (u.contains('/') || u.contains(".aspx")).then(|| u.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn el_aviso_de_cuota_en_el_script_no_cuenta() {
        let pagina = "<html><body><p>Error</p><script>if (x == 'CuotaCompleta') { a.innerHTML = 'Ya no puedes descargar más documentos, espera hasta mañana.'; }</script></body></html>";
        assert!(!super::cuota_agotada(pagina));
        assert!(super::cuota_agotada(
            "<html><div class='alert'>Ya no puedes descargar más documentos</div></html>"
        ));
        assert!(super::cuota_agotada(
            "<input id=\"hfDescarga\" value=\"CuotaCompleta\" />"
        ));
        assert_eq!(
            super::texto_visible("<p>Hola <b>mundo</b></p><script>x()</script>"),
            "Hola mundo"
        );
    }

    use super::*;

    #[test]
    fn descarga_por_postback_como_el_portal_real() {
        let h = "<table><tr><td><span onclick=\"return AccionRetencion('AB-12','P4Ne/+tok==','Recuperacion');\" title=\"Descargar\"></span></td><td>AB-12</td></tr></table>";
        assert_eq!(
            buscar_descarga(h, "ab-12"),
            Recuperacion::Postback {
                folio: "AB-12".into(),
                token: "P4Ne/+tok==".into()
            }
        );
        assert_eq!(buscar_descarga(h, "otro"), Recuperacion::NoListada);
    }

    #[test]
    fn filas_cfdi_del_portal() {
        let h = "<table><tr><td><input id=\"ListaFolios\" name =\"ListaFolios\" type=\"checkbox\" value=012AA38B-123C-4A59-A4E5-FE55B8F3E910 /></td>\
<td><span id=\"BtnDescarga\" name=\"BtnDescarga\" onclick=\"return AccionCfdi('RecuperaCfdi.aspx?Datos=AbC+/=','Recuperacion');\"></span><span name=\"BtnRI\" onclick=\"recuperaRepresentacionImpresa('TOK/PDF==');\"></span></td></tr>\
<tr><td><input name=\"ListaFolios\" type=\"checkbox\" value=\"SIN-XML\"></td><td></td></tr></table>";
        let esperado = vec![FilaCfdi {
            uuid: "012AA38B-123C-4A59-A4E5-FE55B8F3E910".into(),
            url: "RecuperaCfdi.aspx?Datos=AbC+/=".into(),
            pdf: Some("TOK/PDF==".into()),
        }];
        assert_eq!(filas_cfdi(h), esperado);
        // Mismo contenido repetido (como llega el delta de ASP.NET + el panel) no duplica descargas.
        assert_eq!(
            filas_cfdi(&format!("{h}{h}<table><tr><td>{h}</td></tr></table>")),
            esperado
        );
    }

    #[test]
    fn redireccion_js_del_login() {
        let p = "<script>\n <!--\n window.location.href='https://cfdiau.sat.gob.mx/nidp/app?sid=0';\n -->";
        assert_eq!(
            redireccion_js(p).as_deref(),
            Some("https://cfdiau.sat.gob.mx/nidp/app?sid=0")
        );
        assert_eq!(redireccion_js("sin nada"), None);
    }

    #[test]
    fn delta_extrae_hidden_y_paneles() {
        let d = "9|updatePanel|up1|<b>ok</b>|3|hiddenField|__VIEWSTATE|abc|";
        let (h, html) = delta_ajax(d);
        assert_eq!(h.get("__VIEWSTATE").map(String::as_str), Some("abc"));
        assert_eq!(html, "<b>ok</b>");
    }

    #[test]
    fn guid_y_resultados() {
        assert_eq!(
            guid_descarga("Se generó la descarga:AB-12, en la opción: Recuperar").as_deref(),
            Some("AB-12")
        );
        assert!(hay_resultados("<div id=\"ctl00_MainContent_PnlNoResultados\" style=\"text-align:center;display:none;\"></div>"));
        assert!(!hay_resultados(
            "<div id=\"ctl00_MainContent_PnlNoResultados\" style=\"text-align:center;\"></div>"
        ));
    }

    #[test]
    fn recuperar_distingue_estados() {
        let h = "<table><tr><td>G-1</td><td><a href=\"/Descarga/G-1.zip\">x</a></td></tr><tr><td>G-2</td><td>En proceso</td></tr></table>";
        assert_eq!(
            buscar_descarga(h, "g-1"),
            Recuperacion::Lista("/Descarga/G-1.zip".into())
        );
        assert_eq!(buscar_descarga(h, "G-2"), Recuperacion::Pendiente);
        assert_eq!(buscar_descarga(h, "G-3"), Recuperacion::NoListada);
    }
}
