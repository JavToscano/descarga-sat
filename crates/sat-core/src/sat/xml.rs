//! Utilidades XML mínimas: parseo plano de elementos y escape.
use crate::error::SatError;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::HashMap;

#[derive(Debug, Default, Clone)]
pub struct El {
    pub name: String, // nombre local, sin prefijo
    pub attrs: HashMap<String, String>,
    pub text: String,
}

impl El {
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }
}

pub fn escape(s: &str) -> String {
    quick_xml::escape::escape(s).into_owned()
}

/// Todos los elementos en orden de documento.
pub fn parse(xml: &str) -> Result<Vec<El>, SatError> {
    let mut r = Reader::from_str(xml);
    let mut out: Vec<El> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let bad = |e: &dyn std::fmt::Display| SatError::Protocol(e.to_string());
    loop {
        match r.read_event().map_err(|e| bad(&e))? {
            ev @ (Event::Start(_) | Event::Empty(_)) => {
                let is_empty = matches!(ev, Event::Empty(_));
                let (Event::Start(e) | Event::Empty(e)) = ev else { continue };
                let mut el = El { name: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(), ..Default::default() };
                for a in e.attributes().flatten() {
                    let k = String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned();
                    let v = a.unescape_value().map_err(|e| bad(&e))?.into_owned();
                    el.attrs.insert(k, v);
                }
                out.push(el);
                if !is_empty {
                    stack.push(out.len() - 1);
                }
            }
            Event::Text(t) => {
                if let Some(&i) = stack.last() {
                    let s = t.unescape().map_err(|e| bad(&e))?;
                    out[i].text.push_str(&s);
                }
            }
            Event::End(_) => {
                stack.pop();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

pub fn find<'a>(els: &'a [El], name: &str) -> Option<&'a El> {
    els.iter().find(|e| e.name == name)
}

pub fn find_suffix<'a>(els: &'a [El], suffix: &str) -> Option<&'a El> {
    els.iter().find(|e| e.name.ends_with(suffix))
}

pub fn texts(els: &[El], name: &str) -> Vec<String> {
    els.iter().filter(|e| e.name == name).map(|e| e.text.trim().to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_attrs_text_and_ignores_prefixes() {
        let x = r#"<s:Envelope xmlns:s="u"><s:Body><R a="1" b="x&amp;y"><IdsPaquetes>A</IdsPaquetes><IdsPaquetes>B</IdsPaquetes></R><Z c="2"/></s:Body></s:Envelope>"#;
        let els = parse(x).expect("parse");
        let r = find(&els, "R").expect("R");
        assert_eq!(r.attr("b"), Some("x&y"));
        assert_eq!(texts(&els, "IdsPaquetes"), vec!["A", "B"]);
        assert_eq!(find(&els, "Z").and_then(|z| z.attr("c")), Some("2"));
    }
}
