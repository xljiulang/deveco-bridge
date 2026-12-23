use super::manager::{
    active_account, active_account_with_revision, status_from_account, AccountService,
    IssuedAccessToken, CLEANUP_PERSISTENCE_WARNING,
};
use super::model::{AccountState, AccountStatus, RefreshResult};
use super::{AccountError, AccountEvent, ACCESS_TOKEN_REFRESH_LEEWAY_MS};
use std::future::Future;
use std::sync::Arc;

impl AccountService {
    pub fn set_session_expired_listener(&self, listener: impl Fn() + Send + Sync + 'static) {
        *self
            .session_expired_listener
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::new(listener));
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
        let (account, revision) = active_account_with_revision(self)?;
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
                revision,
            });
        }

        let _guard = self.refresh_lock.lock().await;
        let (account, current_revision) = active_account_with_revision(self)?;
        if !account.user_name.eq_ignore_ascii_case(&user_name) || current_revision != revision {
            return Err(AccountError::NoActiveAccount);
        }
        if account.expires_at > refresh_at {
            return Ok(IssuedAccessToken {
                user_name,
                token: account.access_token,
                revision,
            });
        }
        if account.jwt_token.trim().is_empty() {
            let error = AccountError::SessionExpired("缺少华为登录令牌".to_string());
            self.mark_expired_if_current(&user_name, revision, error.user_message());
            return Err(error);
        }
        let refreshed = match refresh(account.jwt_token.clone()).await {
            Ok(refreshed) => refreshed,
            Err(error) => {
                self.remember_refresh_error(&user_name, revision, &error);
                return Err(error);
            }
        };
        let token = self.apply_refreshed_for(&user_name, revision, refreshed)?;
        Ok(IssuedAccessToken {
            user_name,
            token,
            revision,
        })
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
        let (account, revision) = active_account_with_revision(self)?;
        if !account.user_name.eq_ignore_ascii_case(user_name) {
            return Err(AccountError::NoActiveAccount);
        }
        let user_name = account.user_name;
        if account.jwt_token.trim().is_empty() {
            let error = AccountError::SessionExpired("缺少华为登录令牌".to_string());
            self.mark_expired_if_current(&user_name, revision, error.user_message());
            return Err(error);
        }
        let refreshed = match refresh(account.jwt_token.clone()).await {
            Ok(refreshed) => refreshed,
            Err(error) => {
                self.remember_refresh_error(&user_name, revision, &error);
                return Err(error);
            }
        };
        let token = self.apply_refreshed_for(&user_name, revision, refreshed)?;
        Ok(IssuedAccessToken {
            user_name,
            token,
            revision,
        })
    }

    pub(super) fn apply_refreshed_for(
        &self,
        expected_user_name: &str,
        expected_revision: u64,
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
        if runtime.revision != expected_revision {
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
        self.emit_event(AccountEvent::Changed);
        Ok(refreshed.access_token)
    }

    pub fn mark_expired_for(&self, user_name: &str, message: impl Into<String>) {
        let revision = self.revision();
        self.mark_expired_if_current(user_name, revision, message);
    }

    pub fn mark_expired_if_current(
        &self,
        user_name: &str,
        revision: u64,
        message: impl Into<String>,
    ) {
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
            if runtime.revision != revision {
                return;
            }
            runtime
                .book
                .accounts
                .retain(|account| !account.user_name.eq_ignore_ascii_case(&active_user_name));
            runtime.book.active_user_name = None;
            runtime.revision = runtime.revision.wrapping_add(1);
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
        self.emit_event(AccountEvent::SessionExpired);
        let listener = self
            .session_expired_listener
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(listener) = listener {
            listener();
        }
    }

    fn remember_refresh_error(&self, user_name: &str, revision: u64, error: &AccountError) {
        if matches!(error, AccountError::SessionExpired(_)) {
            self.mark_expired_if_current(user_name, revision, error.user_message());
        }
    }
}
