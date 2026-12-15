mod manager;
mod model;
mod store;

pub use manager::AccountManager;
pub use model::{AccountState, AccountStatus, LoginResult, RefreshResult, SavedAccount};
pub use store::AccountStore;

use std::fmt;

#[derive(Debug, Clone)]
pub enum AccountError {
    Storage(String),
    NoActiveAccount,
    NotFound(String),
    Refresh(String),
}

impl fmt::Display for AccountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(message) => write!(f, "账号存储失败: {message}"),
            Self::NoActiveAccount => write!(f, "尚未登录华为账号"),
            Self::NotFound(name) => write!(f, "找不到已保存账号 {name}"),
            Self::Refresh(message) => write!(f, "刷新华为账号失败: {message}"),
        }
    }
}

impl std::error::Error for AccountError {}
