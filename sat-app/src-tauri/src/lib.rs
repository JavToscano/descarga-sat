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
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(shared)
        .manage(std::sync::Arc::new(portal::PortalJob::default()))
        .invoke_handler(tauri::generate_handler![
            commands::contribuyentes_list,
            commands::contribuyente_save,
            commands::contribuyente_delete,
            commands::csd_importar,
            commands::solicitud_crear,
            commands::solicitudes_list,
            commands::paquetes_list,
            commands::paquete_importar,
            commands::reporte,
            commands::reporte_exportar,
            commands::bitacora,
            commands::motor_status,
            commands::motor_start,
            commands::motor_stop,
            commands::tick_now,
            commands::config_get,
            commands::config_set,
            commands::db_probar,
            commands::listas_actualizar,
            commands::listas_estado,
            portal::portal_iniciar,
            portal::portal_captcha,
            portal::portal_cancelar,
            portal::portal_activo,
        ])
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| eprintln!("error al ejecutar la app: {e}"));
}
