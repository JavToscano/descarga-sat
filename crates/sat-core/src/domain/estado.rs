//! Máquina de estados (F1.9). Vocabulario del original (ConsultaWs/PaqueteWs).
//!
//! ```text
//! SOLICITUD (iEstadoSolicitud)         PAQUETE/DESCARGA (iEstatusDescarga)
//!   1|2 pendiente ─Verifica ok─► 3      1 pendiente
//!   3   listo-descargar                 2 paquetes registrados
//!   6   expirada ─re-solicita─► 1       3 descargada completa
//! cerrada = sEstatus "Terminada" + sDescarga "Importada"
//! ```

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstadoSolicitud {
    /// Código 1 o 2 (el original no los distingue).
    Pendiente(u8),
    ListoDescargar,
    Expirada,
}

impl EstadoSolicitud {
    pub fn from_code(c: i32) -> Option<Self> {
        match c {
            1 => Some(Self::Pendiente(1)),
            2 => Some(Self::Pendiente(2)),
            3 => Some(Self::ListoDescargar),
            6 => Some(Self::Expirada),
            _ => None,
        }
    }
    pub fn to_code(self) -> i32 {
        match self {
            Self::Pendiente(n) => i32::from(n),
            Self::ListoDescargar => 3,
            Self::Expirada => 6,
        }
    }
    pub fn can_transition_to(self, to: Self) -> bool {
        use EstadoSolicitud::*;
        matches!(
            (self, to),
            (Pendiente(1), Pendiente(2))
                | (Pendiente(_), ListoDescargar)
                | (Pendiente(_), Expirada)
                | (ListoDescargar, Expirada)
                | (Expirada, Pendiente(1))
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstatusDescarga {
    Pendiente,
    PaquetesRegistrados,
    Descargada,
}

impl EstatusDescarga {
    pub fn from_code(c: i32) -> Option<Self> {
        match c {
            1 => Some(Self::Pendiente),
            2 => Some(Self::PaquetesRegistrados),
            3 => Some(Self::Descargada),
            _ => None,
        }
    }
    pub fn to_code(self) -> i32 {
        match self {
            Self::Pendiente => 1,
            Self::PaquetesRegistrados => 2,
            Self::Descargada => 3,
        }
    }
    pub fn can_transition_to(self, to: Self) -> bool {
        use EstatusDescarga::*;
        matches!(
            (self, to),
            (Pendiente, PaquetesRegistrados) | (PaquetesRegistrados, Descargada) | (Descargada, Pendiente)
        ) || (self == PaquetesRegistrados && to == Pendiente) // 5007: paquete vencido → re-solicitar
    }
}

/// sDescarga + sEstatus: ¿la petición está cerrada?
pub fn esta_cerrada(s_estatus: &str, s_descarga: &str) -> bool {
    s_estatus == "Terminada" && s_descarga == "Importada"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_codes() {
        for c in [1, 2, 3, 6] {
            assert_eq!(EstadoSolicitud::from_code(c).map(EstadoSolicitud::to_code), Some(c));
        }
        for c in [1, 2, 3] {
            assert_eq!(EstatusDescarga::from_code(c).map(EstatusDescarga::to_code), Some(c));
        }
        assert!(EstadoSolicitud::from_code(4).is_none());
        assert!(EstatusDescarga::from_code(0).is_none());
    }

    #[test]
    fn solicitud_transitions_exhaustive() {
        use EstadoSolicitud::*;
        let all = [Pendiente(1), Pendiente(2), ListoDescargar, Expirada];
        let allowed = [
            (Pendiente(1), Pendiente(2)),
            (Pendiente(1), ListoDescargar),
            (Pendiente(2), ListoDescargar),
            (Pendiente(1), Expirada),
            (Pendiente(2), Expirada),
            (ListoDescargar, Expirada),
            (Expirada, Pendiente(1)),
        ];
        for a in all {
            for b in all {
                assert_eq!(a.can_transition_to(b), allowed.contains(&(a, b)), "{a:?}->{b:?}");
            }
        }
    }

    #[test]
    fn descarga_transitions() {
        use EstatusDescarga::*;
        assert!(Pendiente.can_transition_to(PaquetesRegistrados));
        assert!(PaquetesRegistrados.can_transition_to(Descargada));
        assert!(PaquetesRegistrados.can_transition_to(Pendiente));
        assert!(!Pendiente.can_transition_to(Descargada));
        assert!(!Descargada.can_transition_to(PaquetesRegistrados));
    }

    #[test]
    fn cerrada() {
        assert!(esta_cerrada("Terminada", "Importada"));
        assert!(!esta_cerrada("Terminada", "Pendiente"));
    }
}
