//! Shell Tauri: comandos IPC delgados sobre `sat-core` (design §8).
mod commands;
mod portal;
mod state;

use state::Shared;

pub fn run() {
    let shared = match Shared::new() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("no se pudo iniciar: {e}");
            std::process::exit(1);
        }
    };
    // Registro en archivo (una carpeta de logs con 30 días) + pánicos al mismo archivo.
    let logs = shared.dirs.logs();
    let _guard = sat_core::logging::init(
        std::fs::create_dir_all(&logs).ok().map(|_| logs.as_path()),
        false,
    );
    std::panic::set_hook(Box::new(|i| tracing::error!("PÁNICO: {i}")));
    {
        let dsn = shared
            .inner
            .try_lock()
            .map(|g| match g.cfg.db_tipo {
                Some(_) => g.cfg.dsn(&shared.dirs),
                None => "sin elegir".into(),
            })
            .unwrap_or_default();
        // Sin credenciales: solo host y base.
        let seguro = dsn
            .rsplit_once('@')
            .map(|(_, r)| r.to_string())
            .unwrap_or(dsn);
        tracing::info!(
            "app iniciada: v{} {} {} · base {seguro} · logs {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            logs.display()
        );
    }
    // macOS limita a 256 archivos abiertos por proceso; con cientos de descargas a la vez (un socket cada una) no alcanza.
    match rlimit::increase_nofile_limit(10_240) {
        Ok(n) => tracing::info!("límite de archivos abiertos: {n}"),
        Err(e) => tracing::warn!("no se pudo subir el límite de archivos abiertos: {e}"),
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(shared)
        .manage(std::sync::Arc::new(portal::PortalJob::default()))
        .invoke_handler(tauri::generate_handler![
            commands::contribuyentes_list,
            commands::contribuyente_save,
            commands::contribuyente_delete,
            commands::solicitudes_list,
            commands::paquetes_list,
            commands::reporte,
            commands::reporte_exportar,
            commands::config_get,
            commands::config_set,
            commands::db_ruta_local,
            commands::db_probar,
            commands::listas_actualizar,
            commands::listas_estado,
            commands::log_frontend,
            commands::logs_dir,
            commands::logs_abrir,
            portal::portal_iniciar,
            portal::portal_captcha,
            portal::portal_cancelar,
            portal::portal_activo,
        ])
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| eprintln!("error al ejecutar la app: {e}"));
}
