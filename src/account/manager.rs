use super::model::{
    AccountState, AccountStatus, LoginResult, RefreshResult, SavedAccount, StoredAccount,
};
use super::store::{state_for, AccountBook, AccountStore};
use super::{AccountError, ACCESS_TOKEN_REFRESH_LEEWAY_MS};
use chrono::Utc;
use std::future::Future;
use std::sync::{Arc, Mutex};

type SessionExpiredListener = Arc<dyn Fn() + Send + Sync>;
const CLEANUP_PERSISTENCE_WARNING: &str = "失效账号记录未能清除，请检查账号文件权限";

struct RuntimeState {
    book: AccountBook,
    status: AccountStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedAccessToken {
    pub user_name: String,
    pub token: String,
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
        let (book, mut status, cleaned) = match store.load_book() {
            Ok(mut book) => {
                let before = book.accounts.len();
                book.accounts
                    .retain(|account| !account.jwt_token.trim().is_empty());
                let mut cleaned = book.accounts.len() != before;
                if let Some(active) = book.active_user_name.as_deref() {
                    if !book
                        .accounts
                        .iter()
                        .any(|account| account.user_name.eq_ignore_ascii_case(active))
                    {
                        book.active_user_name = None;
                        cleaned = true;
                    }
                }
                let status = if let Some(account) = book.active_account() {
                    status_from_account(account, None)
                } else {
                    AccountStatus::default()
                };
                (book, status, cleaned)
            }
            Err(error) => (
                AccountBook::default(),
                AccountStatus {
                    state: AccountState::Failed,
                    error: Some(error.to_string()),
                    ..AccountStatus::default()
                },
                false,
            ),
        };
        if cleaned && store.save_book(&book).is_err() {
            if status.state == AccountState::Connected {
                status.error = Some(CLEANUP_PERSISTENCE_WARNING.to_string());
            } else {
                status = AccountStatus {
                    state: AccountState::Failed,
                    error: Some(CLEANUP_PERSISTENCE_WARNING.to_string()),
                    ..AccountStatus::default()
                };
            }
        }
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

    pub fn set_error(&self, message: impl Into<String>) -> AccountStatus {
        let mut runtime = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let message = Some(message.into());
        if runtime.status.state == AccountState::Connected {
            runtime.status.error = message;
        } else {
            runtime.status = AccountStatus {
                state: AccountState::Failed,
                error: message,
                ..AccountStatus::default()
            };
        }
        runtime.status.clone()
    }

    pub fn reset_login_state(&self) -> AccountStatus {
        let mut runtime = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if runtime.status.state == AccountState::Failed {
            runtime.status = AccountStatus::default();
        } else {
            runtime.status.error = None;
        }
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
        self.ensure_access_token_issued(now_ms, refresh)
            .await
            .map(|issued| issued.token)
    }

    pub async fn ensure_access_token_issued<F, Fut>(
        &self,
        now_ms: i64,
        refresh: F,
    ) -> Result<IssuedAccessToken, AccountError>
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<RefreshResult, AccountError>>,
    {
        self.ensure_access_token_inner(None, now_ms, refresh).await
    }

    pub async fn ensure_access_token_for<F, Fut>(
        &self,
        user_name: &str,
        now_ms: i64,
        refresh: F,
    ) -> Result<IssuedAccessToken, AccountError>
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<RefreshResult, AccountError>>,
    {
        self.ensure_access_token_inner(Some(user_name), now_ms, refresh)
            .await
    }

    async fn ensure_access_token_inner<F, Fut>(
        &self,
        expected_user_name: Option<&str>,
        now_ms: i64,
        refresh: F,
    ) -> Result<IssuedAccessToken, AccountError>
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<RefreshResult, AccountError>>,
    {
        let account = active_account(self)?;
        if expected_user_name
            .is_some_and(|expected| !account.user_name.eq_ignore_ascii_case(expected))
        {
            return Err(AccountError::NoActiveAccount);
        }
        let user_name = account.user_name.clone();
        let refresh_at = now_ms.saturating_add(ACCESS_TOKEN_REFRESH_LEEWAY_MS);
        if account.expires_at > refresh_at {
            return Ok(IssuedAccessToken {
                user_name,
                token: account.access_token,
            });
        }

        let _guard = self.refresh_lock.lock().await;
        let account = active_account(self)?;
        if !account.user_name.eq_ignore_ascii_case(&user_name) {
            return Err(AccountError::NoActiveAccount);
        }
        if account.expires_at > refresh_at {
            return Ok(IssuedAccessToken {
                user_name,
                token: account.access_token,
            });
        }
        if account.jwt_token.trim().is_empty() {
            let error = AccountError::SessionExpired("缺少华为登录令牌".to_string());
            self.mark_expired_for(&user_name, error.user_message());
            return Err(error);
        }
        let refreshed = match refresh(account.jwt_token.clone()).await {
            Ok(refreshed) => refreshed,
            Err(error) => {
                self.remember_refresh_error(&user_name, &error);
                return Err(error);
            }
        };
        let token = self.apply_refreshed_for(&user_name, refreshed)?;
        Ok(IssuedAccessToken { user_name, token })
    }

    pub async fn force_refresh<F, Fut>(
        &self,
        now_ms: i64,
        refresh: F,
    ) -> Result<String, AccountError>
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<RefreshResult, AccountError>>,
    {
        let user_name = active_account(self)?.user_name;
        self.force_refresh_for(&user_name, now_ms, refresh)
            .await
            .map(|issued| issued.token)
    }

    pub async fn force_refresh_for<F, Fut>(
        &self,
        user_name: &str,
        _now_ms: i64,
        refresh: F,
    ) -> Result<IssuedAccessToken, AccountError>
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<RefreshResult, AccountError>>,
    {
        let _guard = self.refresh_lock.lock().await;
        let account = active_account(self)?;
        if !account.user_name.eq_ignore_ascii_case(user_name) {
            return Err(AccountError::NoActiveAccount);
        }
        let user_name = account.user_name;
        if account.jwt_token.trim().is_empty() {
            let error = AccountError::SessionExpired("缺少华为登录令牌".to_string());
            self.mark_expired_for(&user_name, error.user_message());
            return Err(error);
        }
        let refreshed = match refresh(account.jwt_token.clone()).await {
            Ok(refreshed) => refreshed,
            Err(error) => {
                self.remember_refresh_error(&user_name, &error);
                return Err(error);
            }
        };
        let token = self.apply_refreshed_for(&user_name, refreshed)?;
        Ok(IssuedAccessToken { user_name, token })
    }

    fn apply_refreshed_for(
        &self,
        expected_user_name: &str,
        refreshed: RefreshResult,
    ) -> Result<String, AccountError> {
        let mut runtime = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let active_name = runtime
            .book
            .active_user_name
            .clone()
            .ok_or(AccountError::NoActiveAccount)?;
        if !active_name.eq_ignore_ascii_case(expected_user_name) {
            return Err(AccountError::NoActiveAccount);
        }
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

    pub fn mark_expired_for(&self, user_name: &str, message: impl Into<String>) {
        {
            let mut runtime = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some(active_user_name) = runtime.book.active_user_name.clone() else {
                return;
            };
            if !active_user_name.eq_ignore_ascii_case(user_name) {
                return;
            }
            runtime
                .book
                .accounts
                .retain(|account| !account.user_name.eq_ignore_ascii_case(&active_user_name));
            runtime.book.active_user_name = None;
            let error = match self.store.save_book(&runtime.book) {
                Ok(()) => message.into(),
                Err(_) => format!("{}；{CLEANUP_PERSISTENCE_WARNING}", message.into()),
            };
            runtime.status = AccountStatus {
                state: AccountState::Expired,
                user_name: None,
                display_name: None,
                error: Some(error),
                expires_at: None,
            };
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

    fn remember_refresh_error(&self, user_name: &str, error: &AccountError) {
        if matches!(error, AccountError::SessionExpired(_)) {
            self.mark_expired_for(user_name, error.user_message());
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
        let store = AccountStore::new(temp.path().join("accounts.bin"));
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
            .apply_refreshed_for(
                "alice",
                RefreshResult {
                    access_token: "new-access".to_string(),
                    refresh_token: String::new(),
                    expires_at: i64::MAX - 1,
                    is_real_name: false,
                },
            )
            .unwrap();

        let runtime = manager.state.lock().unwrap();
        let account = runtime.book.active_account().unwrap();
        assert_eq!(account.refresh_token, "stored-refresh");
        assert_eq!(account.access_token, "new-access");
    }

    #[test]
    fn loading_accounts_drops_unrecoverable_empty_jwt_records() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("accounts.bin");
        let book = AccountBook {
            version: 1,
            active_user_name: Some("alice".to_string()),
            accounts: vec![
                StoredAccount {
                    user_id: "id-alice".to_string(),
                    user_name: "alice".to_string(),
                    access_token: "a-token".to_string(),
                    refresh_token: "a-refresh".to_string(),
                    jwt_token: String::new(),
                    expires_at: i64::MAX,
                    is_real_name: true,
                    last_login_at: 1,
                },
                StoredAccount {
                    user_id: "id-bob".to_string(),
                    user_name: "bob".to_string(),
                    access_token: "b-token".to_string(),
                    refresh_token: "b-refresh".to_string(),
                    jwt_token: "b-jwt".to_string(),
                    expires_at: i64::MAX,
                    is_real_name: true,
                    last_login_at: 2,
                },
            ],
        };
        AccountStore::new(&path).save_book(&book).unwrap();

        let manager = AccountManager::with_store(AccountStore::new(&path));

        assert_eq!(manager.accounts().len(), 1);
        assert_eq!(manager.accounts()[0].user_name, "bob");
        assert_eq!(manager.status().state, AccountState::SignedOut);
        let stored = AccountStore::new(&path).load_book().unwrap();
        assert_eq!(stored.accounts.len(), 1);
        assert!(stored.active_user_name.is_none());
    }

    #[test]
    fn expired_cleanup_reports_persistence_failure() {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().join("accounts");
        let path = directory.join("accounts.bin");
        let book = AccountBook {
            version: 1,
            active_user_name: Some("alice".to_string()),
            accounts: vec![StoredAccount {
                user_id: "id-alice".to_string(),
                user_name: "alice".to_string(),
                access_token: "a-token".to_string(),
                refresh_token: "a-refresh".to_string(),
                jwt_token: "a-jwt".to_string(),
                expires_at: i64::MAX,
                is_real_name: true,
                last_login_at: 1,
            }],
        };
        std::fs::create_dir_all(&directory).unwrap();
        AccountStore::new(&path).save_book(&book).unwrap();
        let manager = AccountManager::with_store(AccountStore::new(&path));

        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&directory).unwrap();
        std::fs::write(&directory, b"blocked").unwrap();

        manager.mark_expired_for("alice", "revoked");

        assert!(manager.accounts().is_empty());
        assert!(manager
            .status()
            .error
            .as_deref()
            .is_some_and(|error| error.contains(CLEANUP_PERSISTENCE_WARNING)));
    }
}
