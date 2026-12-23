use crate::state::{AppSnapshot, DesktopState};
use crate::tray;
use deveco_bridge::account::{
    refresh_access_token, retry_after_invalid_token, AccountError, AccountStatus, IssuedAccessToken,
};
use deveco_bridge::deveco_api::{LoginCallback, LoginSession};
use deveco_bridge::http_trace::{HttpTraceStore, HttpTraceSummary};
use deveco_bridge::logging::LogEntry;
use deveco_bridge::settings::Settings;
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

const LOGIN_TIMEOUT: Duration = Duration::from_secs(120);

enum LoginOutcome {
    Success,
    Cancelled,
    Failed(String),
}

enum LoginWaitOutcome {
    Callback(LoginCallback),
    Cancelled,
    TimedOut,
    Failed(String),
}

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
    let Some(ticket) = state.login.try_begin().await else {
        return Err(CommandError::new(
            "login_in_progress",
            "已有华为账号登录正在进行",
        ));
    };
    let generation = ticket.generation;
    let cancel_rx = ticket.cancel;
    let session = match LoginSession::bind(state.client.base_url()).await {
        Ok(session) => session,
        Err(error) => {
            state
                .logger
                .log("error", format!("启动华为登录失败: {error}"));
            state.login.finish(generation).await;
            return Err(CommandError::new(
                "login_start_failed",
                "无法绑定本机登录回调端口，请关闭占用端口的程序后重试",
            ));
        }
    };
    let url = session.login_url();
    if let Err(error) = tauri_plugin_opener::open_url(&url, None::<&str>) {
        state
            .logger
            .log("error", format!("打开华为登录浏览器失败: {error}"));
        state.login.finish(generation).await;
        return Err(CommandError::new(
            "browser_open_failed",
            "无法打开系统浏览器，请检查默认浏览器设置",
        ));
    }
    let state_for_task = Arc::clone(state.inner());
    tauri::async_runtime::spawn(async move {
        let outcome = match wait_for_login_callback(session, cancel_rx, LOGIN_TIMEOUT).await {
            LoginWaitOutcome::Callback(callback) => {
                if !state_for_task.login.is_current(generation).await {
                    LoginOutcome::Cancelled
                } else {
                    match complete_login(&callback.temp_token, &state_for_task, generation).await {
                        Ok(()) => LoginOutcome::Success,
                        Err(error) if error.contains("取消") => LoginOutcome::Cancelled,
                        Err(error) => {
                            state_for_task
                                .logger
                                .log("error", format!("华为登录失败: {error}"));
                            LoginOutcome::Failed(login_user_message(&error))
                        }
                    }
                }
            }
            LoginWaitOutcome::Cancelled => LoginOutcome::Cancelled,
            LoginWaitOutcome::TimedOut => {
                state_for_task.logger.log("warn", "华为登录等待超时");
                LoginOutcome::Failed("登录等待超时，请重新登录".to_string())
            }
            LoginWaitOutcome::Failed(error) => {
                state_for_task
                    .logger
                    .log("error", format!("华为登录失败: {error}"));
                if error.contains("取消") {
                    LoginOutcome::Cancelled
                } else {
                    LoginOutcome::Failed(login_user_message(&error))
                }
            }
        };
        let account = Arc::clone(&state_for_task.account);
        let finished = state_for_task
            .login
            .finish_with(generation, move || match outcome {
                LoginOutcome::Success => {}
                LoginOutcome::Cancelled => {
                    account.reset_login_state();
                }
                LoginOutcome::Failed(message) => {
                    account.set_error(message);
                }
            })
            .await;
        if finished.is_some() {
            let _ = app.emit("deveco-bridge://snapshot", ());
        }
    });
    Ok(AccountStatus {
        state: deveco_bridge::account::AccountState::SigningIn,
        ..AccountStatus::default()
    })
}

async fn wait_for_login_callback(
    session: LoginSession,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
    timeout: Duration,
) -> LoginWaitOutcome {
    tokio::select! {
        _ = &mut cancel => LoginWaitOutcome::Cancelled,
        result = tokio::time::timeout(timeout, session.wait_for_callback()) => match result {
            Ok(Ok(callback)) => LoginWaitOutcome::Callback(callback),
            Ok(Err(error)) => LoginWaitOutcome::Failed(error.to_string()),
            Err(_) => LoginWaitOutcome::TimedOut,
        },
    }
}

fn login_user_message(error: &str) -> String {
    if error.contains("中国区") {
        "仅支持中国区华为账号".to_string()
    } else if error.contains("回调端口") || error.contains("浏览器") {
        "无法打开系统浏览器，请检查默认浏览器设置".to_string()
    } else {
        "华为账号登录失败，请重新登录".to_string()
    }
}

async fn complete_login(
    temp_token: &str,
    state: &DesktopState,
    generation: u64,
) -> Result<(), String> {
    state
        .session_transition
        .run(|| async {
            if !state.login.is_current(generation).await {
                return Err("已取消华为账号登录".to_string());
            }
            let login = state
                .client
                .login_from_temp_token(temp_token)
                .await
                .map_err(|error| error.to_string())?;
            if !state.login.is_current(generation).await {
                return Err("已取消华为账号登录".to_string());
            }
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

#[tauri::command]
pub async fn cancel_login(
    app: AppHandle,
    state: State<'_, Arc<DesktopState>>,
) -> Result<AccountStatus, CommandError> {
    let cancelled = state.login.cancel().await;
    if cancelled {
        state.account.reset_login_state();
    }
    let _ = app.emit("deveco-bridge://snapshot", ());
    Ok(state.account.status())
}

pub(crate) async fn refresh_account_data(state: &DesktopState) {
    if state.account.status().state != deveco_bridge::account::AccountState::Connected {
        return;
    }
    let issued = match acquire_access_token(state, None, false).await {
        Ok(issued) => issued,
        Err(error) => {
            if matches!(error, AccountError::SessionExpired(_)) {
                *state.quota.write().await = None;
            }
            state
                .logger
                .log("warn", format!("读取访问 Token 失败: {error}"));
            return;
        }
    };
    let user_name = issued.user_name.clone();
    let local_version = state.catalog.read().await.version;
    let client = state.client.clone();
    let cache_path = deveco_bridge::paths::model_cache_path();
    let models = retry_after_invalid_token(
        issued.token,
        move |access_token| {
            let client = client.clone();
            let cache_path = cache_path.clone();
            async move {
                client
                    .fetch_models_or_cache(&access_token, local_version, &cache_path)
                    .await
            }
        },
        || async {
            acquire_access_token(state, Some(&user_name), true)
                .await
                .map(|issued| issued.token)
        },
    )
    .await;
    match models {
        Ok(catalog) => {
            if !account_is_current(state, &user_name) {
                return;
            }
            *state.catalog.write().await = catalog.clone();
            if let Some(gateway) = state.gateway.lock().await.clone() {
                gateway.update_catalog(catalog).await;
            }
            state.logger.log("info", "模型目录已刷新");
        }
        Err(error) => {
            record_session_error(state, &error, Some(&user_name)).await;
            state
                .logger
                .log("warn", format!("刷新模型目录失败: {error}"));
        }
    }
    if state.account.status().state != deveco_bridge::account::AccountState::Connected {
        return;
    }
    let issued = match acquire_access_token(state, Some(&user_name), false).await {
        Ok(issued) => issued,
        Err(error) => {
            record_session_error(state, &error, Some(&user_name)).await;
            state
                .logger
                .log("warn", format!("读取访问 Token 失败: {error}"));
            return;
        }
    };
    let client = state.client.clone();
    let quota = retry_after_invalid_token(
        issued.token,
        move |access_token| {
            let client = client.clone();
            async move { client.fetch_quota(&access_token).await }
        },
        || async {
            acquire_access_token(state, Some(&user_name), true)
                .await
                .map(|issued| issued.token)
        },
    )
    .await;
    match quota {
        Ok(quota) => {
            if !account_is_current(state, &user_name) {
                return;
            }
            *state.quota.write().await = Some(quota);
            state.logger.log("info", "额度已刷新");
        }
        Err(error) => {
            record_session_error(state, &error, Some(&user_name)).await;
            state.logger.log("warn", format!("刷新额度失败: {error}"));
        }
    }
}

async fn acquire_access_token(
    state: &DesktopState,
    user_name: Option<&str>,
    force: bool,
) -> Result<IssuedAccessToken, AccountError> {
    let client = state.client.clone();
    let logger = Arc::clone(&state.logger);
    let now = chrono::Utc::now().timestamp_millis();
    let refresh = move |jwt| {
        let client = client.clone();
        let logger = Arc::clone(&logger);
        async move { refresh_access_token(client, logger, jwt).await }
    };
    match (force, user_name) {
        (true, Some(user_name)) => {
            state
                .account
                .force_refresh_for(user_name, now, refresh)
                .await
        }
        (true, None) => {
            let user_name = active_user_name(state)?;
            state
                .account
                .force_refresh_for(&user_name, now, refresh)
                .await
        }
        (false, Some(user_name)) => {
            state
                .account
                .ensure_access_token_for(user_name, now, refresh)
                .await
        }
        (false, None) => state.account.ensure_access_token_issued(now, refresh).await,
    }
}

fn active_user_name(state: &DesktopState) -> Result<String, AccountError> {
    state
        .account
        .status()
        .user_name
        .ok_or(AccountError::NoActiveAccount)
}

fn status_is_current_account(status: &AccountStatus, user_name: &str) -> bool {
    status.state == deveco_bridge::account::AccountState::Connected
        && status
            .user_name
            .as_deref()
            .is_some_and(|active| active.eq_ignore_ascii_case(user_name))
}

fn account_is_current(state: &DesktopState, user_name: &str) -> bool {
    status_is_current_account(&state.account.status(), user_name)
}

async fn record_session_error(state: &DesktopState, error: &AccountError, user_name: Option<&str>) {
    if let AccountError::SessionExpired(_) = error {
        if let Some(user_name) = user_name {
            state
                .account
                .mark_expired_for(user_name, error.user_message());
        }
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
                .map_err(|error| CommandError::new("logout_failed", error.user_message()))?;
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
                .map_err(|error| {
                    CommandError::new("account_switch_failed", error.user_message())
                })?;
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
            state.account.remove_account(&user_name).map_err(|error| {
                CommandError::new("account_remove_failed", error.user_message())
            })?;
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
    let issued = match acquire_access_token(&state, None, false).await {
        Ok(issued) => issued,
        Err(error) => {
            if matches!(error, AccountError::SessionExpired(_)) {
                *state.quota.write().await = None;
            }
            let _ = app.emit("deveco-bridge://snapshot", ());
            return Err(CommandError::new("account_required", error.user_message()));
        }
    };
    let user_name = issued.user_name.clone();
    let client = state.client.clone();
    let quota = match retry_after_invalid_token(
        issued.token,
        move |access_token| {
            let client = client.clone();
            async move { client.fetch_quota(&access_token).await }
        },
        || async {
            acquire_access_token(&state, Some(&user_name), true)
                .await
                .map(|issued| issued.token)
        },
    )
    .await
    {
        Ok(quota) => quota,
        Err(error) => {
            record_session_error(&state, &error, Some(&user_name)).await;
            let _ = app.emit("deveco-bridge://snapshot", ());
            return Err(CommandError::new("quota_failed", error.user_message()));
        }
    };
    if !account_is_current(&state, &user_name) {
        let _ = app.emit("deveco-bridge://snapshot", ());
        return Ok(state.snapshot().await);
    }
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
    let files = [paths.request, paths.response]
        .into_iter()
        .filter(|path| path.exists())
        .collect::<Vec<_>>();
    if files.is_empty() {
        return Err(CommandError::new(
            "http_trace_not_found",
            "HTTP Trace 不存在",
        ));
    }
    for file in files {
        tauri_plugin_opener::open_path(file, None::<&str>)
            .map_err(|error| CommandError::new("open_http_trace_failed", error.to_string()))?;
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn login_wait_times_out_without_callback() {
        let session = LoginSession::bind("http://localhost").await.unwrap();
        let (_cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();

        let outcome = wait_for_login_callback(session, cancel_rx, Duration::from_millis(20)).await;

        assert!(matches!(outcome, LoginWaitOutcome::TimedOut));
    }

    #[tokio::test]
    async fn login_wait_can_be_cancelled() {
        let session = LoginSession::bind("http://localhost").await.unwrap();
        let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(wait_for_login_callback(
            session,
            cancel_rx,
            Duration::from_secs(5),
        ));

        cancel_tx.send(()).unwrap();

        assert!(matches!(task.await.unwrap(), LoginWaitOutcome::Cancelled));
    }

    #[test]
    fn account_owner_guard_requires_connected_matching_account() {
        let connected = AccountStatus {
            state: deveco_bridge::account::AccountState::Connected,
            user_name: Some("alice".to_string()),
            ..AccountStatus::default()
        };
        let expired = AccountStatus {
            state: deveco_bridge::account::AccountState::Expired,
            user_name: Some("alice".to_string()),
            ..AccountStatus::default()
        };

        assert!(status_is_current_account(&connected, "ALICE"));
        assert!(!status_is_current_account(&connected, "bob"));
        assert!(!status_is_current_account(&expired, "alice"));
    }
}
