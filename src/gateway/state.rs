use super::GatewayError;
use crate::account::{AccountError, AccountManager};
use crate::deveco_api::{DevEcoClient, ModelCatalog};
use crate::http_trace::HttpTraceStore;
use crate::logging::Logger;
use std::sync::atomic::AtomicU8;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;

#[derive(Clone)]
pub struct GatewayState {
    pub(super) account: Arc<AccountManager>,
    pub(super) client: DevEcoClient,
    pub(super) catalog: Arc<RwLock<ModelCatalog>>,
    pub(super) logger: Arc<Logger>,
    pub(super) trace_store: HttpTraceStore,
    pub(super) trace_policy: Arc<AtomicU8>,
    pub(super) non_stream_timeout: Duration,
}

impl GatewayState {
    pub(super) async fn ensure_token(&self) -> Result<String, GatewayError> {
        let client = self.client.clone();
        let now = chrono::Utc::now().timestamp_millis();
        self.account
            .ensure_access_token(now, |jwt| async move {
                client
                    .refresh(&jwt)
                    .await
                    .map_err(|error| AccountError::Refresh(error.to_string()))
            })
            .await
            .map_err(GatewayError::from)
    }

    pub(super) async fn force_refresh_token(&self) -> Result<String, GatewayError> {
        let client = self.client.clone();
        let now = chrono::Utc::now().timestamp_millis();
        self.account
            .force_refresh(now, |jwt| async move {
                client
                    .refresh(&jwt)
                    .await
                    .map_err(|error| AccountError::Refresh(error.to_string()))
            })
            .await
            .map_err(GatewayError::from)
    }
}
