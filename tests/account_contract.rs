use deveco_bridge::account::{
    AccountError, AccountManager, AccountState, AccountStore, LoginResult, RefreshResult,
};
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
