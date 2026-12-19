//! SolicitaDescarga{Emitidos,Recibidos,Retenciones} (F1.6, FR-06, FR-11).
use crate::error::SatError;
use crate::sat::auth::truncate;
use crate::sat::client::SatClient;
use crate::sat::endpoints::{Familia, Servicio};
use crate::sat::firma::{FirmaTipo, Firmador};
use crate::sat::xml::{self, escape};
use chrono::NaiveDateTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoSolicitud {
    Emitidos,
    Recibidos,
    Retenciones,
}

impl TipoSolicitud {
    fn op(self) -> &'static str {
        match self {
            Self::Emitidos => "SolicitaDescargaEmitidos",
            Self::Recibidos => "SolicitaDescargaRecibidos",
            Self::Retenciones => "SolicitaDescargaRetenciones",
        }
    }
    pub fn familia(self) -> Familia {
        match self {
            Self::Retenciones => Familia::Retencion,
            _ => Familia::Cfdi,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SolicitudParams {
    pub tipo: TipoSolicitud,
    pub fecha_inicial: NaiveDateTime,
    pub fecha_final: NaiveDateTime,
    /// Solo emitidos/retenciones; por defecto el propio RFC (el original siempre pide SUS emitidos).
    pub rfc_emisor: Option<String>,
    /// Recibidos: RfcReceptor (singular); por defecto el propio RFC.
    pub rfc_receptor: Option<String>,
    pub rfc_receptores: Vec<String>,
    pub rfc_a_cuenta_terceros: Option<String>,
    pub tipo_comprobante: Option<String>,
    pub complemento: Option<String>,
    pub estado_comprobante: Option<String>,
    /// "CFDI" (zip de XML) o "Metadata".
    pub tipo_solicitud: Option<String>,
}

impl SolicitudParams {
    pub fn new(tipo: TipoSolicitud, ini: NaiveDateTime, fin: NaiveDateTime) -> Self {
        Self {
            tipo,
            fecha_inicial: ini,
            fecha_final: fin,
            rfc_emisor: None,
            rfc_receptor: None,
            rfc_receptores: vec![],
            rfc_a_cuenta_terceros: None,
            tipo_comprobante: None,
            complemento: None,
            estado_comprobante: None,
            tipo_solicitud: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RespuestaSolicita {
    /// IdSolicitud en su case ORIGINAL (pitfall #2): guardar tal cual.
    pub id_solicitud: String,
    pub cod_estatus: String,
    pub mensaje: String,
}

pub(crate) fn build_body(rfc: &str, p: &SolicitudParams, firma: &dyn Firmador) -> String {
    let mut attrs = format!(
        "RfcSolicitante=\"{}\" FechaInicial=\"{}\" FechaFinal=\"{}\"",
        escape(rfc),
        p.fecha_inicial.format("%Y-%m-%dT%H:%M:%S"),
        p.fecha_final.format("%Y-%m-%dT%H:%M:%S"),
    );
    let mut add = |k: &str, v: &Option<String>| {
        if let Some(v) = v.as_ref().filter(|v| !v.is_empty()) {
            attrs.push_str(&format!(" {k}=\"{}\"", escape(v)));
        }
    };
    match p.tipo {
        TipoSolicitud::Recibidos => {
            let r = p.rfc_receptor.clone().or_else(|| Some(rfc.to_string()));
            add("RfcReceptor", &r);
        }
        // RfcEmisor solo en emitidos/retenciones.
        _ => {
            let e = p.rfc_emisor.clone().or_else(|| Some(rfc.to_string()));
            add("RfcEmisor", &e);
        }
    }
    add("RfcACuentaTerceros", &p.rfc_a_cuenta_terceros);
    add("TipoComprobante", &p.tipo_comprobante);
    add("Complemento", &p.complemento);
    add("EstadoComprobante", &p.estado_comprobante);
    add("TipoSolicitud", &p.tipo_solicitud);
    let receptores = if p.rfc_receptores.is_empty() || p.tipo == TipoSolicitud::Recibidos {
        String::new()
    } else {
        let items: String = p
            .rfc_receptores
            .iter()
            .map(|r| format!("<des:RfcReceptor>{}</des:RfcReceptor>", escape(r)))
            .collect();
        format!("<des:RfcReceptores>{items}</des:RfcReceptores>")
    };
    let op = p.tipo.op();
    format!(
        "<des:{op}><des:solicitud {attrs}>{receptores}{}</des:solicitud></des:{op}>",
        firma.firma(FirmaTipo::Consultas)
    )
}

impl SatClient {
    pub async fn solicita(&self, p: &SolicitudParams) -> Result<RespuestaSolicita, SatError> {
        let familia = p.tipo.familia();
        let mut retried = false;
        loop {
            let token = self.token(familia).await?;
            let body = build_body(&self.rfc, p, self.firmador.as_ref());
            let action = format!(
                "http://DescargaMasivaTerceros.sat.gob.mx/ISolicitaDescargaService/{}",
                p.tipo.op()
            );
            let (status, text) = self
                .post_soap(&self.url(familia, Servicio::Solicita), &action, Some(&token), &body)
                .await?;
            let els = xml::parse(&text)?;
            let res = xml::find_suffix(&els, "Result")
                .ok_or_else(|| SatError::Protocol(format!("Solicita sin Result (HTTP {status}): {}", truncate(&text))))?;
            let cod = res.attr("CodEstatus").unwrap_or("").to_string();
            if (cod == "300" || status == 401) && !retried {
                retried = true;
                self.invalidar_token(familia).await;
                continue;
            }
            let r = RespuestaSolicita {
                id_solicitud: res.attr("IdSolicitud").unwrap_or("").to_string(),
                cod_estatus: cod.clone(),
                mensaje: res.attr("Mensaje").unwrap_or("").to_string(),
            };
            if cod == "5000" && !r.id_solicitud.is_empty() {
                return Ok(r);
            }
            if cod == "300" {
                return Err(SatError::TokenExpirado);
            }
            return Err(SatError::Rechazo { code: cod, mensaje: r.mensaje });
        }
    }
}
