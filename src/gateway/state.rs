use super::rate_limit::RateLimitQueue;
use super::session::SessionRegistry;
use super::GatewayError;
use crate::account::{refresh_access_token, AccountService, IssuedAccessToken};
use crate::deveco_api::{DevEcoClient, ModelCatalog};
use crate::http_trace::HttpTraceStore;
use crate::logging::Logger;
use std::sync::atomic::AtomicU8;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;

#[derive(Clone)]
pub struct GatewayState {
    pub(super) account: Arc<AccountService>,
    pub(super) client: DevEcoClient,
    pub(super) catalog: Arc<RwLock<ModelCatalog>>,
    pub(super) logger: Arc<Logger>,
    pub(super) trace_store: HttpTraceStore,
    pub(super) trace_policy: Arc<AtomicU8>,
    pub(super) non_stream_timeout: Duration,
    pub(super) rate_limits: Arc<RateLimitQueue>,
    pub(super) sessions: Arc<SessionRegistry>,
}

impl GatewayState {
    pub(super) async fn ensure_token(&self) -> Result<IssuedAccessToken, GatewayError> {
        let client = self.client.clone();
        let logger = Arc::clone(&self.logger);
        let now = chrono::Utc::now().timestamp_millis();
        self.account
            .ensure_access_token_issued(now, |jwt| async move {
                refresh_access_token(client, logger, jwt).await
            })
            .await
            .map_err(GatewayError::from)
    }

    pub(super) async fn force_refresh_token(
        &self,
        user_name: &str,
    ) -> Result<IssuedAccessToken, GatewayError> {
        let client = self.client.clone();
        let logger = Arc::clone(&self.logger);
        let now = chrono::Utc::now().timestamp_millis();
        self.account
            .force_refresh_for(user_name, now, |jwt| async move {
                refresh_access_token(client, logger, jwt).await
            })
            .await
            .map_err(GatewayError::from)
    }
}
