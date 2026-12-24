use axum::http::{header, HeaderMap};
use rand::distributions::{Alphanumeric, DistString};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const RESPONSE_ID_LIMIT: usize = 4096;
const STICKY_LIMIT: usize = 1024;
const STICKY_TTL: Duration = Duration::from_secs(15 * 60);
const ID_ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

#[derive(Clone, Debug)]
pub(super) struct SessionIdentity {
    pub key: String,
    pub session_id: String,
    pub chat_id: String,
    pub task_id: String,
}

impl SessionIdentity {
    fn from_key(key: String) -> Self {
        let session_digest = Sha256::digest(format!("session:{key}").as_bytes());
        let chat_digest = Sha256::digest(format!("chat:{key}").as_bytes());
        let session_id = format!("ses_{}", encode_base62(&session_digest[..26]));
        let chat_id = encode_hex(&chat_digest[..16]);
        let task_id = format!(
            "msg_{}",
            Alphanumeric.sample_string(&mut rand::thread_rng(), 26)
        );
        Self {
            key,
            session_id,
            chat_id,
            task_id,
        }
    }
}

struct StickyEntry {
    key: String,
    last_seen: Instant,
}

#[derive(Default)]
struct RegistryInner {
    response_keys: HashMap<String, String>,
    response_order: VecDeque<String>,
    sticky: HashMap<String, StickyEntry>,
}

#[derive(Default)]
pub(super) struct SessionRegistry {
    inner: Mutex<RegistryInner>,
}

impl SessionRegistry {
    pub(super) fn resolve(
        &self,
        request: &Value,
        headers: &HeaderMap,
        protocol: &str,
    ) -> SessionIdentity {
        let key = self
            .explicit_key(request)
            .unwrap_or_else(|| self.fallback_key(request, headers, protocol));
        SessionIdentity::from_key(key)
    }

    pub(super) fn remember_response(&self, response_id: &str, session: &SessionIdentity) {
        if response_id.is_empty() {
            return;
        }
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !inner.response_keys.contains_key(response_id) {
            inner.response_order.push_back(response_id.to_string());
        }
        inner
            .response_keys
            .insert(response_id.to_string(), session.key.clone());
        while inner.response_order.len() > RESPONSE_ID_LIMIT {
            if let Some(expired) = inner.response_order.pop_front() {
                inner.response_keys.remove(&expired);
            }
        }
    }

    fn explicit_key(&self, request: &Value) -> Option<String> {
        for (kind, value) in [
            (
                "prompt_cache_key",
                string_value(request.get("prompt_cache_key")),
            ),
            (
                "conversation",
                request.get("conversation").and_then(|value| {
                    string_value(Some(value)).or_else(|| string_value(value.get("id")))
                }),
            ),
            ("session_id", string_value(request.get("session_id"))),
            (
                "conversation_id",
                string_value(request.get("conversation_id")),
            ),
        ] {
            if let Some(value) = value {
                return Some(hash_bytes(format!("explicit\0{kind}\0{value}").as_bytes()));
            }
        }
        if let Some(metadata) = request.get("metadata") {
            for field in ["session_id", "conversation_id", "thread_id"] {
                if let Some(value) = string_value(metadata.get(field)) {
                    return Some(hash_bytes(format!("metadata\0{field}\0{value}").as_bytes()));
                }
            }
        }
        if let Some(previous) = string_value(request.get("previous_response_id")) {
            let inner = self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(key) = inner.response_keys.get(&previous) {
                return Some(key.clone());
            }
        }
        None
    }

    fn fallback_key(&self, request: &Value, headers: &HeaderMap, protocol: &str) -> String {
        let client = client_namespace(headers);
        let user = string_value(request.get("user")).unwrap_or_default();
        let scope = hash_bytes(format!("scope\0{client}\0{user}").as_bytes());
        let has_history = conversation_has_history(request, protocol);
        if !has_history {
            if let Some(key) = self.get_sticky(&scope) {
                return key;
            }
        }

        let anchor = first_conversation_content(request, protocol);
        let key = anchor.map_or_else(
            || hash_bytes(format!("scope\0{scope}").as_bytes()),
            |content| {
                let mut input = format!("anchor\0{client}\0{user}\0").into_bytes();
                input.extend_from_slice(&content);
                hash_bytes(&input)
            },
        );
        self.set_sticky(scope, key.clone());
        key
    }

    fn get_sticky(&self, scope: &str) -> Option<String> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        prune_sticky(&mut inner);
        inner.sticky.get_mut(scope).map(|entry| {
            entry.last_seen = Instant::now();
            entry.key.clone()
        })
    }

    fn set_sticky(&self, scope: String, key: String) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        prune_sticky(&mut inner);
        inner.sticky.insert(
            scope,
            StickyEntry {
                key,
                last_seen: Instant::now(),
            },
        );
        while inner.sticky.len() > STICKY_LIMIT {
            let Some(oldest) = inner
                .sticky
                .iter()
                .min_by_key(|(_, entry)| entry.last_seen)
                .map(|(scope, _)| scope.clone())
            else {
                break;
            };
            inner.sticky.remove(&oldest);
        }
    }
}

fn prune_sticky(inner: &mut RegistryInner) {
    inner
        .sticky
        .retain(|_, entry| entry.last_seen.elapsed() < STICKY_TTL);
}

fn client_namespace(headers: &HeaderMap) -> String {
    let product = headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .and_then(|user_agent| user_agent.split(['/', ' ']).next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("unknown")
        .to_ascii_lowercase();
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .and_then(|origin| url::Url::parse(origin).ok())
        .and_then(|url| url.host_str().map(str::to_string))
        .unwrap_or_default();
    format!("{product}|{origin}")
}

fn conversation_has_history(request: &Value, protocol: &str) -> bool {
    if protocol == "chat" {
        return request
            .get("messages")
            .and_then(Value::as_array)
            .is_some_and(|messages| {
                messages
                    .iter()
                    .filter(|message| !is_system_role(message.get("role")))
                    .count()
                    > 1
            });
    }
    match request.get("input") {
        Some(Value::Array(items)) => {
            items
                .iter()
                .filter(|item| item.get("role").is_some() && !is_system_role(item.get("role")))
                .count()
                > 1
        }
        _ => false,
    }
}

fn first_conversation_content(request: &Value, protocol: &str) -> Option<Vec<u8>> {
    if protocol == "chat" {
        let messages = request.get("messages").and_then(Value::as_array)?;
        if let Some(message) = messages
            .iter()
            .find(|message| role_matches(message.get("role"), "user"))
        {
            return content_bytes(message.get("content"));
        }
        return messages
            .iter()
            .find(|message| !is_system_role(message.get("role")))
            .and_then(|message| content_bytes(message.get("content")));
    }

    match request.get("input")? {
        Value::String(text) => Some(text.as_bytes().to_vec()),
        Value::Array(items) => {
            if let Some(item) = items
                .iter()
                .find(|item| role_matches(item.get("role"), "user"))
            {
                return content_bytes(item.get("content").or_else(|| item.get("text")));
            }
            items.first().and_then(|item| {
                content_bytes(item.get("content").or_else(|| item.get("text")))
                    .or_else(|| serde_json::to_vec(item).ok())
            })
        }
        other => content_bytes(Some(other)),
    }
}

fn content_bytes(value: Option<&Value>) -> Option<Vec<u8>> {
    match value? {
        Value::String(text) => Some(text.as_bytes().to_vec()),
        Value::Array(items) => {
            let parts = items
                .iter()
                .filter_map(|item| {
                    item.as_str()
                        .or_else(|| item.get("text").and_then(Value::as_str))
                })
                .collect::<Vec<_>>();
            if parts.is_empty() {
                serde_json::to_vec(value?).ok()
            } else {
                Some(parts.join("\n").into_bytes())
            }
        }
        Value::Object(object) => object
            .get("text")
            .and_then(Value::as_str)
            .map(|text| text.as_bytes().to_vec())
            .or_else(|| serde_json::to_vec(value?).ok()),
        other => serde_json::to_vec(other).ok(),
    }
}

fn role_matches(value: Option<&Value>, expected: &str) -> bool {
    value
        .and_then(Value::as_str)
        .is_some_and(|role| role.eq_ignore_ascii_case(expected))
}

fn is_system_role(value: Option<&Value>) -> bool {
    role_matches(value, "system") || role_matches(value, "developer")
}

fn string_value(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn hash_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    encode_hex(&digest)
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    output
}

fn encode_base62(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| ID_ALPHABET[*byte as usize % ID_ALPHABET.len()] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn headers(user_agent: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::USER_AGENT,
            user_agent.parse().expect("valid test user agent"),
        );
        headers
    }

    #[test]
    fn reuses_content_session_for_chat_history_but_changes_task() {
        let registry = SessionRegistry::default();
        let client_headers = headers("codex_cli/1.2.3");
        let first = registry.resolve(
            &json!({
                "messages": [{"role":"user","content":"first question"}]
            }),
            &client_headers,
            "chat",
        );
        let second = registry.resolve(
            &json!({
                "messages": [
                    {"role":"user","content":"first question"},
                    {"role":"assistant","content":"answer"},
                    {"role":"user","content":"follow up"}
                ]
            }),
            &client_headers,
            "chat",
        );
        assert_eq!(first.key, second.key);
        assert_eq!(first.session_id, second.session_id);
        assert_eq!(first.chat_id, second.chat_id);
        assert_ne!(first.task_id, second.task_id);
    }

    #[test]
    fn reuses_content_session_for_responses_history() {
        let registry = SessionRegistry::default();
        let client_headers = headers("codex_cli/1.2.3");
        let first = registry.resolve(
            &json!({"input":"first question"}),
            &client_headers,
            "responses",
        );
        let second = registry.resolve(
            &json!({
                "input": [
                    {"role":"user","content":"first question"},
                    {"role":"assistant","content":"answer"},
                    {"role":"user","content":"follow up"}
                ]
            }),
            &client_headers,
            "responses",
        );
        assert_eq!(first.key, second.key);

        let other = registry.resolve(
            &json!({
                "input": [
                    {"role":"user","content":"different opening question"},
                    {"role":"assistant","content":"answer"},
                    {"role":"user","content":"follow up"}
                ]
            }),
            &client_headers,
            "responses",
        );
        assert_ne!(first.key, other.key);
    }

    #[test]
    fn explicit_fields_and_previous_response_take_precedence() {
        let registry = SessionRegistry::default();
        let client_headers = headers("codex_cli/1.2.3");
        let first = registry.resolve(
            &json!({"input":"first", "prompt_cache_key":"conversation-1"}),
            &client_headers,
            "responses",
        );
        let second = registry.resolve(
            &json!({"input":"completely different later input", "prompt_cache_key":"conversation-1"}),
            &client_headers,
            "responses",
        );
        assert_eq!(first.key, second.key);

        registry.remember_response("resp_cached", &first);
        let third = registry.resolve(
            &json!({"input":"next turn", "previous_response_id":"resp_cached"}),
            &client_headers,
            "responses",
        );
        assert_eq!(first.key, third.key);
    }

    #[test]
    fn separates_clients_and_uses_sticky_session_for_single_message_clients() {
        let registry = SessionRegistry::default();
        let codex = headers("codex_cli/1.2.3");
        let buddy = headers("WorkBuddy/2.0");
        let first = registry.resolve(
            &json!({
                "user": "local-user",
                "messages": [{"role":"user","content":"first message"}]
            }),
            &codex,
            "chat",
        );
        let next = registry.resolve(
            &json!({
                "user": "local-user",
                "messages": [{"role":"user","content":"second unrelated single message"}]
            }),
            &codex,
            "chat",
        );
        assert_eq!(first.key, next.key);

        let other_client = registry.resolve(
            &json!({
                "user": "local-user",
                "messages": [{"role":"user","content":"first message"}]
            }),
            &buddy,
            "chat",
        );
        assert_ne!(first.key, other_client.key);

        let other_user = registry.resolve(
            &json!({
                "user": "different-user",
                "messages": [{"role":"user","content":"first message"}]
            }),
            &buddy,
            "chat",
        );
        assert_ne!(other_client.key, other_user.key);
    }

    #[test]
    fn generates_expected_stable_identity_formats() {
        let first = SessionIdentity::from_key("stable-key".to_string());
        let second = SessionIdentity::from_key("stable-key".to_string());
        assert_eq!(first.session_id, second.session_id);
        assert_eq!(first.chat_id, second.chat_id);
        assert_ne!(first.task_id, second.task_id);
        assert!(first.session_id.starts_with("ses_"));
        assert_eq!(first.session_id.len(), 30);
        assert!(first.session_id[4..]
            .chars()
            .all(|character| character.is_ascii_alphanumeric()));
        assert_eq!(first.chat_id.len(), 32);
        assert!(first
            .chat_id
            .chars()
            .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_uppercase()));
        assert!(first.task_id.starts_with("msg_"));
        assert_eq!(first.task_id.len(), 30);
    }
}
