//! Tabla de endpoints por `Familia × Servicio` (F1.3, design §3.1).

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Familia {
    Cfdi,
    Retencion,
    /// Metadatos: hosts CFDI hasta confirmar U-1.
    Meta,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Servicio {
    Autenticacion,
    Solicita,
    Verifica,
    Descarga,
}

#[derive(Debug, Clone)]
pub enum Endpoints {
    /// Hosts reales del SAT.
    Sat,
    /// Un único host base (sat-mock / pruebas): `http://127.0.0.1:port`.
    Base(String),
}

impl Endpoints {
    pub fn url(&self, familia: Familia, servicio: Servicio) -> String {
        let path = match servicio {
            Servicio::Autenticacion => "/Autenticacion/Autenticacion.svc",
            Servicio::Solicita => "/SolicitaDescargaService.svc",
            Servicio::Verifica => "/VerificaSolicitudDescargaService.svc",
            Servicio::Descarga => "/DescargaMasivaService.svc",
        };
        match self {
            Endpoints::Base(b) => format!("{}{path}", b.trim_end_matches('/')),
            Endpoints::Sat => {
                let prefix = match familia {
                    Familia::Cfdi | Familia::Meta => "cfdidescargamasiva",
                    Familia::Retencion => "retendescargamasiva",
                };
                // La descarga vive en otro host: sin "solicitud" (pitfall #6).
                let host = match servicio {
                    Servicio::Descarga => format!("{prefix}.clouda.sat.gob.mx"),
                    _ => format!("{prefix}solicitud.clouda.sat.gob.mx"),
                };
                format!("https://{host}{path}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_hosts_match_flujo_table() {
        let e = Endpoints::Sat;
        assert_eq!(
            e.url(Familia::Cfdi, Servicio::Autenticacion),
            "https://cfdidescargamasivasolicitud.clouda.sat.gob.mx/Autenticacion/Autenticacion.svc"
        );
        assert_eq!(
            e.url(Familia::Cfdi, Servicio::Descarga),
            "https://cfdidescargamasiva.clouda.sat.gob.mx/DescargaMasivaService.svc"
        );
        assert_eq!(
            e.url(Familia::Retencion, Servicio::Verifica),
            "https://retendescargamasivasolicitud.clouda.sat.gob.mx/VerificaSolicitudDescargaService.svc"
        );
        assert_eq!(
            e.url(Familia::Retencion, Servicio::Descarga),
            "https://retendescargamasiva.clouda.sat.gob.mx/DescargaMasivaService.svc"
        );
    }

    #[test]
    fn base_override() {
        let e = Endpoints::Base("http://127.0.0.1:9/".into());
        assert_eq!(e.url(Familia::Meta, Servicio::Solicita), "http://127.0.0.1:9/SolicitaDescargaService.svc");
    }
}
