use crate::state::DesktopState;
use deveco_bridge::account::{
    refresh_access_token, retry_after_invalid_token, AccountError, AccountStatus, IssuedAccessToken,
};
use std::sync::Arc;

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
    let revision = issued.revision;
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
            if !account_is_current(state, &user_name, Some(revision)) {
                return;
            }
            *state.catalog.write().await = catalog.clone();
            if let Some(gateway) = state.gateway.lock().await.clone() {
                gateway.update_catalog(catalog).await;
            }
            state.logger.log("info", "模型目录已刷新");
        }
        Err(error) => {
            record_session_error(state, &error, Some(&user_name), Some(revision)).await;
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
            record_session_error(state, &error, Some(&user_name), None).await;
            state
                .logger
                .log("warn", format!("读取访问 Token 失败: {error}"));
            return;
        }
    };
    let quota_revision = issued.revision;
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
            if !account_is_current(state, &user_name, Some(quota_revision)) {
                return;
            }
            *state.quota.write().await = Some(quota);
            state.logger.log("info", "额度已刷新");
        }
        Err(error) => {
            record_session_error(state, &error, Some(&user_name), Some(quota_revision)).await;
            state.logger.log("warn", format!("刷新额度失败: {error}"));
        }
    }
}

pub(crate) async fn acquire_access_token(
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

pub(crate) fn status_is_current_account(status: &AccountStatus, user_name: &str) -> bool {
    status.state == deveco_bridge::account::AccountState::Connected
        && status
            .user_name
            .as_deref()
            .is_some_and(|active| active.eq_ignore_ascii_case(user_name))
}

pub(crate) fn account_is_current(
    state: &DesktopState,
    user_name: &str,
    revision: Option<u64>,
) -> bool {
    status_is_current_account(&state.account.status(), user_name)
        && revision.is_none_or(|revision| state.account.revision() == revision)
}

pub(crate) async fn record_session_error(
    state: &DesktopState,
    error: &AccountError,
    user_name: Option<&str>,
    revision: Option<u64>,
) {
    if let AccountError::SessionExpired(_) = error {
        if let Some(user_name) = user_name {
            if let Some(revision) = revision {
                state
                    .account
                    .mark_expired_if_current(user_name, revision, error.user_message());
            } else {
                state
                    .account
                    .mark_expired_for(user_name, error.user_message());
            }
        }
        *state.quota.write().await = None;
    }
}
