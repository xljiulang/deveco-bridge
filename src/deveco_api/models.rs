use super::DevEcoApiError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelSummary {
    pub id: String,
    pub display_name: String,
    pub description: Option<String>,
    pub context_window: u64,
    pub max_output_tokens: u64,
    pub input_modalities: Vec<String>,
    pub supports_tools: bool,
    pub supports_streaming: bool,
    pub supports_reasoning: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelCatalog {
    pub version: i64,
    pub models: Vec<ModelSummary>,
    pub fetched_at: i64,
    pub source: String,
}

impl ModelCatalog {
    pub fn from_model_config(value: &Value) -> Result<Self, DevEcoApiError> {
        let code = value
            .get("code")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        if code != 200 {
            return Err(DevEcoApiError::Decode(format!("模型目录返回 code={code}")));
        }
        let body = value
            .get("body")
            .ok_or_else(|| DevEcoApiError::Decode("模型目录缺少 body".to_string()))?;
        let version = body
            .get("version")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        let groups = body
            .get("inner_models")
            .and_then(Value::as_array)
            .ok_or_else(|| DevEcoApiError::Decode("模型目录缺少 inner_models".to_string()))?;
        let blacklist = groups
            .iter()
            .rev()
            .find_map(|group| group.pointer("/task_default_model_map/blacklist"))
            .map(parse_string_list)
            .unwrap_or_default();
        let mut models = Vec::new();
        for group in groups {
            for model in group
                .get("model_configs")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(id) = model.get("model_id").and_then(Value::as_str) else {
                    continue;
                };
                if blacklist.iter().any(|excluded| excluded == id) {
                    continue;
                }
                models.push(ModelSummary {
                    id: id.to_string(),
                    display_name: id.to_string(),
                    description: None,
                    context_window: parse_u64(model.get("context_window")),
                    max_output_tokens: parse_u64(model.get("output")),
                    input_modalities: model
                        .get("input_modalities")
                        .map(parse_string_list)
                        .unwrap_or_else(|| vec!["text".to_string()]),
                    supports_tools: model
                        .get("tool_call_mode")
                        .and_then(Value::as_str)
                        .is_some_and(|mode| mode == "tool_calls"),
                    supports_streaming: true,
                    supports_reasoning: model
                        .get("thinking_mode")
                        .and_then(Value::as_str)
                        .is_some_and(|mode| mode == "on"),
                });
            }
        }
        if models.is_empty() {
            return Err(DevEcoApiError::Decode("模型目录为空".to_string()));
        }
        Ok(Self {
            version,
            models,
            fetched_at: chrono::Utc::now().timestamp_millis(),
            source: "remote".to_string(),
        })
    }

    pub fn fallback() -> Self {
        Self {
            version: 0,
            fetched_at: chrono::Utc::now().timestamp_millis(),
            source: "fallback".to_string(),
            models: vec![
                ModelSummary {
                    id: "DeepSeek-V4.1-Flash-1017".to_string(),
                    display_name: "DeepSeek V4.1 Flash".to_string(),
                    description: Some("面向编程与复杂代理任务".to_string()),
                    context_window: 131_072,
                    max_output_tokens: 8192,
                    input_modalities: vec!["text".to_string()],
                    supports_tools: true,
                    supports_streaming: true,
                    supports_reasoning: true,
                },
                ModelSummary {
                    id: "GLM-5.3".to_string(),
                    display_name: "GLM-5.3".to_string(),
                    description: None,
                    context_window: 65_536,
                    max_output_tokens: 4096,
                    input_modalities: vec!["text".to_string()],
                    supports_tools: true,
                    supports_streaming: true,
                    supports_reasoning: false,
                },
            ],
        }
    }

    pub fn find(&self, id: &str) -> Option<&ModelSummary> {
        self.models.iter().find(|model| model.id == id)
    }

    pub fn load_cache(path: &Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        let mut catalog: Self = serde_json::from_slice(&bytes).ok()?;
        catalog.source = "cache".to_string();
        Some(catalog)
    }

    pub fn save_cache(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, bytes).map_err(|error| error.to_string())?;
        if path.exists() {
            std::fs::remove_file(path).map_err(|error| error.to_string())?;
        }
        std::fs::rename(&temporary, path).map_err(|error| error.to_string())
    }
}

fn parse_u64(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::Number(number)) => number.as_u64().unwrap_or_default(),
        Some(Value::String(text)) => text.parse().unwrap_or_default(),
        _ => 0,
    }
}

fn parse_string_list(value: &Value) -> Vec<String> {
    match value {
        Value::Array(values) => values
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        Value::String(text) => {
            if let Ok(Value::Array(values)) = serde_json::from_str::<Value>(text) {
                return values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
            }
            text.split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect()
        }
        _ => Vec::new(),
    }
}
