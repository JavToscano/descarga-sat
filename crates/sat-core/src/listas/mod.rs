//! Listados públicos del SAT (datos abiertos): 69-B (EFOS), 69-B Bis y no localizados (F4.4, FR-19).
//! Sustituye a los servicios privados de dSoft. Los archivos vienen por **RFC** (no por UUID); el cruce
//! es contra `cfdi.s_rfc_emisor`. Orientativo: no sustituye la consulta oficial ni es asesoría fiscal.
use crate::db::Db;
use crate::en_db;
use crate::error::EngineError;
use crate::reportes::{tabla, Tabla};
use chrono::{NaiveDate, Utc};
use sha2::{Digest, Sha256};

const BASE: &str =
    "https://wu1agsprosta001.blob.core.windows.net/agsc-publicaciones/Datos_abiertos";
const BATCH: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lista {
    Art69B,
    Art69BBis,
    NoLocalizados,
}

impl Lista {
    pub const TODAS: [Lista; 3] = [Lista::Art69B, Lista::Art69BBis, Lista::NoLocalizados];

    pub fn codigo(self) -> &'static str {
        match self {
            Lista::Art69B => "69B",
            Lista::Art69BBis => "69B_BIS",
            Lista::NoLocalizados => "NO_LOCALIZADOS",
        }
    }

    pub fn desde_codigo(s: &str) -> Option<Lista> {
        match s.to_ascii_lowercase().as_str() {
            "69b" => Some(Lista::Art69B),
            "69bis" | "69b_bis" => Some(Lista::Art69BBis),
            "noloc" | "no_localizados" => Some(Lista::NoLocalizados),
            _ => None,
        }
    }

    pub fn url_oficial(self) -> String {
        match self {
            Lista::Art69B => format!("{BASE}/Documents_AGAFF/Listado_completo_69-B.csv"),
            Lista::Art69BBis => format!("{BASE}/Documents_AGGC/Listado_69_B_Bis_Completo.csv"),
            Lista::NoLocalizados => format!("{BASE}/Documents_AGR/No_localizados.csv"),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ListaError {
    #[error("descarga: {0}")]
    Http(#[from] reqwest::Error),
    #[error("el archivo no tiene el formato esperado: {0}")]
    Formato(String),
    #[error(transparent)]
    Db(#[from] EngineError),
    #[error("sql: {0}")]
    Sql(#[from] sqlx::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entrada {
    pub rfc: String,
    pub nombre: String,
    pub situacion: String,
    pub f_publicacion: Option<NaiveDate>,
    pub f_desvirtuado: Option<NaiveDate>,
    pub f_definitivo: Option<NaiveDate>,
    pub f_sentencia: Option<NaiveDate>,
    /// 1..n por RFC, en orden de primera publicación.
    pub episodio: u16,
    /// El episodio más reciente de ese RFC (el que cuenta hoy).
    pub vigente: bool,
}

#[derive(Debug, Default)]
pub struct Parseado {
    pub entradas: Vec<Entrada>,
    pub fecha_corte: Option<String>,
    /// Filas descartadas `(fila, motivo)`.
    pub descartadas: Vec<(usize, String)>,
}

/// UTF-8 si es válido; si no, Latin-1 (lo que publica el SAT hoy).
pub fn decodificar(bytes: &[u8]) -> String {
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

fn fecha(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%d/%m/%Y").ok()
}

fn rfc_valido(s: &str) -> bool {
    (12..=13).contains(&s.chars().count()) && s.chars().all(|c| c.is_alphanumeric() || c == '&')
}

/// Parsea cualquiera de los tres archivos. Localiza el encabezado por nombre de columna (hay filas
/// informativas antes) y tolera filas con distinto número de columnas.
pub fn parsear(texto: &str) -> Result<Parseado, ListaError> {
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(texto.as_bytes());
    let mut out = Parseado::default();
    let mut cols: Option<Columnas> = None;
    for (i, rec) in rdr.records().enumerate() {
        let Ok(rec) = rec else {
            out.descartadas.push((i + 1, "fila ilegible".into()));
            continue;
        };
        let celdas: Vec<String> = rec.iter().map(|c| c.trim().to_string()).collect();
        if cols.is_none() {
            if out.fecha_corte.is_none() {
                if let Some(c) = celdas
                    .first()
                    .filter(|c| c.to_lowercase().starts_with("información actualizada"))
                {
                    out.fecha_corte = c.split([';', ',']).next().map(|s| s.trim().to_string());
                }
            }
            cols = Columnas::desde_encabezado(&celdas);
            continue;
        }
        let Some(c) = &cols else { continue };
        let get = |k: Option<usize>| {
            k.and_then(|k| celdas.get(k))
                .map(String::as_str)
                .unwrap_or_default()
        };
        let rfc = get(Some(c.rfc)).to_uppercase();
        if rfc.is_empty() {
            continue;
        }
        if !rfc_valido(&rfc) {
            out.descartadas
                .push((i + 1, format!("RFC inválido: {rfc}")));
            continue;
        }
        let (presunto, desv, defin, sent) = (
            fecha(get(c.presunto)),
            fecha(get(c.desvirtuado)),
            fecha(get(c.definitivo)),
            fecha(get(c.sentencia)),
        );
        out.entradas.push(Entrada {
            rfc,
            nombre: get(c.nombre).to_string(),
            situacion: get(c.situacion).to_string(),
            f_publicacion: presunto.or(fecha(get(c.primera))).or(defin),
            f_desvirtuado: desv,
            f_definitivo: defin,
            f_sentencia: sent,
            episodio: 1,
            vigente: true,
        });
    }
    asignar_episodios(&mut out.entradas);
    if cols.is_none() {
        return Err(ListaError::Formato(
            "no se encontró la fila de encabezado con la columna RFC".into(),
        ));
    }
    Ok(out)
}

/// Numera los episodios de cada RFC por fecha de publicación (empate: el que aparece después en el
/// archivo) y marca como vigente el más reciente. No reordena `entradas`.
pub fn asignar_episodios(entradas: &mut [Entrada]) {
    let mut por_rfc: std::collections::HashMap<String, Vec<usize>> =
        std::collections::HashMap::new();
    for (i, e) in entradas.iter().enumerate() {
        por_rfc.entry(e.rfc.clone()).or_default().push(i);
    }
    for idx in por_rfc.values_mut() {
        idx.sort_by_key(|&i| (entradas[i].f_publicacion, i));
        let n = idx.len();
        for (k, &i) in idx.iter().enumerate() {
            entradas[i].episodio = (k + 1) as u16;
            entradas[i].vigente = k + 1 == n;
        }
    }
}

struct Columnas {
    rfc: usize,
    nombre: Option<usize>,
    situacion: Option<usize>,
    primera: Option<usize>,
    presunto: Option<usize>,
    desvirtuado: Option<usize>,
    definitivo: Option<usize>,
    sentencia: Option<usize>,
}

impl Columnas {
    fn desde_encabezado(h: &[String]) -> Option<Self> {
        let l: Vec<String> = h.iter().map(|c| c.to_lowercase()).collect();
        let rfc = l.iter().position(|c| c == "rfc")?;
        let pub_sat = |palabra: &str| {
            l.iter().position(|c| {
                c.starts_with("publicaci") && c.contains("sat") && c.contains(palabra)
            })
        };
        Some(Self {
            rfc,
            nombre: l
                .iter()
                .position(|c| c.starts_with("nombre") || c.starts_with("raz")),
            situacion: l
                .iter()
                .position(|c| c.starts_with("situaci") || c == "supuesto"),
            primera: l.iter().position(|c| c.contains("primera publicaci")),
            presunto: pub_sat("presunt"),
            desvirtuado: pub_sat("desvirtu"),
            definitivo: pub_sat("definitiv"),
            sentencia: pub_sat("sentencia"),
        })
    }
}

/// Descarga un archivo (el SAT lo sirve desde un blob público).
pub async fn descargar(url: &str) -> Result<Vec<u8>, ListaError> {
    let c = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 descarga-sat")
        .timeout(std::time::Duration::from_secs(180))
        .build()?;
    let b = c.get(url).send().await?.error_for_status()?.bytes().await?;
    if b.is_empty() {
        return Err(ListaError::Formato("archivo vacío".into()));
    }
    Ok(b.to_vec())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Actualizacion {
    pub lista: &'static str,
    pub registros: usize,
    /// `false` si el archivo es idéntico al ya cargado.
    pub cambiado: bool,
    pub fecha_corte: Option<String>,
    pub descartadas: usize,
}

/// Reemplaza el contenido de una lista (en una transacción) si el archivo cambió.
pub async fn actualizar(db: &Db, lista: Lista, bytes: &[u8]) -> Result<Actualizacion, ListaError> {
    let hash = hex::encode(Sha256::digest(bytes));
    let previo: Option<(String, i32, Option<String>)> = en_db!(db, |p| {
        sqlx::query_as(
            "SELECT sha256, registros, fecha_corte FROM listas_actualizaciones WHERE lista = ?",
        )
        .bind(lista.codigo())
        .fetch_optional(p)
        .await?
    });
    if let Some((h, n, corte)) = &previo {
        if *h == hash {
            return Ok(Actualizacion {
                lista: lista.codigo(),
                registros: *n as usize,
                cambiado: false,
                fecha_corte: corte.clone(),
                descartadas: 0,
            });
        }
    }
    let p = parsear(&decodificar(bytes))?;
    if p.entradas.is_empty() {
        return Err(ListaError::Formato(
            "el archivo no trae registros; se conserva la lista anterior".into(),
        ));
    }
    let cola_lista = db.al_duplicar(
        "lista, rfc, episodio",
        &[
            "nombre",
            "situacion",
            "f_publicacion",
            "f_desvirtuado",
            "f_definitivo",
            "f_sentencia",
            "vigente",
        ],
    );
    let cola_estado = db.al_duplicar(
        "lista",
        &["sha256", "fecha_corte", "registros", "d_actualizada"],
    );
    en_db!(db, |pool| {
        let mut tx = pool.begin().await?;
        sqlx::query("DELETE FROM listas_negras WHERE lista = ?")
            .bind(lista.codigo())
            .execute(&mut *tx)
            .await?;
        for chunk in p.entradas.chunks(BATCH) {
            let ph = vec!["(?,?,?,?,?,?,?,?,?,?)"; chunk.len()].join(",");
            let sql = format!(
                "INSERT INTO listas_negras (lista, rfc, nombre, situacion, f_publicacion, f_desvirtuado, f_definitivo, f_sentencia, episodio, vigente) VALUES {ph} {cola_lista}"
            );
            let mut q = sqlx::query(&sql);
            for e in chunk {
                q = q
                    .bind(lista.codigo())
                    .bind(&e.rfc)
                    .bind(&e.nombre)
                    .bind(&e.situacion)
                    .bind(e.f_publicacion)
                    .bind(e.f_desvirtuado)
                    .bind(e.f_definitivo)
                    .bind(e.f_sentencia)
                    .bind(e.episodio)
                    .bind(i8::from(e.vigente));
            }
            q.execute(&mut *tx).await?;
        }
        let sql = format!(
            "INSERT INTO listas_actualizaciones (lista, sha256, fecha_corte, registros, d_actualizada) VALUES (?,?,?,?,?) {cola_estado}"
        );
        sqlx::query(&sql)
            .bind(lista.codigo())
            .bind(&hash)
            .bind(&p.fecha_corte)
            .bind(p.entradas.len() as i32)
            .bind(Utc::now().naive_utc())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
    });
    Ok(Actualizacion {
        lista: lista.codigo(),
        registros: p.entradas.len(),
        cambiado: true,
        fecha_corte: p.fecha_corte,
        descartadas: p.descartadas.len(),
    })
}

/// Descarga y actualiza una lista desde `url` (por defecto la oficial).
pub async fn descargar_y_actualizar(
    db: &Db,
    lista: Lista,
    url: Option<&str>,
) -> Result<Actualizacion, ListaError> {
    let url = url
        .map(str::to_string)
        .unwrap_or_else(|| lista.url_oficial());
    let b = descargar(&url).await?;
    actualizar(db, lista, &b).await
}

/// Estado de cada lista cargada: corte, registros y última actualización.
pub async fn estado(db: &Db) -> Result<Tabla, EngineError> {
    // `substr` sobre el texto de la fecha sirve igual en MySQL y en SQLite.
    en_db!(db, |p| {
        let q = sqlx::query(
            "SELECT lista, COALESCE(fecha_corte,'') AS fecha_corte, CAST(registros AS CHAR) AS registros, \
             substr(CAST(d_actualizada AS CHAR),1,16) AS actualizada FROM listas_actualizaciones ORDER BY lista",
        );
        tabla(&q.fetch_all(p).await?)
    })
}

/// CFDI cuyo **emisor** aparece en alguna lista, con el estado del contribuyente en ella.
/// `alerta`: Alta = definitivo; Media = presunto / no localizado / 69-B Bis; Sin efecto = desvirtuado o sentencia favorable.
/// Se cruza con el episodio vigente (el más reciente) de cada RFC; `episodios` indica si hay historial.
/// `emitido_desde_publicacion` compara la fecha de emisión con la primera publicación (orientativo).
pub async fn emisores_en_listas(
    db: &Db,
    contribuyente_id: Option<i64>,
) -> Result<Tabla, EngineError> {
    const ALERTA: &str =
        "CASE WHEN l.situacion IN ('Desvirtuado','Sentencia Favorable') THEN 'Sin efecto' \
         WHEN l.situacion = 'Definitivo' THEN 'Alta' ELSE 'Media' END";
    let total = db.sql(
        "CAST(COALESCE(x.d_total,0) AS CHAR)",
        "printf('%.2f', COALESCE(x.d_total,0))",
    );
    let sql = format!(
        "SELECT x.uuid, substr(CAST(x.d_fecha_emision AS CHAR),1,10) AS fecha_emision, x.s_rfc_emisor AS rfc_emisor, \
         COALESCE(x.s_nombre_emisor,'') AS emisor, l.lista, COALESCE(l.situacion,'') AS situacion, \
         {ALERTA} AS alerta, \
         COALESCE(CAST(l.f_publicacion AS CHAR),'') AS publicado, \
         COALESCE(CAST(l.f_definitivo AS CHAR),'') AS definitivo, \
         CASE WHEN l.f_publicacion IS NOT NULL AND DATE(x.d_fecha_emision) >= l.f_publicacion THEN 'Sí' ELSE 'No' END AS emitido_desde_publicacion, \
         {total} AS total, \
         CAST((SELECT COUNT(*) FROM listas_negras h WHERE h.lista = l.lista AND h.rfc = l.rfc) AS CHAR) AS episodios \
         FROM cfdi x JOIN listas_negras l ON l.rfc = x.s_rfc_emisor AND l.vigente = 1 \
         WHERE (? IS NULL OR x.contribuyente_id = ?) \
         ORDER BY CASE {ALERTA} WHEN 'Alta' THEN 1 WHEN 'Media' THEN 2 ELSE 3 END, x.d_fecha_emision DESC"
    );
    en_db!(db, |p| {
        let q = sqlx::query(&sql)
            .bind(contribuyente_id)
            .bind(contribuyente_id);
        tabla(&q.fetch_all(p).await?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const L69B: &str = "\"Información actualizada al 30 de noviembre de 2026; los listados son públicos\",,,,,,,,,,,,,,,,,,,\n\
Listado completo de contribuyentes (Artículo 69-B del CFF),,,,,,,,,,,,,,,,,,,\n\
No,RFC,Nombre del Contribuyente,Situación del contribuyente,Número de oficio presunción SAT,Publicación página SAT presuntos,x,y,z,Publicación página SAT desvirtuados,a,b,c,Publicación página SAT definitivos,d,e,f,Publicación página SAT sentencia favorable,g,h\n\
1,AAA080808HL8,\"ASESORES EN AVALÚOS, S.A.\",Sentencia Favorable,o,01/06/2018,,,,,,,,28/09/2018,,,,05/03/2019,,\n\
2,ZZT160801AR0,ZIG ZAG TRANS,Definitivo,o,14/07/2025,,,,,,,,19/03/2026,,,,,,\n\
3,BAD,RFC CORTO,Presunto,o,10/07/2026,,,,,,,,,,,,,,\n\
4,XAA&010101AB1,CON AMPERSAND,Presunto,o,10/07/2026,,,,,,,,,,,,,,\n";

    #[test]
    fn parsea_69b_con_encabezados_informativos() {
        let p = parsear(L69B).expect("parsea");
        assert_eq!(
            p.fecha_corte.as_deref(),
            Some("Información actualizada al 30 de noviembre de 2026")
        );
        assert_eq!(p.entradas.len(), 3);
        assert_eq!(p.descartadas.len(), 1, "el RFC corto se descarta");
        let a = &p.entradas[0];
        assert_eq!(a.nombre, "ASESORES EN AVALÚOS, S.A.");
        assert_eq!(a.f_publicacion, NaiveDate::from_ymd_opt(2018, 6, 1));
        assert_eq!(a.f_definitivo, NaiveDate::from_ymd_opt(2018, 9, 28));
        assert_eq!(a.f_sentencia, NaiveDate::from_ymd_opt(2019, 3, 5));
        assert_eq!(p.entradas[2].rfc, "XAA&010101AB1");
    }

    #[test]
    fn episodio_vigente_es_el_mas_reciente_aunque_aparezca_antes() {
        // Caso real: «Definitivo» 2026 listado antes que la «Sentencia Favorable» de 2018 del mismo RFC.
        let t = "No,RFC,Nombre del Contribuyente,Situación del contribuyente,Publicación página SAT presuntos\n\
314,ACJ160118CG9,ARTE CALIDAD,Definitivo,18/02/2026\n\
315,ACJ160118CG9,ARTE CALIDAD,Sentencia Favorable,04/12/2018\n\
316,OTR160118CG9,OTRO,Presunto,01/01/2020\n";
        let p = parsear(t).expect("parsea");
        assert_eq!(p.entradas.len(), 3);
        assert!(
            p.entradas[0].vigente && p.entradas[0].episodio == 2,
            "el definitivo de 2026 es el vigente"
        );
        assert!(!p.entradas[1].vigente && p.entradas[1].episodio == 1);
        assert!(p.entradas[2].vigente && p.entradas[2].episodio == 1);
    }

    #[test]
    fn parsea_no_localizados() {
        let t = "RFC,RAZON SOCIAL,TIPO PERSONA,SUPUESTO,FECHA DE PRIMERA PUBLICACION,ENTIDAD FEDERATIVA\nDMC990622AG8,2 M CONSTRUCTORA SA DE CV,M,NO LOCALIZADOS,01/01/2014,DURANGO\n";
        let p = parsear(t).expect("parsea");
        assert_eq!(p.entradas[0].situacion, "NO LOCALIZADOS");
        assert_eq!(
            p.entradas[0].f_publicacion,
            NaiveDate::from_ymd_opt(2014, 1, 1)
        );
    }

    #[test]
    fn parsea_69b_bis_con_columnas_en_singular() {
        let t = "Información actualizada al 09 de octubre de 2026,,,,,\nListado,,,,,\nNo.,RFC,Nombre del Contribuyente,Situación del contribuyente,Publicación página SAT definitivo,Publicación página SAT sentencia favorable\n1,OAN151230HWA,OPERADORA,Sentencia Favorable,25/01/2024,\n";
        let p = parsear(t).expect("parsea");
        assert_eq!(
            p.entradas[0].f_definitivo,
            NaiveDate::from_ymd_opt(2024, 1, 25)
        );
        assert_eq!(
            p.entradas[0].f_publicacion,
            NaiveDate::from_ymd_opt(2024, 1, 25),
            "sin presunto, usa la del definitivo"
        );
    }

    #[test]
    fn latin1_y_utf8_se_decodifican_igual() {
        let utf8 = "AVALÚOS ÑANDÚ".as_bytes().to_vec();
        let latin1: Vec<u8> = "AVALÚOS ÑANDÚ".chars().map(|c| c as u8).collect();
        assert_eq!(decodificar(&utf8), decodificar(&latin1));
        assert_eq!(decodificar(&latin1), "AVALÚOS ÑANDÚ");
    }

    #[test]
    fn sin_encabezado_rfc_es_error() {
        assert!(matches!(
            parsear("a,b,c\n1,2,3\n"),
            Err(ListaError::Formato(_))
        ));
    }

    #[test]
    fn codigos_de_lista() {
        assert_eq!(Lista::desde_codigo("69B"), Some(Lista::Art69B));
        assert_eq!(Lista::desde_codigo("69bis"), Some(Lista::Art69BBis));
        assert_eq!(Lista::desde_codigo("noloc"), Some(Lista::NoLocalizados));
        assert!(Lista::desde_codigo("x").is_none());
    }
}
