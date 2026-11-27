mod commands;
mod config;
mod platform;
mod tray;
mod vault;

use anyhow::Context;
use commands::AppState;
use std::sync::{Arc, Mutex};
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let config_path = config::config_path()?;
            let store = config::ConfigStore::load(&config_path)
                .with_context(|| format!("读取配置失败: {}", config_path.display()))?;
            app.manage(AppState {
                store: Arc::new(Mutex::new(store)),
                config_path,
            });
            tray::install(app.handle())?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_bootstrap,
            commands::save_config,
            commands::update_config,
            commands::delete_config,
            commands::switch_dns,
            commands::restore_dns,
            commands::import_dns_configs,
            commands::export_dns_configs,
            commands::list_ports,
            commands::terminate_process,
            commands::list_password_entries,
            commands::reveal_password,
            commands::add_password_entry,
            commands::update_password_entry,
            commands::delete_password_entry,
            commands::export_password_vault,
            commands::import_password_vault
        ])
        .run(tauri::generate_context!())
        .expect("failed to run moler");
}
