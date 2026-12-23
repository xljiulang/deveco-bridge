use deveco_bridge::account::{
    retry_after_invalid_token, AccountError, AccountManager, AccountState, AccountStore,
    LoginResult, RefreshResult,
};
use deveco_bridge::deveco_api::DevEcoApiError;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn login_result(name: &str, token: &str, expires_at: i64) -> LoginResult {
    LoginResult {
        user_id: format!("id-{name}"),
        user_name: name.to_string(),
        access_token: token.to_string(),
        refresh_token: format!("refresh-{name}"),
        jwt_token: format!("jwt-{name}"),
        expires_at,
        is_real_name: true,
    }
}

#[test]
fn account_store_encrypts_credentials_on_disk() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("accounts.bin");
    let manager = AccountManager::with_store(AccountStore::new(&path));

    manager
        .complete_login(login_result("alice", "secret-access", i64::MAX))
        .unwrap();

    let bytes = std::fs::read(path).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("secret-access"));
    assert_eq!(
        manager.access_token_for("alice").as_deref(),
        Some("secret-access")
    );
}

#[test]
fn saved_accounts_can_switch_and_be_removed() {
    let temp = tempfile::tempdir().unwrap();
    let manager = AccountManager::with_store(AccountStore::new(temp.path().join("accounts.bin")));
    manager
        .complete_login(login_result("alice", "a-token", i64::MAX))
        .unwrap();
    manager
        .complete_login(login_result("bob", "b-token", i64::MAX))
        .unwrap();

    manager.activate_account("alice").unwrap();
    assert_eq!(manager.status().state, AccountState::Connected);
    assert_eq!(manager.status().user_name.as_deref(), Some("alice"));

    manager.remove_account("bob").unwrap();
    assert_eq!(manager.accounts().len(), 1);
}

#[test]
fn dismiss_error_clears_account_error_without_changing_state() {
    let temp = tempfile::tempdir().unwrap();
    let manager = AccountManager::with_store(AccountStore::new(temp.path().join("accounts.bin")));
    manager
        .complete_login(login_result("alice", "a-token", i64::MAX))
        .unwrap();
    manager.mark_expired_for("alice", "令牌已失效");
    assert_eq!(manager.status().error.as_deref(), Some("令牌已失效"));

    let status = manager.dismiss_error();

    assert_eq!(status.state, AccountState::Expired);
    assert_eq!(status.error, None);
}

#[test]
fn login_errors_are_visible_without_dropping_a_connected_session() {
    let temp = tempfile::tempdir().unwrap();
    let manager = AccountManager::with_store(AccountStore::new(temp.path().join("connected.bin")));
    manager
        .complete_login(login_result("alice", "a-token", i64::MAX))
        .unwrap();

    manager.set_error("登录等待超时，请重新登录");
    let status = manager.status();
    assert_eq!(status.state, AccountState::Connected);
    assert_eq!(status.error.as_deref(), Some("登录等待超时，请重新登录"));
    assert_eq!(manager.accounts().len(), 1);

    manager.reset_login_state();
    assert_eq!(manager.status().state, AccountState::Connected);
    assert_eq!(manager.status().error, None);
    assert_eq!(manager.accounts().len(), 1);

    let signed_out =
        AccountManager::with_store(AccountStore::new(temp.path().join("signed-out.bin")));
    signed_out.set_error("华为账号登录失败，请重新登录");
    assert_eq!(signed_out.status().state, AccountState::Failed);
    signed_out.reset_login_state();
    assert_eq!(signed_out.status().state, AccountState::SignedOut);
    assert_eq!(signed_out.status().error, None);
}

#[test]
fn logout_clears_active_session_but_preserves_saved_account() {
    let temp = tempfile::tempdir().unwrap();
    let manager = AccountManager::with_store(AccountStore::new(temp.path().join("accounts.bin")));
    manager
        .complete_login(login_result("alice", "a-token", i64::MAX))
        .unwrap();

    manager.logout().unwrap();

    assert_eq!(manager.status().state, AccountState::SignedOut);
    assert_eq!(manager.accounts().len(), 1);
    assert!(manager.access_token_for("alice").is_some());
}

#[test]
fn expired_access_token_with_saved_jwt_reloads_as_connected() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("accounts.bin");
    {
        let manager = AccountManager::with_store(AccountStore::new(&path));
        manager
            .complete_login(login_result("alice", "expired-access", 0))
            .unwrap();
    }

    let reloaded = AccountManager::with_store(AccountStore::new(&path));

    assert_eq!(reloaded.status().state, AccountState::Connected);
    assert_eq!(reloaded.status().expires_at, Some(0));
}

#[tokio::test]
async fn refreshes_only_when_access_token_enters_five_minute_window() {
    const NOW_MS: i64 = 1_000_000;
    let calls = Arc::new(AtomicUsize::new(0));

    let outside = tempfile::tempdir().unwrap();
    let outside_manager =
        AccountManager::with_store(AccountStore::new(outside.path().join("accounts.bin")));
    outside_manager
        .complete_login(login_result(
            "outside",
            "cached-token",
            NOW_MS + 5 * 60 * 1000 + 1,
        ))
        .unwrap();
    let outside_calls = Arc::clone(&calls);
    let cached = outside_manager
        .ensure_access_token(NOW_MS, |_| async move {
            outside_calls.fetch_add(1, Ordering::SeqCst);
            Ok::<_, AccountError>(RefreshResult {
                access_token: "unexpected".to_string(),
                refresh_token: "refresh".to_string(),
                expires_at: i64::MAX,
                is_real_name: true,
            })
        })
        .await
        .unwrap();
    assert_eq!(cached, "cached-token");
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    let within = tempfile::tempdir().unwrap();
    let within_manager =
        AccountManager::with_store(AccountStore::new(within.path().join("accounts.bin")));
    within_manager
        .complete_login(login_result(
            "within",
            "cached-token",
            NOW_MS + 5 * 60 * 1000,
        ))
        .unwrap();
    let within_calls = Arc::clone(&calls);
    let refreshed = within_manager
        .ensure_access_token(NOW_MS, |_| async move {
            within_calls.fetch_add(1, Ordering::SeqCst);
            Ok::<_, AccountError>(RefreshResult {
                access_token: "fresh-token".to_string(),
                refresh_token: "fresh-refresh".to_string(),
                expires_at: i64::MAX,
                is_real_name: true,
            })
        })
        .await
        .unwrap();
    assert_eq!(refreshed, "fresh-token");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn refresh_errors_classify_only_rejected_credentials_as_terminal() {
    assert!(matches!(
        AccountError::from_refresh_error(DevEcoApiError::InvalidToken),
        AccountError::SessionExpired(_)
    ));
    for error in [
        DevEcoApiError::Network("offline".to_string()),
        DevEcoApiError::Remote {
            status: 503,
            message: "unavailable".to_string(),
        },
        DevEcoApiError::RateLimited("slow down".to_string()),
        DevEcoApiError::Decode("bad body".to_string()),
    ] {
        assert!(matches!(
            AccountError::from_refresh_error(error),
            AccountError::Refresh(_)
        ));
    }
}

#[tokio::test]
async fn terminal_refresh_error_marks_account_expired() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("accounts.bin");
    let manager = AccountManager::with_store(AccountStore::new(&path));
    manager
        .complete_login(login_result("alice", "expired", 0))
        .unwrap();

    let error = manager
        .ensure_access_token(1_000, |_| async {
            Err::<RefreshResult, _>(AccountError::SessionExpired("revoked".to_string()))
        })
        .await
        .unwrap_err();

    assert!(matches!(error, AccountError::SessionExpired(_)));
    let status = manager.status();
    assert_eq!(status.state, AccountState::Expired);
    assert_eq!(status.user_name, None);
    assert_eq!(status.display_name, None);
    assert!(status.error.is_some());
    assert!(manager.accounts().is_empty());
    assert!(manager.access_token_for("alice").is_none());

    let reloaded = AccountManager::with_store(AccountStore::new(&path));
    assert!(reloaded.accounts().is_empty());
    assert_eq!(reloaded.status().state, AccountState::SignedOut);
}

#[tokio::test]
async fn transient_refresh_error_preserves_connected_account() {
    let temp = tempfile::tempdir().unwrap();
    let manager = AccountManager::with_store(AccountStore::new(temp.path().join("accounts.bin")));
    manager
        .complete_login(login_result("alice", "expired", 0))
        .unwrap();

    let error = manager
        .ensure_access_token(1_000, |_| async {
            Err::<RefreshResult, _>(AccountError::Refresh("offline".to_string()))
        })
        .await
        .unwrap_err();

    assert!(matches!(error, AccountError::Refresh(_)));
    assert_eq!(manager.status().state, AccountState::Connected);
    assert!(manager.access_token_for("alice").is_some());
}

#[tokio::test]
async fn missing_jwt_is_terminal_without_calling_refresh() {
    let temp = tempfile::tempdir().unwrap();
    let manager = AccountManager::with_store(AccountStore::new(temp.path().join("accounts.bin")));
    let mut login = login_result("alice", "expired", 0);
    login.jwt_token.clear();
    manager.complete_login(login).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let refresh_calls = Arc::clone(&calls);

    let error = manager
        .ensure_access_token(1_000, |_| async move {
            refresh_calls.fetch_add(1, Ordering::SeqCst);
            Ok::<_, AccountError>(RefreshResult {
                access_token: "unexpected".to_string(),
                refresh_token: "refresh".to_string(),
                expires_at: i64::MAX,
                is_real_name: true,
            })
        })
        .await
        .unwrap_err();

    assert!(matches!(error, AccountError::SessionExpired(_)));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let status = manager.status();
    assert_eq!(status.state, AccountState::Expired);
    assert_eq!(status.user_name, None);
    assert!(manager.accounts().is_empty());
}

#[test]
fn expiring_one_account_clears_only_that_record_and_notifies_listener() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("accounts.bin");
    let manager = AccountManager::with_store(AccountStore::new(&path));
    manager
        .complete_login(login_result("alice", "a-token", i64::MAX))
        .unwrap();
    manager
        .complete_login(login_result("bob", "b-token", i64::MAX))
        .unwrap();
    manager.activate_account("alice").unwrap();
    let notifications = Arc::new(AtomicUsize::new(0));
    let notifications_for_listener = Arc::clone(&notifications);
    manager.set_session_expired_listener(move || {
        notifications_for_listener.fetch_add(1, Ordering::SeqCst);
    });

    manager.mark_expired_for("alice", "revoked");

    assert_eq!(notifications.load(Ordering::SeqCst), 1);
    let status = manager.status();
    assert_eq!(status.state, AccountState::Expired);
    assert_eq!(status.user_name, None);
    assert_eq!(status.display_name, None);
    assert_eq!(status.error.as_deref(), Some("revoked"));
    let accounts = manager.accounts();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].user_name, "bob");
    assert!(!accounts[0].active);

    let reloaded = AccountManager::with_store(AccountStore::new(&path));
    let reloaded_accounts = reloaded.accounts();
    assert_eq!(reloaded_accounts.len(), 1);
    assert_eq!(reloaded_accounts[0].user_name, "bob");
    assert_eq!(reloaded.status().state, AccountState::SignedOut);
}

#[test]
fn expiring_a_stale_account_does_not_remove_the_new_active_account() {
    let temp = tempfile::tempdir().unwrap();
    let manager = AccountManager::with_store(AccountStore::new(temp.path().join("accounts.bin")));
    manager
        .complete_login(login_result("alice", "a-token", i64::MAX))
        .unwrap();
    manager
        .complete_login(login_result("bob", "b-token", i64::MAX))
        .unwrap();
    manager.activate_account("bob").unwrap();

    manager.mark_expired_for("alice", "stale failure");

    assert_eq!(manager.status().state, AccountState::Connected);
    assert_eq!(manager.status().user_name.as_deref(), Some("bob"));
    assert_eq!(manager.accounts().len(), 2);
    assert_eq!(manager.access_token_for("bob").as_deref(), Some("b-token"));
}

#[tokio::test]
async fn refresh_after_account_switch_does_not_overwrite_new_account() {
    let temp = tempfile::tempdir().unwrap();
    let manager = Arc::new(AccountManager::with_store(AccountStore::new(
        temp.path().join("accounts.bin"),
    )));
    manager
        .complete_login(login_result("alice", "a-token", 0))
        .unwrap();
    manager
        .complete_login(login_result("bob", "b-token", i64::MAX))
        .unwrap();
    manager.activate_account("alice").unwrap();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let manager_for_task = Arc::clone(&manager);
    let task = tokio::spawn(async move {
        manager_for_task
            .ensure_access_token_issued(1_000, |_| async move {
                let _ = started_tx.send(());
                let _ = release_rx.await;
                Ok::<_, AccountError>(RefreshResult {
                    access_token: "alice-refreshed".to_string(),
                    refresh_token: "alice-refresh".to_string(),
                    expires_at: i64::MAX,
                    is_real_name: true,
                })
            })
            .await
    });
    started_rx.await.unwrap();
    manager.activate_account("bob").unwrap();
    release_tx.send(()).unwrap();

    let result = task.await.unwrap();

    assert!(matches!(result, Err(AccountError::NoActiveAccount)));
    assert_eq!(
        manager.access_token_for("alice").as_deref(),
        Some("a-token")
    );
    assert_eq!(manager.access_token_for("bob").as_deref(), Some("b-token"));
    assert_eq!(manager.status().user_name.as_deref(), Some("bob"));
}

#[tokio::test]
async fn successful_refresh_persists_new_access_token_for_restart() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("accounts.bin");
    {
        let manager = AccountManager::with_store(AccountStore::new(&path));
        manager
            .complete_login(login_result("alice", "expired", 0))
            .unwrap();
        manager
            .ensure_access_token(1_000, |_| async {
                Ok::<_, AccountError>(RefreshResult {
                    access_token: "fresh-token".to_string(),
                    refresh_token: "fresh-refresh".to_string(),
                    expires_at: 30 * 60 * 1000,
                    is_real_name: true,
                })
            })
            .await
            .unwrap();
    }

    let reloaded = AccountManager::with_store(AccountStore::new(&path));
    assert_eq!(
        reloaded.access_token_for("alice").as_deref(),
        Some("fresh-token")
    );
    assert_eq!(reloaded.status().state, AccountState::Connected);
    assert_eq!(reloaded.status().expires_at, Some(30 * 60 * 1000));
}

#[tokio::test]
async fn retries_an_invalid_access_token_once() {
    let calls = Arc::new(AtomicUsize::new(0));
    let fetch_calls = Arc::clone(&calls);
    let result = retry_after_invalid_token(
        "stale".to_string(),
        move |token| {
            let calls = Arc::clone(&fetch_calls);
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                if token == "fresh" {
                    Ok("success")
                } else {
                    Err(DevEcoApiError::InvalidToken)
                }
            }
        },
        || async { Ok("fresh".to_string()) },
    )
    .await
    .unwrap();

    assert_eq!(result, "success");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn second_invalid_token_is_terminal_without_another_refresh() {
    let refresh_calls = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&refresh_calls);
    let error = retry_after_invalid_token::<&str, _, _, _, _>(
        "stale".to_string(),
        |_| async { Err(DevEcoApiError::InvalidToken) },
        move || {
            let calls = Arc::clone(&calls);
            async move {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok("fresh".to_string())
            }
        },
    )
    .await
    .unwrap_err();

    assert!(matches!(error, AccountError::SessionExpired(_)));
    assert_eq!(refresh_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn concurrent_expired_calls_refresh_only_once() {
    let temp = tempfile::tempdir().unwrap();
    let manager = Arc::new(AccountManager::with_store(AccountStore::new(
        temp.path().join("accounts.bin"),
    )));
    manager
        .complete_login(login_result("alice", "expired", 0))
        .unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let mut tasks = Vec::new();
    for _ in 0..2 {
        let manager = Arc::clone(&manager);
        let calls = Arc::clone(&calls);
        tasks.push(tokio::spawn(async move {
            manager
                .ensure_access_token(1_000, |_refresh| async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                    Ok::<_, AccountError>(RefreshResult {
                        access_token: "fresh-token".to_string(),
                        refresh_token: "fresh-refresh".to_string(),
                        expires_at: i64::MAX,
                        is_real_name: true,
                    })
                })
                .await
        }));
    }

    let first = tasks.remove(0).await.unwrap().unwrap();
    let second = tasks.remove(0).await.unwrap().unwrap();
    assert_eq!(first, "fresh-token");
    assert_eq!(second, "fresh-token");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn force_refresh_replaces_rejected_unexpired_token() {
    let temp = tempfile::tempdir().unwrap();
    let manager = AccountManager::with_store(AccountStore::new(temp.path().join("accounts.bin")));
    manager
        .complete_login(login_result("alice", "rejected", i64::MAX))
        .unwrap();

    let token = manager
        .force_refresh(1_000, |_refresh| async {
            Ok::<_, AccountError>(RefreshResult {
                access_token: "replacement".to_string(),
                refresh_token: "replacement-refresh".to_string(),
                expires_at: i64::MAX,
                is_real_name: true,
            })
        })
        .await
        .unwrap();

    assert_eq!(token, "replacement");
    assert_eq!(manager.status().state, AccountState::Connected);
}

#[cfg(windows)]
#[test]
fn dpapi_round_trips_bytes() {
    let plaintext = b"local-secret";
    let encrypted = deveco_bridge::dpapi::protect(plaintext).unwrap();
    assert_ne!(encrypted, plaintext);
    assert_eq!(
        deveco_bridge::dpapi::unprotect(&encrypted).unwrap(),
        plaintext
    );
}
