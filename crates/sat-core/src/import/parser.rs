//! Parser de CFDI 3.3/4.0 y Retenciones 1.0/2.0 (solo los campos del repositorio).
use crate::error::ImportError;
use chrono::NaiveDateTime;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CfdiRow {
    pub uuid: String,
    pub folio: Option<String>,
    pub rfc_emisor: Option<String>,
    pub nombre_emisor: Option<String>,
    pub rfc_receptor: Option<String>,
    pub nombre_receptor: Option<String>,
    pub pac: Option<String>,
    pub fecha_emision: Option<NaiveDateTime>,
    pub fecha_certificacion: Option<NaiveDateTime>,
    /// Texto decimal tal cual viene en el XML.
    pub total: Option<String>,
    /// I/E/T/N/P/R de CFDI; "RET" para retenciones.
    pub tipo_comprobante: Option<String>,
}

fn attr(e: &BytesStart<'_>, names: &[&str]) -> Option<String> {
    for a in e.attributes().flatten() {
        let k = a.key.local_name();
        if names.iter().any(|n| k.as_ref() == n.as_bytes()) {
            return a
                .unescape_value()
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty());
        }
    }
    None
}

fn dt(s: Option<String>) -> Option<NaiveDateTime> {
    let s = s?;
    // Fecha viene "yyyy-MM-ddTHH:mm:ss"; tolera fracciones o zona.
    NaiveDateTime::parse_from_str(s.get(..19)?, "%Y-%m-%dT%H:%M:%S").ok()
}

pub fn parse_cfdi(xml: &[u8]) -> Result<CfdiRow, ImportError> {
    let mut r = Reader::from_reader(xml);
    let mut row = CfdiRow::default();
    let (mut uuid, mut root_seen) = (None, false);
    let mut buf = Vec::new();
    loop {
        match r
            .read_event_into(&mut buf)
            .map_err(|e| ImportError::Xml(e.to_string()))?
        {
            Event::Start(e) | Event::Empty(e) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                match name.as_str() {
                    // Solo el elemento raíz: `cfdi:Retenciones` (dentro de Impuestos) y otros anidados
                    // se llaman igual que los de otros documentos y no deben pisar los datos del raíz.
                    "Comprobante" if !root_seen => {
                        root_seen = true;
                        row.folio = attr(&e, &["Folio"]);
                        row.fecha_emision = dt(attr(&e, &["Fecha"]));
                        row.total = attr(&e, &["Total"]);
                        row.tipo_comprobante =
                            attr(&e, &["TipoDeComprobante", "tipoDeComprobante"]);
                    }
                    "Retenciones" if !root_seen => {
                        root_seen = true;
                        row.folio = attr(&e, &["FolioInt"]);
                        row.fecha_emision = dt(attr(&e, &["FechaExp"]));
                        row.tipo_comprobante = Some("RET".into());
                    }
                    // El primero es el del comprobante; los complementos (p. ej. nomina12:Emisor) traen otro sin RFC.
                    "Emisor" if row.rfc_emisor.is_none() => {
                        row.rfc_emisor = attr(&e, &["Rfc", "RfcE", "RFCEmisor"]);
                        row.nombre_emisor = attr(&e, &["Nombre", "NomDenRazSocE"]);
                    }
                    // CFDI: Receptor; Retenciones: Nacional/Extranjero dentro de Receptor.
                    "Receptor" if row.rfc_receptor.is_none() => {
                        row.rfc_receptor = attr(&e, &["Rfc"]);
                        row.nombre_receptor = attr(&e, &["Nombre"]);
                    }
                    "Nacional" | "Extranjero" => {
                        row.rfc_receptor = row.rfc_receptor.take().or(attr(&e, &["RfcRecep"]));
                        row.nombre_receptor =
                            row.nombre_receptor.take().or(attr(&e, &["NomDenRazSocR"]));
                    }
                    "Totales" => {
                        row.total = row.total.take().or(attr(&e, &["montoTotOperacion"]));
                    }
                    "TimbreFiscalDigital" => {
                        uuid = attr(&e, &["UUID"]);
                        row.fecha_certificacion = dt(attr(&e, &["FechaTimbrado"]));
                        row.pac = attr(&e, &["RfcProvCertif"]);
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    if !root_seen {
        return Err(ImportError::Xml("no es un CFDI ni una retención".into()));
    }
    row.uuid = uuid
        .ok_or_else(|| ImportError::Xml("sin TimbreFiscalDigital/UUID".into()))?
        .to_uppercase();
    if let Some(t) = &row.total {
        if t.parse::<f64>().is_err() {
            return Err(ImportError::Xml(format!("Total inválido: {t}")));
        }
    }
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const CFDI40: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<cfdi:Comprobante xmlns:cfdi="http://www.sat.gob.mx/cfd/4" xmlns:tfd="http://www.sat.gob.mx/TimbreFiscalDigital" Version="4.0" Folio="A-12" Fecha="2024-01-05T10:30:00" Total="1160.00" TipoDeComprobante="I">
 <cfdi:Emisor Rfc="AAA010101AAA" Nombre="EMISOR &amp; CIA" RegimenFiscal="601"/>
 <cfdi:Receptor Rfc="BBB010101BBB" Nombre="RECEPTOR SA"/>
 <cfdi:Complemento><tfd:TimbreFiscalDigital UUID="5f1a8c9e-0000-4000-8000-000000000001" FechaTimbrado="2024-01-05T10:31:02" RfcProvCertif="SPR190613I52"/></cfdi:Complemento>
</cfdi:Comprobante>"#;

    /// Regresión: CFDI real con retenciones en Impuestos y complemento de nómina. Antes el `Retenciones`
    /// anidado lo volvía «RET» sin fecha ni folio, y el `Emisor`/`Receptor` de nómina borraba los RFC.
    #[test]
    fn elementos_anidados_no_pisan_al_raiz() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<cfdi:Comprobante xmlns:cfdi="http://www.sat.gob.mx/cfd/4" xmlns:nomina12="http://www.sat.gob.mx/nomina12" xmlns:tfd="http://www.sat.gob.mx/TimbreFiscalDigital" Version="4.0" Folio="20421" Fecha="2026-11-01T04:15:52" Total="1248.39" TipoDeComprobante="N">
 <cfdi:Emisor Rfc="ADB040402I31" Nombre="AGUILAS" RegimenFiscal="601"/>
 <cfdi:Receptor Rfc="FMO8304236C5" Nombre="FORD"/>
 <cfdi:Impuestos><cfdi:Retenciones><cfdi:Retencion Impuesto="001" Importe="10.00"/></cfdi:Retenciones></cfdi:Impuestos>
 <cfdi:Complemento>
  <nomina12:Nomina><nomina12:Emisor RegistroPatronal="X1"/><nomina12:Receptor Curp="C" NumEmpleado="1"/></nomina12:Nomina>
  <tfd:TimbreFiscalDigital UUID="843449a4-676a-471f-9b1d-82b79aa1742f" FechaTimbrado="2026-11-01T06:15:54" RfcProvCertif="ICA050422AA6"/>
 </cfdi:Complemento>
</cfdi:Comprobante>"#;
        let r = parse_cfdi(xml.as_bytes()).unwrap();
        assert_eq!(r.tipo_comprobante.as_deref(), Some("N"));
        assert_eq!(r.folio.as_deref(), Some("20421"));
        assert_eq!(
            r.fecha_emision.map(|d| d.to_string()).as_deref(),
            Some("2026-11-01 04:15:52")
        );
        assert_eq!(r.rfc_emisor.as_deref(), Some("ADB040402I31"));
        assert_eq!(r.nombre_emisor.as_deref(), Some("AGUILAS"));
        assert_eq!(r.rfc_receptor.as_deref(), Some("FMO8304236C5"));
        assert_eq!(r.total.as_deref(), Some("1248.39"));
    }

    #[test]
    fn cfdi40() {
        let r = parse_cfdi(CFDI40.as_bytes()).unwrap();
        assert_eq!(r.uuid, "5F1A8C9E-0000-4000-8000-000000000001");
        assert_eq!(r.nombre_emisor.as_deref(), Some("EMISOR & CIA"));
        assert_eq!(r.rfc_receptor.as_deref(), Some("BBB010101BBB"));
        assert_eq!(r.total.as_deref(), Some("1160.00"));
        assert_eq!(r.tipo_comprobante.as_deref(), Some("I"));
        assert_eq!(r.pac.as_deref(), Some("SPR190613I52"));
        assert_eq!(r.folio.as_deref(), Some("A-12"));
        assert!(r.fecha_certificacion.is_some() && r.fecha_emision.is_some());
    }

    #[test]
    fn retenciones() {
        let x = r#"<retenciones:Retenciones xmlns:retenciones="http://www.sat.gob.mx/esquemas/retencionpago/2" FolioInt="R1" FechaExp="2024-02-01T09:00:00-06:00">
 <retenciones:Emisor RfcE="AAA010101AAA" NomDenRazSocE="EMI"/>
 <retenciones:Receptor><retenciones:Nacional RfcRecep="BBB010101BBB" NomDenRazSocR="REC"/></retenciones:Receptor>
 <retenciones:Totales montoTotOperacion="500"/>
 <retenciones:Complemento><tfd:TimbreFiscalDigital xmlns:tfd="x" UUID="aaaaaaaa-0000-4000-8000-000000000002" FechaTimbrado="2024-02-01T09:01:00"/></retenciones:Complemento>
</retenciones:Retenciones>"#;
        let r = parse_cfdi(x.as_bytes()).unwrap();
        assert_eq!(r.tipo_comprobante.as_deref(), Some("RET"));
        assert_eq!(r.rfc_receptor.as_deref(), Some("BBB010101BBB"));
        assert_eq!(r.total.as_deref(), Some("500"));
        assert_eq!(r.rfc_emisor.as_deref(), Some("AAA010101AAA"));
    }

    #[test]
    fn errors() {
        assert!(parse_cfdi(b"<a/>").is_err());
        assert!(parse_cfdi(b"<cfdi:Comprobante xmlns:cfdi='x' Total='1'/>").is_err()); // sin UUID
        assert!(parse_cfdi(b"<cfdi:Comprobante xmlns:cfdi='x' Total='abc'><T UUID='u'/></cfdi:Comprobante>").is_err()
            || parse_cfdi(b"<cfdi:Comprobante xmlns:cfdi='x' Total='abc'><TimbreFiscalDigital UUID='u'/></cfdi:Comprobante>").is_err());
        assert!(parse_cfdi(b"<cfdi:Comprobante><x></cfdi:Comprobante>").is_err());
    }
}
