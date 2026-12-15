mod commands;
mod state;
mod tray;

use tauri::{Emitter, Manager};
use tauri_plugin_autostart::MacosLauncher;

pub use state::{AppSnapshot, DesktopState};

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main_window(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            tray::setup(app)?;
            let state = state::initialize_state()?;
            app.manage(state.clone());
            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let port = state.settings.load().unwrap_or_default().local_port;
                if let Err(error) = state.start_gateway(port).await {
                    *state.gateway_error.lock().await = Some(error);
                }
                commands::refresh_account_data(&state).await;
                let _ = app_handle.emit("deveco-bridge://snapshot", ());
            });
            if !std::env::args().any(|arg| arg == "--autostart") {
                tray::show_main_window(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::save_settings,
            commands::start_login,
            commands::logout,
            commands::activate_account,
            commands::remove_account,
            commands::start_gateway,
            commands::stop_gateway,
            commands::refresh_models,
            commands::refresh_quota,
            commands::open_external,
            commands::open_logs_folder,
            commands::open_http_trace,
            commands::get_logs,
            commands::list_http_traces,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run DevEco Bridge");
}
