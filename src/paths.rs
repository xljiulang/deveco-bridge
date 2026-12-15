//! Standard application data paths.

use std::path::PathBuf;

pub fn app_data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("deveco-bridge"))
        .join("deveco-bridge")
}

pub fn logs_dir() -> PathBuf {
    app_data_dir().join("logs")
}

pub fn account_path() -> PathBuf {
    app_data_dir().join("accounts.bin")
}

pub fn settings_path() -> PathBuf {
    app_data_dir().join("settings.json")
}

pub fn model_cache_path() -> PathBuf {
    app_data_dir().join("models-cache.json")
}
