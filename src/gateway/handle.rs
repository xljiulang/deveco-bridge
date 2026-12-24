use super::rate_limit::RateLimitQueue;
use super::router::router;
use super::session::SessionRegistry;
use super::state::GatewayState;
use crate::account::AccountService;
use crate::deveco_api::{DevEcoClient, ModelCatalog};
use crate::http_trace::HttpTraceStore;
use crate::logging::Logger;
use crate::settings::HttpLogFilter;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{watch, Mutex};
use tokio::task::JoinHandle;

#[derive(Debug, Clone)]
pub struct GatewayConfig {
    pub port: u16,
    pub non_stream_timeout: Duration,
    pub rate_limit: super::RateLimitPolicy,
}

impl Default for GatewayConfig {
    fn default() -> Self {
        Self {
            port: crate::settings::DEFAULT_LOCAL_PORT,
            non_stream_timeout: Duration::from_secs(120),
            rate_limit: super::RateLimitPolicy::default(),
        }
    }
}

pub struct GatewayHandle {
    port: u16,
    shutdown: watch::Sender<bool>,
    task: Mutex<Option<JoinHandle<()>>>,
    catalog: Arc<tokio::sync::RwLock<ModelCatalog>>,
    trace_policy: Arc<AtomicU8>,
}

impl GatewayHandle {
    pub async fn start(
        account: Arc<AccountService>,
        client: DevEcoClient,
        catalog: ModelCatalog,
        config: GatewayConfig,
        logger: Arc<Logger>,
    ) -> Result<Self, String> {
        Self::start_with_trace(
            account,
            client,
            catalog,
            config,
            logger,
            HttpTraceStore::new(crate::paths::logs_dir().join("http-trace")),
            HttpLogFilter::Abnormal,
        )
        .await
    }

    pub async fn start_with_trace(
        account: Arc<AccountService>,
        client: DevEcoClient,
        catalog: ModelCatalog,
        config: GatewayConfig,
        logger: Arc<Logger>,
        trace_store: HttpTraceStore,
        trace_filter: HttpLogFilter,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", config.port))
            .await
            .map_err(|error| format!("绑定本地网关失败: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| format!("读取本地网关端口失败: {error}"))?
            .port();
        let catalog = Arc::new(tokio::sync::RwLock::new(catalog));
        let trace_policy = Arc::new(AtomicU8::new(encode_trace_policy(trace_filter)));
        let rate_limits = Arc::new(RateLimitQueue::new(config.rate_limit));
        let state = GatewayState {
            account,
            client,
            catalog: Arc::clone(&catalog),
            logger,
            trace_store,
            trace_policy: Arc::clone(&trace_policy),
            non_stream_timeout: config.non_stream_timeout,
            rate_limits,
            sessions: Arc::new(SessionRegistry::default()),
        };
        let app = router(state);
        let (shutdown, mut receiver) = watch::channel(false);
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    while !*receiver.borrow() {
                        if receiver.changed().await.is_err() {
                            break;
                        }
                    }
                })
                .await;
        });
        Ok(Self {
            port,
            shutdown,
            task: Mutex::new(Some(task)),
            catalog,
            trace_policy,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub async fn update_catalog(&self, catalog: ModelCatalog) {
        *self.catalog.write().await = catalog;
    }

    pub fn set_trace_policy(&self, policy: HttpLogFilter) {
        self.trace_policy
            .store(encode_trace_policy(policy), Ordering::SeqCst);
    }

    pub async fn stop(&self) {
        let _ = self.shutdown.send(true);
        if let Some(task) = self.task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
        }
    }
}

fn encode_trace_policy(policy: HttpLogFilter) -> u8 {
    match policy {
        HttpLogFilter::Abnormal => 0,
        HttpLogFilter::All => 1,
    }
}
