use super::model::{
    AccountState, AccountStatus, LoginResult, RefreshResult, SavedAccount, StoredAccount,
};
use super::store::{state_for, AccountBook, AccountStore};
use super::{AccountError, ACCESS_TOKEN_REFRESH_LEEWAY_MS};
use chrono::Utc;
use std::future::Future;
use std::sync::{Arc, Mutex};

type SessionExpiredListener = Arc<dyn Fn() + Send + Sync>;

struct RuntimeState {
    book: AccountBook,
    status: AccountStatus,
}

pub struct AccountManager {
    store: AccountStore,
    state: Mutex<RuntimeState>,
    refresh_lock: tokio::sync::Mutex<()>,
    session_expired_listener: Mutex<Option<SessionExpiredListener>>,
}

impl AccountManager {
    pub fn new() -> Self {
        Self::with_store(AccountStore::new(crate::paths::account_path()))
    }

    pub fn with_store(store: AccountStore) -> Self {
        let (book, status) = match store.load_book() {
            Ok(book) => {
                let status = if let Some(account) = book.active_account() {
                    status_from_account(account, None)
                } else {
                    AccountStatus::default()
                };
                (book, status)
            }
            Err(error) => (
                AccountBook::default(),
                AccountStatus {
                    state: AccountState::Failed,
                    error: Some(error.to_string()),
                    ..AccountStatus::default()
                },
            ),
        };
        Self {
            store,
            state: Mutex::new(RuntimeState { book, status }),
            refresh_lock: tokio::sync::Mutex::new(()),
            session_expired_listener: Mutex::new(None),
        }
    }

    pub fn set_session_expired_listener(&self, listener: impl Fn() + Send + Sync + 'static) {
        *self
            .session_expired_listener
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::new(listener));
    }

    pub fn complete_login(&self, login: LoginResult) -> Result<AccountStatus, AccountError> {
        let mut runtime = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = Utc::now().timestamp_millis();
        let stored = StoredAccount {
            user_id: login.user_id,
            user_name: login.user_name.clone(),
            access_token: login.access_token,
            refresh_token: login.refresh_token,
            jwt_token: login.jwt_token,
            expires_at: login.expires_at,
            is_real_name: login.is_real_name,
            last_login_at: now,
        };
        if let Some(existing) = runtime.book.account_mut(&login.user_name) {
            *existing = stored.clone();
        } else {
            runtime.book.accounts.push(stored.clone());
        }
        runtime.book.active_user_name = Some(login.user_name.clone());
        self.store.save_book(&runtime.book)?;
        runtime.status = status_from_account(&stored, None);
        Ok(runtime.status.clone())
    }

    pub fn activate_account(&self, user_name: &str) -> Result<AccountStatus, AccountError> {
        let mut runtime = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let account = runtime
            .book
            .accounts
            .iter()
            .find(|account| account.user_name.eq_ignore_ascii_case(user_name))
            .cloned()
            .ok_or_else(|| AccountError::NotFound(user_name.to_string()))?;
        runtime.book.active_user_name = Some(account.user_name.clone());
        self.store.save_book(&runtime.book)?;
        runtime.status = status_from_account(&account, None);
        Ok(runtime.status.clone())
    }

    pub fn logout(&self) -> Result<AccountStatus, AccountError> {
        let mut runtime = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        runtime.book.active_user_name = None;
        self.store.save_book(&runtime.book)?;
        runtime.status = AccountStatus::default();
        Ok(runtime.status.clone())
    }

    pub fn remove_account(&self, user_name: &str) -> Result<(), AccountError> {
        let mut runtime = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let before = runtime.book.accounts.len();
        runtime
            .book
            .accounts
            .retain(|account| !account.user_name.eq_ignore_ascii_case(user_name));
        if before == runtime.book.accounts.len() {
            return Err(AccountError::NotFound(user_name.to_string()));
        }
        if runtime
            .book
            .active_user_name
            .as_deref()
            .is_some_and(|active| active.eq_ignore_ascii_case(user_name))
        {
            runtime.book.active_user_name = None;
            runtime.status = AccountStatus::default();
        }
        self.store.save_book(&runtime.book)
    }

    pub fn status(&self) -> AccountStatus {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .status
            .clone()
    }

    /// Clears the current account error without changing account state.
    pub fn dismiss_error(&self) -> AccountStatus {
        let mut runtime = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        runtime.status.error = None;
        runtime.status.clone()
    }

    pub fn accounts(&self) -> Vec<SavedAccount> {
        let runtime = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        runtime
            .book
            .accounts
            .iter()
            .map(|account| SavedAccount {
                user_name: account.user_name.clone(),
                display_name: account.user_name.clone(),
                last_login_at: account.last_login_at,
                active: runtime
                    .book
                    .active_user_name
                    .as_deref()
                    .is_some_and(|active| active.eq_ignore_ascii_case(&account.user_name)),
                expires_at: account.expires_at,
            })
            .collect()
    }

    pub fn access_token_for(&self, user_name: &str) -> Option<String> {
        let runtime = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        runtime
            .book
            .accounts
            .iter()
            .find(|account| account.user_name.eq_ignore_ascii_case(user_name))
            .map(|account| account.access_token.clone())
    }

    pub async fn ensure_access_token<F, Fut>(
        &self,
        now_ms: i64,
        refresh: F,
    ) -> Result<String, AccountError>
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<RefreshResult, AccountError>>,
    {
        let account = active_account(self)?;
        let refresh_at = now_ms.saturating_add(ACCESS_TOKEN_REFRESH_LEEWAY_MS);
        if account.expires_at > refresh_at {
            return Ok(account.access_token);
        }

        let _guard = self.refresh_lock.lock().await;
        let account = active_account(self)?;
        if account.expires_at > refresh_at {
            return Ok(account.access_token);
        }
        if account.jwt_token.trim().is_empty() {
            let error = AccountError::SessionExpired("缺少华为登录令牌".to_string());
            self.mark_expired(error.to_string());
            return Err(error);
        }
        let refreshed = match refresh(account.jwt_token.clone()).await {
            Ok(refreshed) => refreshed,
            Err(error) => {
                self.remember_refresh_error(&error);
                return Err(error);
            }
        };
        self.apply_refreshed(refreshed)
    }

    pub async fn force_refresh<F, Fut>(
        &self,
        _now_ms: i64,
        refresh: F,
    ) -> Result<String, AccountError>
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<RefreshResult, AccountError>>,
    {
        let _guard = self.refresh_lock.lock().await;
        let account = active_account(self)?;
        if account.jwt_token.trim().is_empty() {
            let error = AccountError::SessionExpired("缺少华为登录令牌".to_string());
            self.mark_expired(error.to_string());
            return Err(error);
        }
        let refreshed = match refresh(account.jwt_token.clone()).await {
            Ok(refreshed) => refreshed,
            Err(error) => {
                self.remember_refresh_error(&error);
                return Err(error);
            }
        };
        self.apply_refreshed(refreshed)
    }

    fn apply_refreshed(&self, refreshed: RefreshResult) -> Result<String, AccountError> {
        let mut runtime = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let active_name = runtime
            .book
            .active_user_name
            .clone()
            .ok_or(AccountError::NoActiveAccount)?;
        let stored = runtime
            .book
            .account_mut(&active_name)
            .ok_or(AccountError::NoActiveAccount)?;
        stored.access_token = refreshed.access_token.clone();
        if !refreshed.refresh_token.is_empty() {
            stored.refresh_token = refreshed.refresh_token;
        }
        stored.expires_at = refreshed.expires_at;
        stored.is_real_name = refreshed.is_real_name;
        runtime.status = status_from_account(stored, None);
        self.store.save_book(&runtime.book)?;
        Ok(refreshed.access_token)
    }

    pub fn mark_expired(&self, message: impl Into<String>) {
        let changed = {
            let mut runtime = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut changed = false;
            if let Some(active_user_name) = runtime.book.active_user_name.take() {
                runtime
                    .book
                    .accounts
                    .retain(|account| !account.user_name.eq_ignore_ascii_case(&active_user_name));
                let _ = self.store.save_book(&runtime.book);
                changed = true;
            }
            let next_status = AccountStatus {
                state: AccountState::Expired,
                user_name: None,
                display_name: None,
                error: Some(message.into()),
                expires_at: None,
            };
            if runtime.status != next_status {
                runtime.status = next_status;
                changed = true;
            }
            changed
        };
        if !changed {
            return;
        }
        let listener = self
            .session_expired_listener
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(listener) = listener {
            listener();
        }
    }

    fn remember_refresh_error(&self, error: &AccountError) {
        if matches!(error, AccountError::SessionExpired(_)) {
            self.mark_expired(error.to_string());
        }
    }
}

impl Default for AccountManager {
    fn default() -> Self {
        Self::new()
    }
}

fn active_account(manager: &AccountManager) -> Result<StoredAccount, AccountError> {
    manager
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .book
        .active_account()
        .cloned()
        .ok_or(AccountError::NoActiveAccount)
}

fn status_from_account(account: &StoredAccount, error: Option<String>) -> AccountStatus {
    AccountStatus {
        state: state_for(account),
        user_name: Some(account.user_name.clone()),
        display_name: Some(account.user_name.clone()),
        error,
        expires_at: Some(account.expires_at),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_refreshed_token_keeps_stored_refresh_token() {
        let temp = tempfile::tempdir().unwrap();
        let store = AccountStore::new(&temp.path().join("accounts.bin"));
        let manager = AccountManager::with_store(store);
        manager
            .complete_login(LoginResult {
                user_id: "id-alice".to_string(),
                user_name: "alice".to_string(),
                access_token: "old-access".to_string(),
                refresh_token: "stored-refresh".to_string(),
                jwt_token: "jwt-alice".to_string(),
                expires_at: 1,
                is_real_name: true,
            })
            .unwrap();

        manager
            .apply_refreshed(RefreshResult {
                access_token: "new-access".to_string(),
                refresh_token: String::new(),
                expires_at: i64::MAX - 1,
                is_real_name: false,
            })
            .unwrap();

        let runtime = manager.state.lock().unwrap();
        let account = runtime.book.active_account().unwrap();
        assert_eq!(account.refresh_token, "stored-refresh");
        assert_eq!(account.access_token, "new-access");
    }
}
