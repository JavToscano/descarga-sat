//! Servidor SOAP mock del SAT Descarga Masiva (F1.10, NFR-09).
//! Un solo host sirve los 4 servicios; estados programables.
pub mod portal;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use wiremock::{matchers::method, Mock, MockServer, Request, Respond, ResponseTemplate};

/// Respuesta programada de Verifica.
#[derive(Debug, Clone)]
pub struct VerificaReply {
    pub estado: i32,
    pub codigo_estado: String,
    pub paquetes: Vec<String>,
    pub numero_cfdis: i32,
}

impl VerificaReply {
    pub fn pendiente() -> Self {
        Self { estado: 2, codigo_estado: "5000".into(), paquetes: vec![], numero_cfdis: 0 }
    }
    pub fn terminada(paquetes: &[&str], n: i32) -> Self {
        Self {
            estado: 3,
            codigo_estado: "5000".into(),
            paquetes: paquetes.iter().map(|s| s.to_string()).collect(),
            numero_cfdis: n,
        }
    }
}

#[derive(Default)]
pub struct MockState {
    counter: u32,
    /// Token vigente (decodificado). Un request con otro token recibe CodEstatus 300.
    pub valid_token: Option<String>,
    /// Guion de Verifica para la PRÓXIMA solicitud creada
    /// (si vacío: pendiente → terminada con "PKG-1").
    pub next_script: Vec<VerificaReply>,
    scripts: HashMap<String, VecDeque<VerificaReply>>,
    /// id_paquete → zip.
    pub paquetes: HashMap<String, Vec<u8>>,
    /// id_paquete → código de fault (5007, 5003...).
    pub descarga_fault: HashMap<String, String>,
    /// Si true, Verifica exige el id EXACTO devuelto por Solicita (mayúsculas → 404).
    pub case_sensitive_verifica: bool,
    /// Operaciones recibidas en orden: "Autentica", "SolicitaDescargaEmitidos", ...
    pub log: Vec<String>,
    /// Último header Authorization visto.
    pub last_auth_header: Option<String>,
}

pub struct MockSat {
    pub server: MockServer,
    pub state: Arc<Mutex<MockState>>,
}

impl MockSat {
    pub async fn start() -> Self {
        let state = Arc::new(Mutex::new(MockState { case_sensitive_verifica: true, ..Default::default() }));
        let server = MockServer::start().await;
        Mock::given(method("POST")).respond_with(Dispatcher(state.clone())).mount(&server).await;
        Self { server, state }
    }
    pub fn base_url(&self) -> String {
        self.server.uri()
    }
    /// Invalida el token vigente (simula expiración de ~5 min).
    pub fn expire_token(&self) {
        self.with(|s| s.valid_token = None);
    }
    pub fn with<R>(&self, f: impl FnOnce(&mut MockState) -> R) -> R {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g)
    }
    pub fn ops(&self) -> Vec<String> {
        self.with(|s| s.log.clone())
    }
}

struct Dispatcher(Arc<Mutex<MockState>>);

fn attr(body: &str, name: &str) -> Option<String> {
    let pat = format!("{name}=\"");
    let i = body.find(&pat)? + pat.len();
    let j = body[i..].find('"')?;
    Some(body[i..i + j].to_string())
}

fn soap(inner: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).insert_header("Content-Type", "text/xml;charset=utf-8").set_body_string(format!(
        "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body>{inner}</s:Body></s:Envelope>"
    ))
}

fn urlenc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

impl Respond for Dispatcher {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        let mut st = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let action = req
            .headers
            .get("soapaction")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .trim_matches('"')
            .to_string();
        let op = action.rsplit('/').next().unwrap_or("").to_string();
        let body = String::from_utf8_lossy(&req.body).into_owned();
        st.log.push(op.clone());
        let auth = req.headers.get("authorization").and_then(|v| v.to_str().ok()).map(str::to_string);
        st.last_auth_header = auth.clone();

        if op == "Autentica" {
            st.counter += 1;
            let tok = format!("tok+{}=", st.counter);
            st.valid_token = Some(tok.clone());
            return soap(&format!(
                "<AutenticaResponse><AutenticaResult>{}</AutenticaResult></AutenticaResponse>",
                urlenc(&tok)
            ));
        }

        let token_ok = match (&st.valid_token, &auth) {
            (Some(t), Some(h)) => h == &format!("WRAP access_token=\"{t}\""),
            _ => false,
        };

        if op.starts_with("SolicitaDescarga") {
            if !token_ok {
                return soap(&format!(
                    "<{op}Response><{op}Result CodEstatus=\"300\" Mensaje=\"Token invalido\"/></{op}Response>"
                ));
            }
            st.counter += 1;
            let id = format!("a1b2C3d4-{:04}-Ef56-7890-abcdef{:06}", st.counter, st.counter);
            let script = if st.next_script.is_empty() {
                vec![VerificaReply::pendiente(), VerificaReply::terminada(&["PKG-1"], 5)]
            } else {
                std::mem::take(&mut st.next_script)
            };
            st.scripts.insert(id.clone(), script.into());
            return soap(&format!(
                "<{op}Response><{op}Result IdSolicitud=\"{id}\" CodEstatus=\"5000\" Mensaje=\"Solicitud Aceptada\"/></{op}Response>"
            ));
        }

        if op == "VerificaSolicitudDescarga" {
            let r = "VerificaSolicitudDescargaResult";
            if !token_ok {
                return soap(&format!(
                    "<VerificaSolicitudDescargaResponse><{r} CodEstatus=\"300\" Mensaje=\"Token invalido\"/></VerificaSolicitudDescargaResponse>"
                ));
            }
            let id = attr(&body, "IdSolicitud").unwrap_or_default();
            let key = if st.case_sensitive_verifica {
                st.scripts.contains_key(&id).then(|| id.clone())
            } else {
                st.scripts.keys().find(|k| k.eq_ignore_ascii_case(&id)).cloned()
            };
            let Some(key) = key else {
                return soap(&format!(
                    "<VerificaSolicitudDescargaResponse><{r} CodEstatus=\"404\" Mensaje=\"No encontrada\"/></VerificaSolicitudDescargaResponse>"
                ));
            };
            let reply = match st.scripts.get_mut(&key) {
                Some(q) if q.len() > 1 => q.pop_front(),
                Some(q) => q.front().cloned(), // el último se repite
                None => None,
            }
            .unwrap_or_else(VerificaReply::pendiente);
            let pk: String = reply.paquetes.iter().map(|p| format!("<IdsPaquetes>{p}</IdsPaquetes>")).collect();
            return soap(&format!(
                "<VerificaSolicitudDescargaResponse><{r} CodEstatus=\"5000\" EstadoSolicitud=\"{}\" CodigoEstadoSolicitud=\"{}\" NumeroCFDIs=\"{}\" Mensaje=\"Solicitud Aceptada\">{pk}</{r}></VerificaSolicitudDescargaResponse>",
                reply.estado, reply.codigo_estado, reply.numero_cfdis
            ));
        }

        if op == "Descargar" {
            if !token_ok {
                return soap("<respuesta CodEstatus=\"300\" Mensaje=\"Token invalido\"/>");
            }
            let id = attr(&body, "IdPaquete").unwrap_or_default();
            if let Some(code) = st.descarga_fault.get(&id) {
                return soap(&format!("<respuesta CodEstatus=\"{code}\" Mensaje=\"fault programado\"/>"));
            }
            return match st.paquetes.get(&id) {
                Some(zip) => soap(&format!(
                    "<respuesta CodEstatus=\"5000\" Mensaje=\"Solicitud Aceptada\"/><RespuestaDescargaMasivaTercerosSalida><Paquete>{}</Paquete></RespuestaDescargaMasivaTercerosSalida>",
                    B64.encode(zip)
                )),
                None => soap("<respuesta CodEstatus=\"5004\" Mensaje=\"Paquete no existe\"/>"),
            };
        }

        ResponseTemplate::new(500).set_body_string("<s:Fault>operación desconocida</s:Fault>")
    }
}
