mod account_refresh;
mod app_icon;
mod commands;
mod file_commands;
mod login;
mod state;
mod tray;

use tauri::Manager;
use tauri_plugin_autostart::MacosLauncher;

pub use state::{AppSnapshot, DesktopState};

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if deveco_bridge::lifecycle::is_shutdown_for_update(args.iter()) {
                commands::exit_with_shutdown(app.clone());
                return;
            }
            tray::show_main_window(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![deveco_bridge::lifecycle::AUTOSTART_ARG]),
        ))
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let lifecycle_mutex = deveco_bridge::lifecycle::AppLifecycleMutex::acquire()
                .map_err(std::io::Error::other)?;
            if deveco_bridge::lifecycle::is_shutdown_for_update(std::env::args()) {
                commands::exit_with_shutdown(app.handle().clone());
                return Ok(());
            }
            let icon = app_icon::load()?;
            let main_window = app
                .get_webview_window("main")
                .ok_or_else(|| tauri::Error::AssetNotFound("main window".to_string()))?;
            main_window.set_icon(icon.clone())?;
            tray::setup(app, icon)?;
            let state = state::initialize_state(lifecycle_mutex)?;
            let state_weak = std::sync::Arc::downgrade(&state);
            let app_handle_for_events = app.handle().clone();
            let mut account_events = state.account.subscribe_events();
            tauri::async_runtime::spawn(async move {
                while let Ok(event) = account_events.recv().await {
                    let Some(state) = state_weak.upgrade() else {
                        break;
                    };
                    if event == deveco_bridge::account::AccountEvent::SessionExpired {
                        *state.quota.write().await = None;
                    }
                    commands::emit_state(&app_handle_for_events, &state).await;
                }
            });
            app.manage(state.clone());
            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let port = state.settings.load().unwrap_or_default().local_port;
                if let Err(error) = state.start_gateway(port).await {
                    *state.gateway_error.lock().await = Some(error);
                }
                commands::refresh_account_data(&state).await;
                commands::emit_state(&app_handle, &state).await;
            });
            if !deveco_bridge::lifecycle::is_autostart(std::env::args()) {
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
            commands::dismiss_error,
            commands::save_settings,
            commands::start_login,
            commands::cancel_login,
            commands::logout,
            commands::activate_account,
            commands::remove_account,
            commands::start_gateway,
            commands::stop_gateway,
            commands::refresh_models,
            commands::refresh_quota,
            file_commands::open_external,
            file_commands::open_logs_folder,
            file_commands::open_http_trace,
            file_commands::get_logs,
            file_commands::list_http_traces,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run DevEco Bridge");
}
