//! Persisted user settings.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DEFAULT_LOCAL_PORT: u16 = 11234;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum HttpLogFilter {
    #[default]
    Abnormal,
    All,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub local_port: u16,
    pub http_log_filter: HttpLogFilter,
    pub launch_at_login: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            local_port: DEFAULT_LOCAL_PORT,
            http_log_filter: HttpLogFilter::Abnormal,
            launch_at_login: false,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if self.local_port == 0 {
            return Err("本地端口必须大于 0".to_string());
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<Settings, String> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Settings::default())
            }
            Err(error) => return Err(format!("读取设置 {} 失败: {error}", self.path.display())),
        };
        let settings: Settings = serde_json::from_slice(&bytes)
            .map_err(|error| format!("解析设置 {} 失败: {error}", self.path.display()))?;
        settings.validate()?;
        Ok(settings)
    }

    pub fn save(&self, settings: &Settings) -> Result<(), String> {
        settings.validate()?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("创建设置目录失败: {error}"))?;
        }
        let bytes = serde_json::to_vec_pretty(settings)
            .map_err(|error| format!("序列化设置失败: {error}"))?;
        let temporary = self.path.with_extension("json.tmp");
        std::fs::write(&temporary, bytes).map_err(|error| format!("写入设置失败: {error}"))?;
        if self.path.exists() {
            std::fs::remove_file(&self.path).map_err(|error| format!("替换设置失败: {error}"))?;
        }
        std::fs::rename(&temporary, &self.path).map_err(|error| format!("替换设置失败: {error}"))
    }
}
