mod login_state;
mod manager;
mod model;
mod session;
mod store;

pub use login_state::{LoginState, LoginTicket};
pub use manager::{AccountService, IssuedAccessToken};
pub type AccountManager = AccountService;
pub use model::{AccountState, AccountStatus, LoginResult, RefreshResult, SavedAccount};
pub use store::AccountStore;

use crate::deveco_api::{DevEcoApiError, DevEcoClient};
use crate::logging::Logger;
use std::fmt;
use std::future::Future;
use std::sync::Arc;

pub const ACCESS_TOKEN_TTL_MS: i64 = 30 * 60 * 1000;
pub const ACCESS_TOKEN_REFRESH_LEEWAY_MS: i64 = 5 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountEvent {
    Changed,
    SessionExpired,
}

#[derive(Debug, Clone)]
pub enum AccountError {
    Storage(String),
    NoActiveAccount,
    NotFound(String),
    SessionExpired(String),
    Refresh(String),
}

impl AccountError {
    pub fn from_refresh_error(error: DevEcoApiError) -> Self {
        if matches!(error, DevEcoApiError::InvalidToken) {
            Self::SessionExpired(error.to_string())
        } else {
            Self::Refresh(error.to_string())
        }
    }

    pub fn user_message(&self) -> String {
        match self {
            Self::Storage(_) => "账号存储失败，请重新登录".to_string(),
            Self::NoActiveAccount => "尚未登录华为账号".to_string(),
            Self::NotFound(name) => format!("找不到已保存账号 {name}"),
            Self::SessionExpired(_) => "华为登录已失效，请重新登录".to_string(),
            Self::Refresh(_) => "刷新华为账号失败，请稍后重试".to_string(),
        }
    }
}

impl fmt::Display for AccountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(message) => write!(f, "账号存储失败: {message}"),
            Self::NoActiveAccount => write!(f, "尚未登录华为账号"),
            Self::NotFound(name) => write!(f, "找不到已保存账号 {name}"),
            Self::SessionExpired(message) => write!(f, "华为登录已失效，请重新登录：{message}"),
            Self::Refresh(message) => write!(f, "刷新华为账号失败：{message}"),
        }
    }
}

impl std::error::Error for AccountError {}

pub async fn retry_after_invalid_token<T, Fetch, FetchFuture, Refresh, RefreshFuture>(
    token: String,
    mut fetch: Fetch,
    mut refresh: Refresh,
) -> Result<T, AccountError>
where
    Fetch: FnMut(String) -> FetchFuture,
    FetchFuture: Future<Output = Result<T, DevEcoApiError>>,
    Refresh: FnMut() -> RefreshFuture,
    RefreshFuture: Future<Output = Result<String, AccountError>>,
{
    match fetch(token).await {
        Ok(value) => Ok(value),
        Err(DevEcoApiError::InvalidToken) => {
            let fresh_token = refresh().await?;
            match fetch(fresh_token).await {
                Ok(value) => Ok(value),
                Err(DevEcoApiError::InvalidToken) => Err(AccountError::SessionExpired(
                    "刷新后的访问令牌仍被拒绝".to_string(),
                )),
                Err(error) => Err(AccountError::Refresh(error.to_string())),
            }
        }
        Err(error) => Err(AccountError::Refresh(error.to_string())),
    }
}

pub async fn refresh_access_token(
    client: DevEcoClient,
    logger: Arc<Logger>,
    jwt: String,
) -> Result<RefreshResult, AccountError> {
    match client.refresh(&jwt).await {
        Ok(refreshed) => {
            logger.log("info", "访问令牌已刷新");
            Ok(refreshed)
        }
        Err(error) => {
            let error = AccountError::from_refresh_error(error);
            if matches!(&error, AccountError::SessionExpired(_)) {
                logger.log("warn", "华为登录已失效，需要重新登录");
            } else {
                logger.log("warn", format!("刷新访问令牌失败，保留当前账号：{error}"));
            }
            Err(error)
        }
    }
}
