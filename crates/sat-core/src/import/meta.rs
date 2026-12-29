//! Importación de paquetes de metadatos (F2.10, FR-12). Formato SAT: texto con
//! delimitador `~`, primera línea de encabezados (Uuid~RfcEmisor~...~Estatus~FechaCancelacion).
use crate::db::Db;
use crate::en_db;
use crate::error::{EngineError, ImportError};
use chrono::{Datelike, NaiveDateTime};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

const BATCH: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetaRow {
    pub uuid: String,
    pub rfc_emisor: Option<String>,
    pub nombre_emisor: Option<String>,
    pub rfc_receptor: Option<String>,
    pub nombre_receptor: Option<String>,
    pub pac: Option<String>,
    pub fecha_emision: Option<NaiveDateTime>,
    pub fecha_certificacion: Option<NaiveDateTime>,
    pub monto: Option<String>,
    pub efecto: Option<String>,
    /// true = vigente (Estatus 1), false = cancelado (0).
    pub vigente: bool,
    pub fecha_cancelacion: Option<NaiveDateTime>,
}

fn fecha(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S",
        "%d/%m/%Y %H:%M:%S",
    ]
    .iter()
    .find_map(|f| NaiveDateTime::parse_from_str(s.get(..19).unwrap_or(s), f).ok())
}

/// Parsea el contenido de un archivo de metadatos. Devuelve filas y errores `(línea, motivo)`.
pub fn parse_meta(text: &str) -> (Vec<MetaRow>, Vec<(usize, String)>) {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines().enumerate();
    let mut rows = vec![];
    let mut errs = vec![];
    let Some((_, header)) = lines.next() else {
        return (rows, errs);
    };
    let idx: HashMap<String, usize> = header
        .split('~')
        .enumerate()
        .map(|(i, h)| (h.trim().to_lowercase(), i))
        .collect();
    if !idx.contains_key("uuid") {
        errs.push((1, "encabezado sin columna Uuid".into()));
        return (rows, errs);
    }
    let columnas = idx.len().max(1);
    // Un nombre con salto de línea parte un registro en dos renglones: si el renglón anterior quedó corto de columnas
    // y este no empieza con un UUID, es su continuación y se pega al anterior.
    let es_uuid = |l: &str| {
        let p = l.split('~').next().unwrap_or("").trim();
        p.len() == 36
            && p.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
    };
    let mut registros: Vec<(usize, String)> = vec![];
    for (n, line) in lines {
        if line.trim().is_empty() {
            continue;
        }
        match registros.last_mut() {
            Some((_, prev)) if !es_uuid(line) && prev.split('~').count() < columnas => {
                prev.push(' ');
                prev.push_str(line.trim());
            }
            _ => registros.push((n, line.to_string())),
        }
    }
    for (n, line) in registros.iter().map(|(n, l)| (*n, l.as_str())) {
        let f: Vec<&str> = line.split('~').collect();
        let get = |k: &str| {
            idx.get(k)
                .and_then(|&i| f.get(i))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
        };
        let Some(uuid) = get("uuid") else {
            errs.push((n + 1, "sin UUID".into()));
            continue;
        };
        let estatus = get("estatus");
        if !matches!(estatus, Some("0") | Some("1")) {
            errs.push((
                n + 1,
                format!(
                    "Estatus inválido: {estatus:?} ({} columnas de {columnas})",
                    f.len()
                ),
            ));
            continue;
        }
        let monto = get("monto").map(str::to_string);
        if monto.as_deref().is_some_and(|m| m.parse::<f64>().is_err()) {
            errs.push((n + 1, format!("Monto inválido: {monto:?}")));
            continue;
        }
        rows.push(MetaRow {
            uuid: uuid.to_uppercase(),
            rfc_emisor: get("rfcemisor").map(str::to_string),
            nombre_emisor: get("nombreemisor").map(str::to_string),
            rfc_receptor: get("rfcreceptor").map(str::to_string),
            nombre_receptor: get("nombrereceptor").map(str::to_string),
            pac: get("rfcpac").map(str::to_string),
            fecha_emision: get("fechaemision").and_then(fecha),
            fecha_certificacion: get("fechacertificacionsat").and_then(fecha),
            monto,
            efecto: get("efectocomprobante").map(|s| s.chars().take(3).collect()),
            vigente: estatus == Some("1"),
            fecha_cancelacion: get("fechacancelacion").and_then(fecha),
        });
    }
    (rows, errs)
}

/// Lee los .txt/.csv del zip (bloqueante).
/// Filas leídas, errores `(archivo:línea, motivo)` y número de archivos.
pub type LecturaMeta = (Vec<MetaRow>, Vec<(String, String)>, usize);

pub fn leer_zip_meta(path: &Path) -> Result<LecturaMeta, ImportError> {
    let mut ar = zip::ZipArchive::new(std::fs::File::open(path)?)
        .map_err(|e| ImportError::Zip(e.to_string()))?;
    let (mut rows, mut errs, mut files) = (vec![], vec![], 0);
    for i in 0..ar.len() {
        let mut f = ar
            .by_index(i)
            .map_err(|e| ImportError::Zip(e.to_string()))?;
        let name = f.name().to_string();
        let l = name.to_lowercase();
        if f.is_dir() || !(l.ends_with(".txt") || l.ends_with(".csv")) {
            continue;
        }
        files += 1;
        let mut bytes = Vec::new();
        f.read_to_end(&mut bytes)?;
        let (r, e) = parse_meta(&String::from_utf8_lossy(&bytes));
        rows.extend(r);
        errs.extend(e.into_iter().map(|(n, m)| (format!("{name}:{n}"), m)));
    }
    Ok((rows, errs, files))
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MetaReport {
    pub archivos: usize,
    pub importados: usize,
    pub cancelados: usize,
    pub errores: Vec<(String, String)>,
}

/// Escribe `metadatos` (idempotente por solicitud+uuid) y actualiza/crea `cfdi`:
/// los comprobantes nuevos entran con `b_descargado = 0`; los existentes solo cambian estatus.
pub async fn importar_meta(
    db: &Db,
    path: &Path,
    solicitud_id: i64,
    contribuyente_id: Option<i64>,
) -> Result<MetaReport, EngineError> {
    let p = path.to_path_buf();
    let (rows, errores, archivos) = tokio::task::spawn_blocking(move || leer_zip_meta(&p))
        .await
        .map_err(|e| EngineError::Invalid(e.to_string()))??;
    let ruta = path.to_string_lossy().into_owned();
    let cola_cfdi = db.al_duplicar(
        "uuid",
        &[
            "s_estatus_cancelacion",
            "i_estado_comprobante",
            "d_fecha_cancelacion",
        ],
    );
    let cola_meta = db.al_duplicar(
        "solicitud_id, uuid",
        &["anio", "mes", "ruta_descarga", "importado"],
    );
    for chunk in rows.chunks(BATCH) {
        let ph = vec!["(?,?,?,?,?,?,?,?,?,?,?,?,?,?,0)"; chunk.len()].join(",");
        let sql = format!(
            "INSERT INTO cfdi (uuid, s_rfc_emisor, s_nombre_emisor, s_rfc_receptor, s_nombre_receptor, s_pac, d_fecha_emision, \
             d_fecha_certificacion, d_total, s_tipo_comprobante, s_estatus_cancelacion, i_estado_comprobante, d_fecha_cancelacion, \
             contribuyente_id, b_descargado) VALUES {ph} {cola_cfdi}"
        );
        en_db!(db, |p| {
            let mut q = sqlx::query(&sql);
            for r in chunk {
                q = q
                    .bind(&r.uuid)
                    .bind(&r.rfc_emisor)
                    .bind(&r.nombre_emisor)
                    .bind(&r.rfc_receptor)
                    .bind(&r.nombre_receptor)
                    .bind(&r.pac)
                    .bind(r.fecha_emision)
                    .bind(r.fecha_certificacion)
                    .bind(&r.monto)
                    .bind(&r.efecto)
                    .bind(if r.vigente { "Vigente" } else { "Cancelado" })
                    .bind(i8::from(r.vigente))
                    .bind(r.fecha_cancelacion)
                    .bind(contribuyente_id);
            }
            q.execute(p).await?;
        });

        let ph = vec!["(?,?,?,?,1,?,1)"; chunk.len()].join(",");
        let sql = format!(
            "INSERT INTO metadatos (solicitud_id, uuid, anio, mes, cantidad, ruta_descarga, importado) VALUES {ph} {cola_meta}"
        );
        en_db!(db, |p| {
            let mut q = sqlx::query(&sql);
            for r in chunk {
                let (y, m) = r
                    .fecha_emision
                    .map(|d| (d.year() as i16, d.month() as i8))
                    .unwrap_or((0, 0));
                q = q
                    .bind(solicitud_id)
                    .bind(&r.uuid)
                    .bind(y)
                    .bind(m)
                    .bind(&ruta);
            }
            q.execute(p).await?;
        });
    }
    Ok(MetaReport {
        archivos,
        importados: rows.len(),
        cancelados: rows.iter().filter(|r| !r.vigente).count(),
        errores,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\u{feff}Uuid~RfcEmisor~NombreEmisor~RfcReceptor~NombreReceptor~RfcPac~FechaEmision~FechaCertificacionSat~Monto~EfectoComprobante~Estatus~FechaCancelacion\r\n\
5f1a8c9e-0000-4000-8000-000000000001~AAA010101AAA~EMISOR~BBB010101BBB~RECEPTOR~SPR190613I52~2024-01-05 10:30:00~2024-01-05 10:31:02~1160.00~I~1~\r\n\
5f1a8c9e-0000-4000-8000-000000000002~AAA010101AAA~EMISOR~BBB010101BBB~RECEPTOR~SPR190613I52~2024-02-05 10:30:00~2024-02-05 10:31:02~50.5~E~0~2024-02-10 08:00:00\r\n\
\r\n\
malo~~~~~~~~x~I~1~\r\n\
5f1a8c9e-0000-4000-8000-000000000003~A~B~C~D~E~2024-01-01 00:00:00~2024-01-01 00:00:00~1~I~9~\r\n";

    #[test]
    fn parses_header_bom_crlf_and_reports_bad_lines() {
        let (rows, errs) = parse_meta(SAMPLE);
        assert_eq!(rows.len(), 2);
        assert!(rows[0].vigente && rows[0].fecha_cancelacion.is_none());
        assert!(!rows[1].vigente && rows[1].fecha_cancelacion.is_some());
        assert_eq!(rows[0].uuid, "5F1A8C9E-0000-4000-8000-000000000001");
        assert_eq!(rows[1].efecto.as_deref(), Some("E"));
        assert_eq!(errs.len(), 2, "{errs:?}");
        assert_eq!(errs[0].0, 5);
    }

    #[test]
    fn un_nombre_con_salto_de_linea_no_parte_el_registro() {
        let t = "Uuid~RfcEmisor~NombreEmisor~RfcReceptor~NombreReceptor~RfcPac~FechaEmision~FechaCertificacionSat~Monto~EfectoComprobante~Estatus~FechaCancelacion\n\
5f1a8c9e-0000-4000-8000-000000000001~AAA010101AAA~EMISOR PARTIDO\nEN DOS~BBB010101BBB~RECEPTOR~SPR190613I52~2024-01-05 10:30:00~2024-01-05 10:31:02~1160.00~I~0~2024-01-09 08:00:00\n\
5f1a8c9e-0000-4000-8000-000000000002~AAA010101AAA~EMISOR~BBB010101BBB~RECEPTOR~SPR190613I52~2024-02-05 10:30:00~2024-02-05 10:31:02~50.5~E~1~\n";
        let (rows, errs) = parse_meta(t);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(rows.len(), 2);
        assert!(!rows[0].vigente);
        assert_eq!(rows[0].uuid, "5F1A8C9E-0000-4000-8000-000000000001");
    }

    #[test]
    fn header_without_uuid_is_error() {
        let (rows, errs) = parse_meta("Foo~Bar\n1~2\n");
        assert!(rows.is_empty() && errs.len() == 1);
    }
}
