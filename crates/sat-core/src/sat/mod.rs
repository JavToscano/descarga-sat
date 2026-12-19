//! Protocolo SAT Descarga Masiva (Terceros): auth WRAP, firma esqueleto, solicita, verifica, descarga.
pub mod auth;
pub mod client;
pub mod descarga;
pub mod endpoints;
pub mod firma;
pub mod solicita;
pub mod verifica;
pub mod xml;

pub use client::SatClient;
pub use endpoints::{Endpoints, Familia, Servicio};

pub const NS_DESCARGA: &str = "http://DescargaMasivaTerceros.sat.gob.mx";
