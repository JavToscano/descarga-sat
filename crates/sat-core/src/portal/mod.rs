//! Canal alterno: portal CFDI del SAT con RFC + CIEC (docs/04-canal-ciec.md).
pub mod client;
pub mod html;
pub mod rango;
pub mod sync;

pub use client::{
    CaptchaResolver, PortalClient, PortalError, PortalUrls, ResultadoConsulta, TipoPortal,
};
