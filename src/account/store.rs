use super::model::{AccountState, StoredAccount};
use super::AccountError;
use crate::dpapi;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const ACCOUNT_BOOK_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AccountBook {
    pub version: u32,
    pub active_user_name: Option<String>,
    pub accounts: Vec<StoredAccount>,
}

impl AccountBook {
    pub fn active_account(&self) -> Option<&StoredAccount> {
        let active = self.active_user_name.as_deref()?;
        self.accounts
            .iter()
            .find(|account| account.user_name.eq_ignore_ascii_case(active))
    }

    pub fn account_mut(&mut self, user_name: &str) -> Option<&mut StoredAccount> {
        self.accounts
            .iter_mut()
            .find(|account| account.user_name.eq_ignore_ascii_case(user_name))
    }
}

#[derive(Debug, Clone)]
pub struct AccountStore {
    path: PathBuf,
}

impl AccountStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn load_book(&self) -> Result<AccountBook, AccountError> {
        let encrypted = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(AccountBook {
                    version: ACCOUNT_BOOK_VERSION,
                    ..AccountBook::default()
                })
            }
            Err(error) => return Err(AccountError::Storage(error.to_string())),
        };
        let plaintext = dpapi::unprotect(&encrypted).map_err(AccountError::Storage)?;
        let mut book: AccountBook = serde_json::from_slice(&plaintext)
            .map_err(|error| AccountError::Storage(format!("解析账号凭据失败: {error}")))?;
        if book.version > ACCOUNT_BOOK_VERSION {
            return Err(AccountError::Storage("账号凭据版本不受支持".to_string()));
        }
        book.version = ACCOUNT_BOOK_VERSION;
        Ok(book)
    }

    pub(crate) fn save_book(&self, book: &AccountBook) -> Result<(), AccountError> {
        let plaintext = serde_json::to_vec(book)
            .map_err(|error| AccountError::Storage(format!("序列化账号凭据失败: {error}")))?;
        let encrypted = dpapi::protect(&plaintext).map_err(AccountError::Storage)?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| AccountError::Storage(error.to_string()))?;
        }
        let temporary = self.path.with_extension("bin.tmp");
        std::fs::write(&temporary, encrypted)
            .map_err(|error| AccountError::Storage(error.to_string()))?;
        if self.path.exists() {
            std::fs::remove_file(&self.path)
                .map_err(|error| AccountError::Storage(error.to_string()))?;
        }
        std::fs::rename(&temporary, &self.path)
            .map_err(|error| AccountError::Storage(error.to_string()))
    }
}

pub(crate) fn state_for(account: &StoredAccount, now_ms: i64) -> AccountState {
    if account.expires_at > now_ms {
        AccountState::Connected
    } else {
        AccountState::Expired
    }
}
