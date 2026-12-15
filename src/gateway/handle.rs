use super::router::router;
use super::state::GatewayState;
use crate::account::AccountManager;
use crate::deveco_api::{DevEcoClient, ModelCatalog};
use crate::logging::Logger;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::{watch, Mutex};
use tokio::task::JoinHandle;

#[derive(Debug, Clone)]
pub struct GatewayConfig {
    pub port: u16,
    pub non_stream_timeout: Duration,
}

impl Default for GatewayConfig {
    fn default() -> Self {
        Self {
            port: crate::settings::DEFAULT_LOCAL_PORT,
            non_stream_timeout: Duration::from_secs(120),
        }
    }
}

pub struct GatewayHandle {
    port: u16,
    shutdown: watch::Sender<bool>,
    task: Mutex<Option<JoinHandle<()>>>,
    catalog: Arc<tokio::sync::RwLock<ModelCatalog>>,
}

impl GatewayHandle {
    pub async fn start(
        account: Arc<AccountManager>,
        client: DevEcoClient,
        catalog: ModelCatalog,
        config: GatewayConfig,
        logger: Arc<Logger>,
    ) -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", config.port))
            .await
            .map_err(|error| format!("绑定本地网关失败: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| format!("读取本地网关端口失败: {error}"))?
            .port();
        let catalog = Arc::new(tokio::sync::RwLock::new(catalog));
        let state = GatewayState {
            account,
            client,
            catalog: Arc::clone(&catalog),
            logger,
            non_stream_timeout: config.non_stream_timeout,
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
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub async fn update_catalog(&self, catalog: ModelCatalog) {
        *self.catalog.write().await = catalog;
    }

    pub async fn stop(&self) {
        let _ = self.shutdown.send(true);
        if let Some(task) = self.task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(5), task).await;
        }
    }
}
