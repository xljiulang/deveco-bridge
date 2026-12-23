use crate::state::{AppSnapshot, DesktopState};
use crate::tray;
use deveco_bridge::account::{
    refresh_access_token, retry_after_invalid_token, AccountError, AccountStatus,
};
use deveco_bridge::deveco_api::{LoginCallback, LoginSession};
use deveco_bridge::http_trace::{HttpTraceStore, HttpTraceSummary};
use deveco_bridge::logging::LogEntry;
use deveco_bridge::settings::Settings;
use serde::Serialize;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandError {
    pub code: String,
    pub message: String,
}

impl CommandError {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

#[tauri::command]
pub async fn get_snapshot(
    state: State<'_, Arc<DesktopState>>,
) -> Result<AppSnapshot, CommandError> {
    Ok(state.snapshot().await)
}

#[tauri::command]
pub async fn dismiss_error(
    state: State<'_, Arc<DesktopState>>,
) -> Result<AppSnapshot, CommandError> {
    state.account.dismiss_error();
    *state.gateway_error.lock().await = None;
    Ok(state.snapshot().await)
}

#[tauri::command]
pub async fn save_settings(
    app: AppHandle,
    state: State<'_, Arc<DesktopState>>,
    settings: Settings,
) -> Result<AppSnapshot, CommandError> {
    settings
        .validate()
        .map_err(|message| CommandError::new("invalid_settings", message))?;
    let previous = state.settings.load().unwrap_or_default();
    if previous.local_port != settings.local_port && state.gateway.lock().await.is_some() {
        state
            .start_gateway(settings.local_port)
            .await
            .map_err(|error| CommandError::new("gateway_rebind_failed", error))?;
    }
    if let Err(message) = apply_autostart(&app, settings.launch_at_login) {
        if previous.local_port != settings.local_port && state.gateway.lock().await.is_some() {
            let _ = state.start_gateway(previous.local_port).await;
        }
        return Err(CommandError::new("autostart_failed", message));
    }
    if let Err(message) = state.settings.save(&settings) {
        if previous.local_port != settings.local_port {
            let _ = state.start_gateway(previous.local_port).await;
        }
        let _ = apply_autostart(&app, previous.launch_at_login);
        return Err(CommandError::new("settings_save_failed", message));
    }
    if let Some(gateway) = state.gateway.lock().await.clone() {
        gateway.set_trace_policy(settings.http_log_filter);
    }
    Ok(state.snapshot().await)
}

fn apply_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;
    if enabled {
        app.autolaunch().enable().map_err(|error| error.to_string())
    } else {
        app.autolaunch()
            .disable()
            .map_err(|error| error.to_string())
    }
}

#[tauri::command]
pub async fn start_login(
    app: AppHandle,
    state: State<'_, Arc<DesktopState>>,
) -> Result<AccountStatus, CommandError> {
    if state.login_in_progress.swap(true, Ordering::SeqCst) {
        return Err(CommandError::new(
            "login_in_progress",
            "已有华为账号登录正在进行",
        ));
    }
    let session = LoginSession::bind(state.client.base_url())
        .await
        .map_err(|error| {
            state.login_in_progress.store(false, Ordering::SeqCst);
            CommandError::new("login_start_failed", error.to_string())
        })?;
    let url = session.login_url();
    tauri_plugin_opener::open_url(&url, None::<&str>).map_err(|error| {
        state.login_in_progress.store(false, Ordering::SeqCst);
        CommandError::new("browser_open_failed", error.to_string())
    })?;
    let state_for_task = Arc::clone(state.inner());
    tauri::async_runtime::spawn(async move {
        let result = complete_login(session, &state_for_task).await;
        state_for_task
            .login_in_progress
            .store(false, Ordering::SeqCst);
        if let Err(error) = result {
            state_for_task
                .logger
                .log("error", format!("华为登录失败: {error}"));
        }
        let _ = app.emit("deveco-bridge://snapshot", ());
    });
    Ok(AccountStatus {
        state: deveco_bridge::account::AccountState::SigningIn,
        ..AccountStatus::default()
    })
}

async fn complete_login(session: LoginSession, state: &DesktopState) -> Result<(), String> {
    let LoginCallback { temp_token, .. } = session
        .wait_for_callback()
        .await
        .map_err(|error| error.to_string())?;
    state
        .session_transition
        .run(|| async {
            let login = state
                .client
                .login_from_temp_token(&temp_token)
                .await
                .map_err(|error| error.to_string())?;
            state
                .account
                .complete_login(login)
                .map_err(|error| error.to_string())?;
            state.logger.log("info", "华为账号登录成功");
            *state.quota.write().await = None;
            refresh_account_data(state).await;
            Ok(())
        })
        .await
}

pub(crate) async fn refresh_account_data(state: &DesktopState) {
    if state.account.status().state != deveco_bridge::account::AccountState::Connected {
        return;
    }
    let token = match acquire_access_token(state, false).await {
        Ok(token) => token,
        Err(error) => {
            record_session_error(state, &error).await;
            state
                .logger
                .log("warn", format!("读取访问 Token 失败: {error}"));
            return;
        }
    };
    let local_version = state.catalog.read().await.version;
    let client = state.client.clone();
    let cache_path = deveco_bridge::paths::model_cache_path();
    let models = retry_after_invalid_token(
        token,
        move |access_token| {
            let client = client.clone();
            let cache_path = cache_path.clone();
            async move {
                client
                    .fetch_models_or_cache(&access_token, local_version, &cache_path)
                    .await
            }
        },
        || acquire_access_token(state, true),
    )
    .await;
    match models {
        Ok(catalog) => {
            *state.catalog.write().await = catalog.clone();
            if let Some(gateway) = state.gateway.lock().await.clone() {
                gateway.update_catalog(catalog).await;
            }
            state.logger.log("info", "模型目录已刷新");
        }
        Err(error) => {
            record_session_error(state, &error).await;
            state
                .logger
                .log("warn", format!("刷新模型目录失败: {error}"));
        }
    }
    if state.account.status().state != deveco_bridge::account::AccountState::Connected {
        return;
    }
    let token = match acquire_access_token(state, false).await {
        Ok(token) => token,
        Err(error) => {
            record_session_error(state, &error).await;
            state
                .logger
                .log("warn", format!("读取访问 Token 失败: {error}"));
            return;
        }
    };
    let client = state.client.clone();
    let quota = retry_after_invalid_token(
        token,
        move |access_token| {
            let client = client.clone();
            async move { client.fetch_quota(&access_token).await }
        },
        || acquire_access_token(state, true),
    )
    .await;
    match quota {
        Ok(quota) => {
            *state.quota.write().await = Some(quota);
            state.logger.log("info", "额度已刷新");
        }
        Err(error) => {
            record_session_error(state, &error).await;
            state.logger.log("warn", format!("刷新额度失败: {error}"));
        }
    }
}

async fn acquire_access_token(state: &DesktopState, force: bool) -> Result<String, AccountError> {
    let client = state.client.clone();
    let logger = Arc::clone(&state.logger);
    let now = chrono::Utc::now().timestamp_millis();
    let refresh = move |jwt| {
        let client = client.clone();
        let logger = Arc::clone(&logger);
        async move { refresh_access_token(client, logger, jwt).await }
    };
    if force {
        state.account.force_refresh(now, refresh).await
    } else {
        state.account.ensure_access_token(now, refresh).await
    }
}

async fn record_session_error(state: &DesktopState, error: &AccountError) {
    if let AccountError::SessionExpired(_) = error {
        state.account.mark_expired(error.to_string());
        *state.quota.write().await = None;
    }
}

#[tauri::command]
pub async fn logout(
    app: AppHandle,
    state: State<'_, Arc<DesktopState>>,
) -> Result<AccountStatus, CommandError> {
    state
        .session_transition
        .run(|| async {
            let status = state
                .account
                .logout()
                .map_err(|error| CommandError::new("logout_failed", error.to_string()))?;
            *state.quota.write().await = None;
            let _ = app.emit("deveco-bridge://snapshot", ());
            Ok(status)
        })
        .await
}

#[tauri::command]
pub async fn activate_account(
    app: AppHandle,
    state: State<'_, Arc<DesktopState>>,
    user_name: String,
) -> Result<AccountStatus, CommandError> {
    state
        .session_transition
        .run(|| async {
            state
                .account
                .activate_account(&user_name)
                .map_err(|error| CommandError::new("account_switch_failed", error.to_string()))?;
            *state.quota.write().await = None;
            refresh_account_data(&state).await;
            let _ = app.emit("deveco-bridge://snapshot", ());
            Ok(state.account.status())
        })
        .await
}

#[tauri::command]
pub async fn remove_account(
    app: AppHandle,
    state: State<'_, Arc<DesktopState>>,
    user_name: String,
) -> Result<(), CommandError> {
    state
        .session_transition
        .run(|| async {
            state
                .account
                .remove_account(&user_name)
                .map_err(|error| CommandError::new("account_remove_failed", error.to_string()))?;
            if state.account.status().state != deveco_bridge::account::AccountState::Connected {
                *state.quota.write().await = None;
            }
            let _ = app.emit("deveco-bridge://snapshot", ());
            Ok(())
        })
        .await
}

#[tauri::command]
pub async fn start_gateway(
    app: AppHandle,
    state: State<'_, Arc<DesktopState>>,
) -> Result<AppSnapshot, CommandError> {
    let port = state.settings.load().unwrap_or_default().local_port;
    state
        .start_gateway(port)
        .await
        .map_err(|error| CommandError::new("gateway_start_failed", error))?;
    state
        .logger
        .log("info", format!("本机网关已启动，端口 {port}"));
    let _ = app.emit("deveco-bridge://snapshot", ());
    Ok(state.snapshot().await)
}

#[tauri::command]
pub async fn stop_gateway(
    app: AppHandle,
    state: State<'_, Arc<DesktopState>>,
) -> Result<AppSnapshot, CommandError> {
    state.stop_gateway().await;
    state.logger.log("info", "本机网关已停止");
    let _ = app.emit("deveco-bridge://snapshot", ());
    Ok(state.snapshot().await)
}

#[tauri::command]
pub async fn refresh_models(
    app: AppHandle,
    state: State<'_, Arc<DesktopState>>,
) -> Result<AppSnapshot, CommandError> {
    refresh_account_data(&state).await;
    let _ = app.emit("deveco-bridge://snapshot", ());
    Ok(state.snapshot().await)
}

#[tauri::command]
pub async fn refresh_quota(
    app: AppHandle,
    state: State<'_, Arc<DesktopState>>,
) -> Result<AppSnapshot, CommandError> {
    let token = match acquire_access_token(&state, false).await {
        Ok(token) => token,
        Err(error) => {
            record_session_error(&state, &error).await;
            let _ = app.emit("deveco-bridge://snapshot", ());
            return Err(CommandError::new("account_required", error.to_string()));
        }
    };
    let client = state.client.clone();
    let quota = match retry_after_invalid_token(
        token,
        move |access_token| {
            let client = client.clone();
            async move { client.fetch_quota(&access_token).await }
        },
        || acquire_access_token(&state, true),
    )
    .await
    {
        Ok(quota) => quota,
        Err(error) => {
            record_session_error(&state, &error).await;
            let _ = app.emit("deveco-bridge://snapshot", ());
            return Err(CommandError::new("quota_failed", error.to_string()));
        }
    };
    *state.quota.write().await = Some(quota);
    let _ = app.emit("deveco-bridge://snapshot", ());
    Ok(state.snapshot().await)
}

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
    let paths = store
        .record_paths(&id)
        .map_err(|error| CommandError::new("invalid_http_trace", error))?;
    if !paths.request.exists() && !paths.response.exists() {
        return Err(CommandError::new(
            "http_trace_not_found",
            "HTTP Trace 不存在",
        ));
    }
    let root = store.root().to_path_buf();
    std::fs::create_dir_all(&root)
        .map_err(|error| CommandError::new("http_trace_dir_failed", error.to_string()))?;
    tauri_plugin_opener::open_path(root, None::<&str>)
        .map_err(|error| CommandError::new("open_http_trace_failed", error.to_string()))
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
