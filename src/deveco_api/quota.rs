use super::DevEcoApiError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuotaBucket {
    pub enabled: bool,
    pub period_hours: u64,
    pub next_reset_time: Option<String>,
    pub total: u64,
    pub used: u64,
    pub remaining: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuotaSnapshot {
    pub hourly: Option<QuotaBucket>,
    pub weekly: Option<QuotaBucket>,
    pub monthly: Option<QuotaBucket>,
    pub fetched_at: i64,
}

impl QuotaSnapshot {
    pub fn from_response(value: &Value) -> Result<Self, DevEcoApiError> {
        if value.get("code").and_then(Value::as_i64) != Some(200) {
            return Err(DevEcoApiError::Decode("额度接口未返回成功".to_string()));
        }
        let data = value
            .get("data")
            .ok_or_else(|| DevEcoApiError::Decode("额度响应缺少 data".to_string()))?;
        Ok(Self {
            hourly: parse_bucket(data.get("userHourly")),
            weekly: parse_bucket(data.get("userWeekly")),
            monthly: parse_bucket(data.get("userMonthly")),
            fetched_at: chrono::Utc::now().timestamp_millis(),
        })
    }
}

fn parse_bucket(value: Option<&Value>) -> Option<QuotaBucket> {
    let value = value?;
    if !value
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }
    let usage = value.get("usage")?.as_object()?;
    let selected = usage
        .values()
        .filter_map(|entry| {
            Some((
                entry.get("total")?.as_u64()?,
                entry.get("used")?.as_u64()?,
                entry.get("remaining")?.as_u64()?,
            ))
        })
        .max_by_key(|(total, _, _)| *total)?;
    Some(QuotaBucket {
        enabled: true,
        period_hours: value
            .get("periodHours")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        next_reset_time: value
            .get("nextResetTime")
            .and_then(Value::as_str)
            .map(str::to_string),
        total: selected.0,
        used: selected.1,
        remaining: selected.2,
    })
}
