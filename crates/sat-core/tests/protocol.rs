#![allow(clippy::expect_used)]
//! Flujos completos contra sat-mock (F1.6–F1.8, F1.10).
use chrono::NaiveDate;
use sat_core::crypto::{pfx::build_csd, testutil::gen_csd};
use sat_core::error::SatError;
use sat_core::sat::solicita::{SolicitudParams, TipoSolicitud};
use sat_core::sat::{Endpoints, Familia, SatClient};
use sat_mock::{MockSat, VerificaReply};
use std::time::Duration;

fn client(mock: &MockSat) -> SatClient {
    let t = gen_csd("AAA010101AAA", "pw", 30);
    let csd = build_csd(&t.cer_der, &t.key_der, "pw").expect("csd");
    SatClient::new(&csd.pfx, "pw", &csd.info, Endpoints::Base(mock.base_url())).expect("client")
}

fn params(tipo: TipoSolicitud) -> SolicitudParams {
    let d = |m, day| NaiveDate::from_ymd_opt(2024, m, day).expect("fecha").and_hms_opt(0, 0, 0).expect("hora");
    SolicitudParams::new(tipo, d(1, 1), d(1, 31))
}

#[tokio::test]
async fn ciclo_completo_emitidos() {
    let mock = MockSat::start().await;
    mock.with(|s| {
        s.paquetes.insert("PKG-1".into(), b"PK\x03\x04zipfalso".to_vec());
    });
    let c = client(&mock);

    let sol = c.solicita(&params(TipoSolicitud::Emitidos)).await.expect("solicita");
    assert_eq!(sol.cod_estatus, "5000");
    // case original conservado (mezcla de mayúsculas/minúsculas)
    assert!(sol.id_solicitud.chars().any(|ch| ch.is_lowercase()) && sol.id_solicitud.chars().any(|ch| ch.is_uppercase()));

    // 1er sondeo: pendiente (el id en MAYÚSCULAS da 404 → reintento con case original)
    let v1 = c.verifica(Familia::Cfdi, &sol.id_solicitud).await.expect("verifica 1");
    assert!(!v1.terminada());
    assert_eq!(v1.estado_solicitud, 2);
    let v2 = c.verifica(Familia::Cfdi, &sol.id_solicitud).await.expect("verifica 2");
    assert!(v2.terminada());
    assert_eq!(v2.ids_paquetes, vec!["PKG-1"]);
    assert_eq!(v2.numero_cfdis, 5);

    let zip = c.descargar(Familia::Cfdi, "PKG-1").await.expect("descarga");
    assert_eq!(zip, b"PK\x03\x04zipfalso");

    // El header WRAP usa el token decodificado (pitfall #1)
    let h = mock.with(|s| s.last_auth_header.clone()).expect("header");
    assert!(h.starts_with("WRAP access_token=\"tok+"), "{h}");
    let ops = mock.ops();
    assert_eq!(ops.iter().filter(|o| *o == "Autentica").count(), 1, "token cacheado: {ops:?}");
    // 404→retry: cada verifica = 2 requests
    assert_eq!(ops.iter().filter(|o| *o == "VerificaSolicitudDescarga").count(), 4);
}

#[tokio::test]
async fn verifica_sin_404_si_backend_no_distingue_case() {
    let mock = MockSat::start().await;
    mock.with(|s| s.case_sensitive_verifica = false);
    let c = client(&mock);
    let sol = c.solicita(&params(TipoSolicitud::Recibidos)).await.expect("solicita");
    c.verifica(Familia::Cfdi, &sol.id_solicitud).await.expect("verifica");
    assert_eq!(mock.ops().iter().filter(|o| *o == "VerificaSolicitudDescarga").count(), 1);
}

#[tokio::test]
async fn retenciones_y_ops() {
    let mock = MockSat::start().await;
    let c = client(&mock);
    c.solicita(&params(TipoSolicitud::Retenciones)).await.expect("solicita");
    assert!(mock.ops().contains(&"SolicitaDescargaRetenciones".to_string()));
}

#[tokio::test]
async fn token_expirado_en_descarga_reautentica_y_reintenta() {
    let mock = MockSat::start().await;
    mock.with(|s| {
        s.paquetes.insert("PKG-1".into(), vec![1, 2, 3]);
    });
    let c = client(&mock);
    c.solicita(&params(TipoSolicitud::Emitidos)).await.expect("solicita");
    mock.expire_token(); // el SAT contesta 300
    let zip = c.descargar(Familia::Cfdi, "PKG-1").await.expect("descarga tras re-auth");
    assert_eq!(zip, vec![1, 2, 3]);
    assert_eq!(mock.ops().iter().filter(|o| *o == "Autentica").count(), 2);
}

#[tokio::test]
async fn token_expirado_en_solicita_reautentica() {
    let mock = MockSat::start().await;
    let c = client(&mock);
    c.autentica(Familia::Cfdi).await.expect("auth");
    c.token(Familia::Cfdi).await.expect("cache");
    mock.expire_token();
    c.solicita(&params(TipoSolicitud::Emitidos)).await.expect("solicita");
}

#[tokio::test]
async fn cache_de_token_expira_por_ttl() {
    let mock = MockSat::start().await;
    let c = client(&mock).with_token_ttl(Duration::from_millis(50));
    c.token(Familia::Cfdi).await.expect("t1");
    c.token(Familia::Cfdi).await.expect("t1 cache");
    tokio::time::sleep(Duration::from_millis(80)).await;
    c.token(Familia::Cfdi).await.expect("t2");
    assert_eq!(mock.ops().iter().filter(|o| *o == "Autentica").count(), 2);
}

#[tokio::test]
async fn faults_de_descarga_por_codigo() {
    let mock = MockSat::start().await;
    mock.with(|s| {
        for (id, code) in [("P5007", "5007"), ("P5009", "5009"), ("P5003", "5003"), ("P5001", "5001"), ("P5000", "9999")] {
            s.descarga_fault.insert(id.into(), code.into());
        }
    });
    let c = client(&mock);
    assert!(matches!(c.descargar(Familia::Cfdi, "P5007").await, Err(SatError::PaqueteVencido(_))));
    assert!(matches!(c.descargar(Familia::Cfdi, "P5009").await, Err(SatError::PaqueteVencido(_))));
    assert!(matches!(c.descargar(Familia::Cfdi, "P5003").await, Err(SatError::PaquetePendiente(_))));
    assert!(matches!(c.descargar(Familia::Cfdi, "P5001").await, Err(SatError::PaquetePendiente(_))));
    assert!(matches!(c.descargar(Familia::Cfdi, "P5000").await, Err(SatError::Rechazo { .. })));
}

#[tokio::test]
async fn verifica_batch_multiples_ids() {
    let mock = MockSat::start().await;
    let c = client(&mock);
    let a = c.solicita(&params(TipoSolicitud::Emitidos)).await.expect("a");
    let b = c.solicita(&params(TipoSolicitud::Recibidos)).await.expect("b");
    mock.with(|s| s.next_script = vec![VerificaReply::terminada(&["X"], 1)]);
    let r = c.verifica_batch(Familia::Cfdi, &[a.id_solicitud.clone(), b.id_solicitud.clone()]).await;
    assert_eq!(r.len(), 2);
    assert!(r.iter().all(|(_, v)| v.is_ok()));
}
