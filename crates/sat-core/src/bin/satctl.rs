//! CLI headless: portal del SAT (RFC + CIEC), reportes y listas negras.
use anyhow::{Context, Result};
use chrono::NaiveDateTime;
use clap::{Parser, Subcommand};
use sat_core::config::{AppDirs, Config};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "satctl", about = "Descarga masiva SAT (headless)")]
struct Cli {
    #[arg(long, global = true)]
    verbose: bool,
    /// Directorio de datos (por defecto el del SO).
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Aplica las migraciones al MySQL de config.toml.
    DbMigrate,
    /// Alta de contribuyente.
    ContribuyenteAdd {
        rfc: String,
        #[arg(default_value = "")]
        nombre: String,
    },
    /// Lista contribuyentes.
    ContribuyenteList {
        #[arg(long)]
        buscar: Option<String>,
    },
    /// Reportes: solicitudes | no-importados | resumen | bitacora (CSV con --csv <archivo>).
    Report {
        tipo: String,
        #[arg(long)]
        contribuyente: Option<i64>,
        #[arg(long)]
        csv: Option<PathBuf>,
    },
    /// Prueba un DSN MySQL.
    DbProbar { dsn: String },
    /// Reimporta a MySQL los XML que ya están en una carpeta del portal (<dir>/xml/<Recibidos|Emitidos>/*.xml).
    ImportarXml {
        #[arg(long)]
        contribuyente: i64,
        /// RFC del contribuyente (para la solicitud que se registra).
        #[arg(long)]
        rfc: String,
        /// Carpeta que contiene `xml/` (p. ej. …/descargas/<RFC>/portal).
        #[arg(long)]
        dir: PathBuf,
        /// yyyy-mm-ddTHH:MM:SS (periodo que se anota en la solicitud)
        #[arg(long)]
        desde: String,
        #[arg(long)]
        hasta: String,
    },
    /// Descarga/actualiza los listados públicos del SAT (69-B, 69-B Bis, no localizados).
    ListasActualizar {
        /// 69b | 69bis | noloc | todas
        #[arg(long, default_value = "todas")]
        lista: String,
        /// Cargar desde un archivo local en vez de descargar (requiere una sola lista).
        #[arg(long)]
        archivo: Option<PathBuf>,
    },
    /// Canal portal: metadatos del periodo con RFC + CIEC (captcha manual). La CIEC va en $SAT_CIEC.
    PortalMeta {
        #[arg(long)]
        rfc: String,
        #[arg(long, env = "SAT_CIEC", hide_env_values = true)]
        ciec: String,
        /// emitidos | recibidos | ambos
        #[arg(long, default_value = "ambos")]
        tipo: String,
        /// yyyy-mm-ddTHH:MM:SS
        #[arg(long)]
        desde: String,
        #[arg(long)]
        hasta: String,
        #[arg(long, default_value = "./descargas-portal")]
        out: PathBuf,
        /// Importar a MySQL para este contribuyente (id).
        #[arg(long)]
        contribuyente: Option<i64>,
        /// Host único alterno (mock): http://127.0.0.1:PORT
        #[arg(long)]
        base_url: Option<String>,
        /// Además de los metadatos, baja el XML de cada comprobante (consume la cuota diaria del SAT)
        #[arg(long)]
        xml: bool,
        /// Con --xml: baja también el PDF (representación impresa) de cada comprobante
        #[arg(long)]
        pdf: bool,
        /// No descargar los metadatos (solo XML)
        #[arg(long)]
        sin_meta: bool,
    },
}

/// Muestra la imagen del captcha (la abre con el visor del SO) y lee el texto de stdin.
struct CaptchaCli {
    dir: PathBuf,
}

#[async_trait::async_trait]
impl sat_core::portal::CaptchaResolver for CaptchaCli {
    async fn resolver(&self, imagen: &[u8], intento: u32) -> Option<String> {
        let p = self.dir.join("captcha.jpg");
        std::fs::write(&p, imagen).ok()?;
        let visor = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        };
        let _ = std::process::Command::new(visor).arg(&p).spawn();
        println!(
            "Captcha (intento {intento}): {} — escríbelo y Enter (vacío = cancelar):",
            p.display()
        );
        let linea = tokio::task::spawn_blocking(|| {
            let mut s = String::new();
            std::io::stdin().read_line(&mut s).ok()?;
            Some(s.trim().to_string())
        })
        .await
        .ok()??;
        (!linea.is_empty()).then_some(linea)
    }
}

async fn pool(dirs: &AppDirs) -> Result<sqlx::MySqlPool> {
    let cfg = Config::load(&dirs.config_file())?;
    Ok(sat_core::db::connect(&cfg.mysql_dsn, 5).await?)
}

fn listas_len(l: &str) -> usize {
    if l == "todas" {
        3
    } else {
        1
    }
}

fn parse_dt(s: &str) -> Result<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")
        .with_context(|| format!("fecha inválida: {s}"))
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let dirs = match &cli.data_dir {
        Some(d) => AppDirs::at(d),
        None => AppDirs::system()?,
    };
    let _g = sat_core::logging::init(
        std::fs::create_dir_all(dirs.logs())
            .ok()
            .map(|_| dirs.logs())
            .as_deref(),
        cli.verbose,
    );
    match cli.cmd {
        Cmd::DbMigrate => {
            let cfg = Config::load(&dirs.config_file())?;
            let pool = sat_core::db::connect(&cfg.mysql_dsn, 2).await?;
            sat_core::db::migrate(&pool).await?;
            println!("migraciones aplicadas");
        }
        Cmd::ContribuyenteAdd { rfc, nombre } => {
            let pool = pool(&dirs).await?;
            println!(
                "id {}",
                sat_core::repo::contribuyente_create(&pool, &rfc, &nombre).await?
            );
        }
        Cmd::ContribuyenteList { buscar } => {
            let pool = pool(&dirs).await?;
            for c in sat_core::repo::contribuyente_list(&pool, buscar.as_deref()).await? {
                println!("{}\t{}\t{}", c.id, c.rfc, c.nombre);
            }
        }
        Cmd::DbProbar { dsn } => {
            sat_core::db::probar_dsn(&dsn).await?;
            println!("conexión OK");
        }
        Cmd::Report {
            tipo,
            contribuyente,
            csv,
        } => {
            use sat_core::reportes as r;
            let pool = pool(&dirs).await?;
            let t = match tipo.as_str() {
                "solicitudes" => {
                    r::solicitudes(
                        &pool,
                        &r::FiltroSolicitudes {
                            contribuyente_id: contribuyente,
                            ..Default::default()
                        },
                    )
                    .await?
                }
                "no-importados" => r::no_importados(&pool, contribuyente).await?,
                "resumen" => r::resumen(&pool).await?,
                "bitacora" => r::bitacora(&pool, &Default::default()).await?,
                "listas" => sat_core::listas::emisores_en_listas(&pool, contribuyente).await?,
                o => anyhow::bail!("reporte desconocido: {o}"),
            };
            match csv {
                Some(p) => {
                    std::fs::write(&p, t.to_csv())?;
                    println!("{} filas → {}", t.rows.len(), p.display());
                }
                None => print!("{}", t.to_csv().trim_start_matches('\u{feff}')),
            }
        }
        Cmd::ImportarXml {
            contribuyente,
            rfc,
            dir,
            desde,
            hasta,
        } => {
            use sat_core::portal::sync::importar_xml;
            use sat_core::portal::TipoPortal;
            let mut xmls = vec![];
            for (t, nombre) in [
                (TipoPortal::Emitidos, "Emitidos"),
                (TipoPortal::Recibidos, "Recibidos"),
            ] {
                let Ok(rd) = std::fs::read_dir(dir.join("xml").join(nombre)) else {
                    continue;
                };
                for f in rd.flatten() {
                    let p = f.path();
                    if p.extension().is_some_and(|e| e == "xml") {
                        let uuid = p
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        xmls.push((t, uuid, p));
                    }
                }
            }
            println!("{} XML encontrados", xmls.len());
            let tmp = std::env::temp_dir().join(format!("satctl-import-{}", std::process::id()));
            std::fs::create_dir_all(&tmp)?;
            let n = importar_xml(
                &pool(&dirs).await?,
                contribuyente,
                &rfc,
                parse_dt(&desde)?,
                parse_dt(&hasta)?,
                &tmp,
                &xmls,
            )
            .await;
            std::fs::remove_dir_all(&tmp).ok();
            println!("{} CFDI importados", n?);
        }
        Cmd::ListasActualizar { lista, archivo } => {
            use sat_core::listas::{actualizar, descargar_y_actualizar, Lista};
            let pool = pool(&dirs).await?;
            let listas = if lista == "todas" {
                Lista::TODAS.to_vec()
            } else {
                vec![Lista::desde_codigo(&lista)
                    .context("lista desconocida (69b|69bis|noloc|todas)")?]
            };
            for l in listas {
                let r = match &archivo {
                    Some(p) if listas_len(&lista) == 1 => {
                        actualizar(&pool, l, &std::fs::read(p)?).await?
                    }
                    Some(_) => anyhow::bail!("--archivo requiere una sola --lista"),
                    None => descargar_y_actualizar(&pool, l, None).await?,
                };
                println!(
                    "{}: {} registros{} ({}){}",
                    r.lista,
                    r.registros,
                    if r.cambiado { "" } else { " — sin cambios" },
                    r.fecha_corte.unwrap_or_else(|| "sin fecha de corte".into()),
                    if r.descartadas > 0 {
                        format!(", {} filas descartadas", r.descartadas)
                    } else {
                        String::new()
                    }
                );
            }
        }
        Cmd::PortalMeta {
            rfc,
            ciec,
            tipo,
            desde,
            hasta,
            out,
            contribuyente,
            base_url,
            xml,
            pdf,
            sin_meta,
        } => {
            use sat_core::portal::sync::{
                descargar_meta, descargar_xml, importar_resultado, importar_xml, Opciones,
            };
            use sat_core::portal::{PortalClient, PortalUrls, TipoPortal};
            let tipos = match tipo.as_str() {
                "emitidos" => vec![TipoPortal::Emitidos],
                "recibidos" => vec![TipoPortal::Recibidos],
                "ambos" => vec![TipoPortal::Emitidos, TipoPortal::Recibidos],
                o => anyhow::bail!("tipo desconocido: {o}"),
            };
            let (a, b) = (parse_dt(&desde)?, parse_dt(&hasta)?);
            let urls = base_url
                .map(|u| PortalUrls::unico(&u))
                .unwrap_or_else(PortalUrls::sat);
            let mut c = PortalClient::new(urls)?;
            std::fs::create_dir_all(&out)?;
            let cap = CaptchaCli { dir: out.clone() };
            c.login(&rfc, &ciec, &cap).await?;
            println!("sesión iniciada");
            let r = if sin_meta {
                Default::default()
            } else {
                match descargar_meta(&c, &tipos, a, b, &out, &Opciones::default(), &|m| {
                    println!("  {m}")
                })
                .await
                {
                    Ok(r) => r,
                    Err(e) => {
                        c.logout().await;
                        return Err(e.into());
                    }
                }
            };
            let mut xmls = None;
            if xml {
                let op = Opciones {
                    con_pdf: pdf,
                    ..Opciones::default()
                };
                let x = descargar_xml(&c, &tipos, a, b, &out, &op, &|m| println!("  {m}")).await;
                // Los PDF van después de todos los XML.
                let p = match &x {
                    Ok(x) if pdf => Some(sat_core::portal::sync::descargar_pdfs(&c, &x.pendientes_pdf, &op, &|m| println!("  {m}")).await),
                    _ => None,
                };
                c.logout().await;
                let x = x?;
                println!(
                    "{} XML ({} ya existían, {} con error), {} PDF{}",
                    x.xmls.len(),
                    x.ya_existian,
                    x.fallidos.len(),
                    p.as_ref().map_or(0, |p| p.bajados),
                    if x.cuota_agotada {
                        " — cuota diaria del SAT agotada; reanuda mañana"
                    } else {
                        ""
                    }
                );
                xmls = Some(x);
            } else {
                c.logout().await;
            }
            println!("{} consultas, {} particiones, {} sin datos, {} zips, {} pendientes, {} sin resolver",
                r.consultas, r.particiones, r.vacias, r.zips.len(), r.descargas_pendientes.len(), r.sin_resolver.len());
            if let Some(cid) = contribuyente {
                let n = importar_resultado(&pool(&dirs).await?, cid, &rfc, a, b, &r.zips).await?;
                println!("{n} comprobantes importados");
                if let Some(x) = &xmls {
                    let nx =
                        importar_xml(&pool(&dirs).await?, cid, &rfc, a, b, &out, &x.xmls).await?;
                    println!("{nx} CFDI importados desde XML");
                }
            }
        }
    }
    Ok(())
}
