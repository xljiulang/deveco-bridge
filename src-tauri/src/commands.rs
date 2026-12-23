pub(crate) use crate::account_refresh::refresh_account_data;
use crate::account_refresh::{account_is_current, acquire_access_token, record_session_error};
use crate::login::{
    login_user_message, wait_for_login_callback, LoginOutcome, LoginWaitOutcome, LOGIN_TIMEOUT,
};
use crate::state::{AppSnapshot, DesktopState};
use deveco_bridge::account::{retry_after_invalid_token, AccountError, AccountStatus};
use deveco_bridge::deveco_api::LoginSession;
use deveco_bridge::settings::Settings;
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandError {
    pub code: String,
    pub message: String,
}

impl CommandError {
    pub(crate) fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

pub(crate) async fn emit_state(app: &AppHandle, state: &DesktopState) {
    let _ = app.emit("app://state", state.snapshot().await);
}

pub use crate::file_commands::exit_with_shutdown;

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
    let Some(ticket) = state.account.login_state().try_begin().await else {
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
            state.account.login_state().finish(generation).await;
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
        state.account.login_state().finish(generation).await;
        return Err(CommandError::new(
            "browser_open_failed",
            "无法打开系统浏览器，请检查默认浏览器设置",
        ));
    }
    let state_for_task = Arc::clone(state.inner());
    let app_for_task = app.clone();
    tauri::async_runtime::spawn(async move {
        let outcome = match wait_for_login_callback(session, cancel_rx, LOGIN_TIMEOUT).await {
            LoginWaitOutcome::Callback(callback) => {
                if !state_for_task
                    .account
                    .login_state()
                    .is_current(generation)
                    .await
                {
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
            .account
            .login_state()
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
            emit_state(&app_for_task, &state_for_task).await;
        }
    });
    emit_state(&app, &state).await;
    Ok(AccountStatus {
        state: deveco_bridge::account::AccountState::SigningIn,
        ..AccountStatus::default()
    })
}

async fn complete_login(
    temp_token: &str,
    state: &DesktopState,
    generation: u64,
) -> Result<(), String> {
    state
        .session_transition
        .run(|| async {
            if !state.account.login_state().is_current(generation).await {
                return Err("已取消华为账号登录".to_string());
            }
            let login = state
                .client
                .login_from_temp_token(temp_token)
                .await
                .map_err(|error| error.to_string())?;
            if !state.account.login_state().is_current(generation).await {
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
    let cancelled = state.account.login_state().cancel().await;
    if cancelled {
        state.account.reset_login_state();
    }
    emit_state(&app, &state).await;
    Ok(state.account.status())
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
            emit_state(&app, &state).await;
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
            emit_state(&app, &state).await;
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
            emit_state(&app, &state).await;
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
    emit_state(&app, &state).await;
    Ok(state.snapshot().await)
}

#[tauri::command]
pub async fn stop_gateway(
    app: AppHandle,
    state: State<'_, Arc<DesktopState>>,
) -> Result<AppSnapshot, CommandError> {
    state.stop_gateway().await;
    state.logger.log("info", "本机网关已停止");
    emit_state(&app, &state).await;
    Ok(state.snapshot().await)
}

#[tauri::command]
pub async fn refresh_models(
    app: AppHandle,
    state: State<'_, Arc<DesktopState>>,
) -> Result<AppSnapshot, CommandError> {
    refresh_account_data(&state).await;
    emit_state(&app, &state).await;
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
            emit_state(&app, &state).await;
            return Err(CommandError::new("account_required", error.user_message()));
        }
    };
    let user_name = issued.user_name.clone();
    let revision = issued.revision;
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
            record_session_error(&state, &error, Some(&user_name), Some(revision)).await;
            emit_state(&app, &state).await;
            return Err(CommandError::new("quota_failed", error.user_message()));
        }
    };
    if !account_is_current(&state, &user_name, Some(revision)) {
        emit_state(&app, &state).await;
        return Ok(state.snapshot().await);
    }
    *state.quota.write().await = Some(quota);
    emit_state(&app, &state).await;
    Ok(state.snapshot().await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account_refresh::status_is_current_account;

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
