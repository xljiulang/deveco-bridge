use deveco_bridge::account::{AccountManager, AccountStatus, SavedAccount};
use deveco_bridge::deveco_api::{DevEcoClient, ModelCatalog, ModelSummary, QuotaSnapshot};
use deveco_bridge::gateway::{GatewayConfig, GatewayHandle};
use deveco_bridge::logging::Logger;
use deveco_bridge::settings::{Settings, SettingsStore};
use serde::Serialize;
use std::sync::atomic::AtomicBool;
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
}

impl DesktopState {
    pub async fn snapshot(&self) -> AppSnapshot {
        let settings = self.settings.load().unwrap_or_default();
        let gateway = self.gateway.lock().await.clone();
        let port = gateway
            .as_ref()
            .map_or(settings.local_port, |gateway| gateway.port());
        let base_url = gateway
            .as_ref()
            .map(|_| format!("http://127.0.0.1:{port}/v1"));
        AppSnapshot {
            account: self.account.status(),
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
            quota: self.quota.read().await.clone(),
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

pub fn initialize_state() -> Result<Arc<DesktopState>, String> {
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
    });
    state.logger.log("info", "应用已启动");
    Ok(state)
}
