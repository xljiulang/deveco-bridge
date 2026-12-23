use deveco_bridge::account::{AccountManager, AccountState, AccountStatus, SavedAccount};
use deveco_bridge::deveco_api::{DevEcoClient, ModelCatalog, ModelSummary, QuotaSnapshot};
use deveco_bridge::gateway::{GatewayConfig, GatewayHandle};
use deveco_bridge::lifecycle::AppLifecycleMutex;
use deveco_bridge::logging::Logger;
use deveco_bridge::settings::{Settings, SettingsStore};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewaySnapshot {
    pub listening: bool,
    pub port: u16,
    pub base_url: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSnapshot {
    pub account: AccountStatus,
    pub accounts: Vec<SavedAccount>,
    pub gateway: GatewaySnapshot,
    pub settings: Settings,
    pub version: String,
    pub logs_path: String,
    pub http_logs_path: String,
    pub models: Vec<ModelSummary>,
    pub quota: Option<QuotaSnapshot>,
    pub login_in_progress: bool,
}

/// Serializes account-session changes so rapid switches cannot interleave.
#[derive(Default)]
pub struct SessionTransitionGate {
    transition: tokio::sync::Mutex<()>,
}

impl SessionTransitionGate {
    pub async fn run<F, Fut, T>(&self, operation: F) -> T
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = T>,
    {
        let _transition = self.transition.lock().await;
        operation().await
    }
}

pub struct DesktopState {
    pub account: Arc<AccountManager>,
    pub client: DevEcoClient,
    pub settings: SettingsStore,
    pub logger: Arc<Logger>,
    pub gateway: tokio::sync::Mutex<Option<Arc<GatewayHandle>>>,
    pub gateway_error: tokio::sync::Mutex<Option<String>>,
    pub catalog: tokio::sync::RwLock<ModelCatalog>,
    pub quota: tokio::sync::RwLock<Option<QuotaSnapshot>>,
    pub login_in_progress: AtomicBool,
    pub login_generation: AtomicU64,
    pub login_cancel: tokio::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    pub session_transition: SessionTransitionGate,
    _lifecycle_mutex: AppLifecycleMutex,
}

impl DesktopState {
    pub async fn snapshot(&self) -> AppSnapshot {
        let settings = self.settings.load().unwrap_or_default();
        let gateway = self.gateway.lock().await.clone();
        let account = self.account.status();
        let quota = if account.state == AccountState::Connected {
            self.quota.read().await.clone()
        } else {
            None
        };
        let port = gateway
            .as_ref()
            .map_or(settings.local_port, |gateway| gateway.port());
        let base_url = gateway
            .as_ref()
            .map(|_| format!("http://127.0.0.1:{port}/v1"));
        AppSnapshot {
            account,
            accounts: self.account.accounts(),
            gateway: GatewaySnapshot {
                listening: gateway.is_some(),
                port,
                base_url,
                error: self.gateway_error.lock().await.clone(),
            },
            settings,
            version: env!("CARGO_PKG_VERSION").to_string(),
            logs_path: deveco_bridge::paths::logs_dir().display().to_string(),
            http_logs_path: deveco_bridge::paths::logs_dir()
                .join("http-trace")
                .display()
                .to_string(),
            models: self.catalog.read().await.models.clone(),
            quota,
            login_in_progress: self
                .login_in_progress
                .load(std::sync::atomic::Ordering::SeqCst),
        }
    }

    pub async fn replace_gateway(&self, handle: Option<Arc<GatewayHandle>>) {
        let mut slot = self.gateway.lock().await;
        let previous = std::mem::replace(&mut *slot, handle);
        if let Some(previous) = previous {
            previous.stop().await;
        }
    }

    pub async fn start_gateway(&self, port: u16) -> Result<(), String> {
        let catalog = self.catalog.read().await.clone();
        let handle = GatewayHandle::start(
            Arc::clone(&self.account),
            self.client.clone(),
            catalog,
            GatewayConfig {
                port,
                ..GatewayConfig::default()
            },
            Arc::clone(&self.logger),
        )
        .await?;
        handle.set_trace_policy(self.settings.load().unwrap_or_default().http_log_filter);
        self.replace_gateway(Some(Arc::new(handle))).await;
        *self.gateway_error.lock().await = None;
        Ok(())
    }

    pub async fn stop_gateway(&self) {
        self.replace_gateway(None).await;
    }
}

pub fn initialize_state(lifecycle_mutex: AppLifecycleMutex) -> Result<Arc<DesktopState>, String> {
    std::fs::create_dir_all(deveco_bridge::paths::logs_dir()).map_err(|error| error.to_string())?;
    let logger = Arc::new(Logger::with_file(300, deveco_bridge::paths::logs_dir()));
    let account = Arc::new(AccountManager::new());
    let catalog = ModelCatalog::load_cache(&deveco_bridge::paths::model_cache_path())
        .unwrap_or_else(ModelCatalog::fallback);
    let state = Arc::new(DesktopState {
        account,
        client: DevEcoClient::new(),
        settings: SettingsStore::new(deveco_bridge::paths::settings_path()),
        logger,
        gateway: tokio::sync::Mutex::new(None),
        gateway_error: tokio::sync::Mutex::new(None),
        catalog: tokio::sync::RwLock::new(catalog),
        quota: tokio::sync::RwLock::new(None),
        login_in_progress: AtomicBool::new(false),
        login_generation: AtomicU64::new(0),
        login_cancel: tokio::sync::Mutex::new(None),
        session_transition: SessionTransitionGate::default(),
        _lifecycle_mutex: lifecycle_mutex,
    });
    state.logger.log("info", "应用已启动");
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::SessionTransitionGate;
    use std::sync::Arc;
    use tokio::sync::{mpsc, oneshot};

    #[tokio::test]
    async fn session_transition_gate_serializes_rapid_operations() {
        let gate = Arc::new(SessionTransitionGate::default());
        let (entered_tx, mut entered_rx) = mpsc::unbounded_channel::<&'static str>();
        let (release_first_tx, release_first_rx) = oneshot::channel();

        let first_gate = Arc::clone(&gate);
        let first_entered = entered_tx.clone();
        let first = tokio::spawn(async move {
            first_gate
                .run(|| async move {
                    first_entered.send("first").unwrap();
                    release_first_rx.await.unwrap();
                    "first"
                })
                .await
        });
        assert_eq!(entered_rx.recv().await, Some("first"));

        let second_gate = Arc::clone(&gate);
        let second_entered = entered_tx.clone();
        let second = tokio::spawn(async move {
            second_gate
                .run(|| async move {
                    second_entered.send("second").unwrap();
                    "second"
                })
                .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert!(entered_rx.try_recv().is_err());

        release_first_tx.send(()).unwrap();
        assert_eq!(first.await.unwrap(), "first");
        assert_eq!(entered_rx.recv().await, Some("second"));
        assert_eq!(second.await.unwrap(), "second");
    }
}
