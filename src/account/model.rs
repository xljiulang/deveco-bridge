use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginResult {
    pub user_id: String,
    pub user_name: String,
    pub access_token: String,
    pub refresh_token: String,
    pub jwt_token: String,
    pub expires_at: i64,
    pub is_real_name: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshResult {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64,
    pub is_real_name: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredAccount {
    pub user_id: String,
    pub user_name: String,
    pub access_token: String,
    pub refresh_token: String,
    pub jwt_token: String,
    pub expires_at: i64,
    pub is_real_name: bool,
    pub last_login_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountState {
    SignedOut,
    SigningIn,
    Connected,
    Expired,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    pub state: AccountState,
    pub user_name: Option<String>,
    pub display_name: Option<String>,
    pub error: Option<String>,
    pub expires_at: Option<i64>,
}

impl Default for AccountStatus {
    fn default() -> Self {
        Self {
            state: AccountState::SignedOut,
            user_name: None,
            display_name: None,
            error: None,
            expires_at: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedAccount {
    pub user_name: String,
    pub display_name: String,
    pub last_login_at: i64,
    pub active: bool,
    pub expires_at: i64,
}
