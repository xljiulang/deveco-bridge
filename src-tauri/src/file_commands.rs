use crate::commands::CommandError;
use crate::state::DesktopState;
use crate::tray;
use deveco_bridge::http_trace::{HttpTraceStore, HttpTraceSummary};
use deveco_bridge::logging::LogEntry;
use std::path::Path;
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};

#[tauri::command]
pub fn open_external(url: String) -> Result<(), CommandError> {
    let valid = url::Url::parse(&url).is_ok_and(|parsed| {
        matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
    });
    if !valid {
        return Err(CommandError::new(
            "invalid_external_url",
            "只允许打开 HTTP/HTTPS 链接",
        ));
    }
    tauri_plugin_opener::open_url(&url, None::<&str>)
        .map_err(|error| CommandError::new("open_external_failed", error.to_string()))
}

#[tauri::command]
pub fn open_logs_folder() -> Result<(), CommandError> {
    let directory = deveco_bridge::paths::logs_dir();
    std::fs::create_dir_all(&directory)
        .map_err(|error| CommandError::new("logs_dir_failed", error.to_string()))?;
    tauri_plugin_opener::open_path(directory, None::<&str>)
        .map_err(|error| CommandError::new("open_logs_failed", error.to_string()))
}

#[tauri::command]
pub fn open_http_trace(id: String) -> Result<(), CommandError> {
    let store = HttpTraceStore::new(deveco_bridge::paths::logs_dir().join("http-trace"));
    let meta = store
        .meta_path(&id)
        .map_err(|error| CommandError::new("invalid_http_trace", error))?;
    if !meta.exists() {
        return Err(CommandError::new(
            "http_trace_not_found",
            "HTTP Trace 不存在",
        ));
    }
    reveal_in_explorer(&meta)
        .map_err(|error| CommandError::new("open_http_trace_failed", error))?;
    Ok(())
}

#[cfg(windows)]
fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(not(windows))]
fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    let directory = path
        .parent()
        .ok_or_else(|| "HTTP Trace 目录不存在".to_string())?;
    tauri_plugin_opener::open_path(directory, None::<&str>).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn get_logs(state: State<'_, Arc<DesktopState>>, limit: Option<usize>) -> Vec<LogEntry> {
    state.logger.recent(limit.unwrap_or(200))
}

#[tauri::command]
pub fn list_http_traces(limit: Option<usize>) -> Result<Vec<HttpTraceSummary>, CommandError> {
    let store = HttpTraceStore::new(deveco_bridge::paths::logs_dir().join("http-trace"));
    store
        .list(limit.unwrap_or(100))
        .map_err(|error| CommandError::new("http_traces_load_failed", error))
}

pub fn exit_with_shutdown(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Some(state) = app.try_state::<Arc<DesktopState>>() {
            let _ =
                tokio::time::timeout(std::time::Duration::from_secs(5), state.stop_gateway()).await;
        }
        tray::exit_now(&app);
    });
}
