//! Reportes y bitácora (F3.3, F3.4, FR-14, FR-15). Todo se entrega como `Tabla` de texto,
//! reutilizable por la UI y por `satctl report --csv`.
use crate::error::EngineError;
use chrono::NaiveDateTime;
use sqlx::mysql::MySqlPool;
use sqlx::{Column, Row};

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Tabla {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Tabla {
    /// CSV con BOM UTF-8 (Excel lo abre con acentos correctos).
    pub fn to_csv(&self) -> String {
        fn cell(s: &str) -> String {
            if s.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s.to_string()
            }
        }
        let mut out = String::from('\u{feff}');
        for line in std::iter::once(&self.headers).chain(self.rows.iter()) {
            out.push_str(&line.iter().map(|c| cell(c)).collect::<Vec<_>>().join(","));
            out.push_str("\r\n");
        }
        out
    }
}

pub(crate) async fn tabla(
    q: sqlx::query::Query<'_, sqlx::MySql, sqlx::mysql::MySqlArguments>,
    pool: &MySqlPool,
) -> Result<Tabla, EngineError> {
    let rows = q.fetch_all(pool).await?;
    let headers = rows
        .first()
        .map(|r| r.columns().iter().map(|c| c.name().to_string()).collect())
        .unwrap_or_default();
    let mut out = Vec::with_capacity(rows.len());
    for r in &rows {
        let mut line = Vec::with_capacity(r.len());
        for i in 0..r.len() {
            line.push(r.try_get::<Option<String>, _>(i)?.unwrap_or_default());
        }
        out.push(line);
    }
    Ok(Tabla { headers, rows: out })
}

#[derive(Debug, Clone, Default)]
pub struct FiltroSolicitudes {
    pub contribuyente_id: Option<i64>,
    pub estado: Option<i8>,
    pub desde: Option<NaiveDateTime>,
    pub hasta: Option<NaiveDateTime>,
}

/// Solicitudes con conteo de paquetes (total / descargados / importados).
pub async fn solicitudes(pool: &MySqlPool, f: &FiltroSolicitudes) -> Result<Tabla, EngineError> {
    let q = sqlx::query(
        "SELECT CAST(s.id AS CHAR) AS id, s.rfc_solicitante AS rfc, s.s_tipo_tarea AS tipo, \
         CAST(s.fecha_ini AS CHAR) AS fecha_ini, CAST(s.fecha_fin AS CHAR) AS fecha_fin, s.id_sat, \
         CAST(s.i_estado_solicitud AS CHAR) AS estado, s.s_estatus AS estatus, s.s_descarga AS descarga, \
         CAST(s.numero_cfdis AS CHAR) AS numero_cfdis, CAST(COUNT(p.id) AS CHAR) AS paquetes, \
         CAST(COALESCE(SUM(p.b_descarga), 0) AS CHAR) AS descargados, CAST(COALESCE(SUM(p.b_importado), 0) AS CHAR) AS importados \
         FROM solicitudes s LEFT JOIN paquetes p ON p.solicitud_id = s.id \
         WHERE (? IS NULL OR s.contribuyente_id = ?) AND (? IS NULL OR s.i_estado_solicitud = ?) \
         AND (? IS NULL OR s.d_fecha_solicitud >= ?) AND (? IS NULL OR s.d_fecha_solicitud <= ?) \
         GROUP BY s.id ORDER BY s.id",
    )
    .bind(f.contribuyente_id)
    .bind(f.contribuyente_id)
    .bind(f.estado)
    .bind(f.estado)
    .bind(f.desde)
    .bind(f.desde)
    .bind(f.hasta)
    .bind(f.hasta);
    tabla(q, pool).await
}

/// Paquetes de una solicitud, con etiquetas legibles para la bandeja.
pub async fn paquetes(pool: &MySqlPool, solicitud_id: i64) -> Result<Tabla, EngineError> {
    let q = sqlx::query(
        "SELECT CAST(id AS CHAR) AS paquete_id, s_paquete AS paquete, \
         IF(b_descarga = 1, 'Descargado', 'Pendiente') AS estado, CAST(i_num_registros AS CHAR) AS registros, \
         IF(b_importado = 1, 'Sí', 'No') AS importado, s_mensaje AS mensaje FROM paquetes WHERE solicitud_id = ? ORDER BY id",
    )
    .bind(solicitud_id);
    tabla(q, pool).await
}

/// Paquetes descargados que aún no se importan (o que quedaron con error).
pub async fn no_importados(
    pool: &MySqlPool,
    contribuyente_id: Option<i64>,
) -> Result<Tabla, EngineError> {
    let q = sqlx::query(
        "SELECT CAST(p.id AS CHAR) AS paquete_id, s.rfc_solicitante AS rfc, s.id_sat, p.s_paquete AS paquete, \
         p.s_ruta_descarga AS ruta, p.s_mensaje AS mensaje \
         FROM paquetes p JOIN solicitudes s ON s.id = p.solicitud_id \
         WHERE p.b_descarga = 1 AND p.b_importado = 0 AND (? IS NULL OR s.contribuyente_id = ?) ORDER BY p.id",
    )
    .bind(contribuyente_id)
    .bind(contribuyente_id);
    tabla(q, pool).await
}

/// Resumen por contribuyente: solicitudes, paquetes y comprobantes.
pub async fn resumen(pool: &MySqlPool) -> Result<Tabla, EngineError> {
    let q = sqlx::query(
        "SELECT c.rfc, c.nombre, \
         CAST((SELECT COUNT(*) FROM solicitudes s WHERE s.contribuyente_id = c.id) AS CHAR) AS solicitudes, \
         CAST((SELECT COUNT(*) FROM paquetes p JOIN solicitudes s ON s.id = p.solicitud_id WHERE s.contribuyente_id = c.id) AS CHAR) AS paquetes, \
         CAST((SELECT COUNT(*) FROM cfdi x WHERE x.contribuyente_id = c.id) AS CHAR) AS cfdi, \
         CAST((SELECT COUNT(*) FROM cfdi x WHERE x.contribuyente_id = c.id AND x.i_estado_comprobante = 0) AS CHAR) AS cancelados, \
         CAST((SELECT COUNT(*) FROM cfdi x WHERE x.contribuyente_id = c.id AND x.b_descargado = 0) AS CHAR) AS sin_xml, \
         CAST((SELECT COALESCE(SUM(x.d_total), 0) FROM cfdi x WHERE x.contribuyente_id = c.id) AS CHAR) AS total \
         FROM contribuyentes c ORDER BY c.rfc",
    );
    tabla(q, pool).await
}

#[derive(Debug, Clone, Default)]
pub struct FiltroBitacora {
    pub entidad: Option<String>,
    pub desde: Option<NaiveDateTime>,
    pub hasta: Option<NaiveDateTime>,
    pub limite: Option<u32>,
}

/// Visor de `audit_trail` (más reciente primero).
pub async fn bitacora(pool: &MySqlPool, f: &FiltroBitacora) -> Result<Tabla, EngineError> {
    let q = sqlx::query(
        "SELECT CAST(ts AS CHAR) AS ts, nivel, entidad, entidad_id, mensaje FROM audit_trail \
         WHERE (? IS NULL OR entidad = ?) AND (? IS NULL OR ts >= ?) AND (? IS NULL OR ts <= ?) \
         ORDER BY id DESC LIMIT ?",
    )
    .bind(&f.entidad)
    .bind(&f.entidad)
    .bind(f.desde)
    .bind(f.desde)
    .bind(f.hasta)
    .bind(f.hasta)
    .bind(f.limite.unwrap_or(500));
    tabla(q, pool).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_escapes_and_has_bom() {
        let t = Tabla {
            headers: vec!["a".into(), "b".into()],
            rows: vec![
                vec!["x,y".into(), "di\"jo".into()],
                vec!["línea\nnueva".into(), "ñ".into()],
            ],
        };
        let c = t.to_csv();
        assert!(c.starts_with('\u{feff}'));
        assert!(c.contains("\"x,y\",\"di\"\"jo\"\r\n"));
        assert!(c.contains("\"línea\nnueva\",ñ"));
    }
}
