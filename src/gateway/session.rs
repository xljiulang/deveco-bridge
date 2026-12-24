use axum::http::{header, HeaderMap};
use rand::distributions::{Alphanumeric, DistString};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const RESPONSE_ID_LIMIT: usize = 4096;
const IDENTITY_LIMIT: usize = 4096;
const IDENTITY_TTL: Duration = Duration::from_secs(24 * 60 * 60);
const STICKY_LIMIT: usize = 1024;
const STICKY_TTL: Duration = Duration::from_secs(15 * 60);
const HISTORY_LIMIT: usize = 1024;
const HISTORY_TTL: Duration = Duration::from_secs(30 * 60);
const HISTORY_SUFFIX: usize = 8;
const MIN_OVERLAP: usize = 2;
static ID_SEQUENCE: Mutex<(u64, u64)> = Mutex::new((0, 0));

#[derive(Clone, Debug)]
pub(super) struct SessionIdentity {
    pub key: String,
    pub session_id: String,
    pub chat_id: String,
    pub project_id: String,
    pub task_id: String,
}

impl SessionIdentity {
    fn new(key: String, session_id: String) -> Self {
        let chat_digest = Sha256::digest(format!("chat:{key}").as_bytes());
        let chat_id = encode_hex(&chat_digest[..16]);
        let project_id = project_id_from_session_id(&session_id);
        let task_id = generate_prefixed_id("msg", false);
        Self {
            key,
            session_id,
            chat_id,
            project_id,
            task_id,
        }
    }
}

struct StickyEntry {
    key: String,
    last_seen: Instant,
}

struct IdentityEntry {
    session_id: String,
    last_seen: Instant,
}

struct HistoryEntry {
    scope: String,
    prefix_hash: String,
    suffix: VecDeque<String>,
    last_seen: Instant,
}

struct ConversationView {
    prefix_hash: Option<String>,
    message_hashes: Vec<String>,
    has_model_turn: bool,
}

impl ConversationView {
    fn is_single_message(&self) -> bool {
        !self.has_model_turn && self.message_hashes.len() == 1
    }

    fn suffix(&self) -> Vec<String> {
        let start = self.message_hashes.len().saturating_sub(HISTORY_SUFFIX);
        self.message_hashes[start..].to_vec()
    }
}

#[derive(Default)]
struct RegistryInner {
    response_keys: HashMap<String, String>,
    response_order: VecDeque<String>,
    sticky: HashMap<String, StickyEntry>,
    histories: HashMap<String, HistoryEntry>,
    identities: HashMap<String, IdentityEntry>,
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
        let client = client_namespace(headers);
        let user = string_value(request.get("user")).unwrap_or_default();
        let scope = hash_bytes(format!("scope\0{protocol}\0{client}\0{user}").as_bytes());
        let conversation = conversation_view(request, protocol);
        let key = self
            .explicit_key(request)
            .unwrap_or_else(|| self.fallback_key(&scope, &conversation));
        self.remember_history(scope, key.clone(), &conversation);
        let session_id = self.session_id_for_key(&key);
        SessionIdentity::new(key, session_id)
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

    fn fallback_key(&self, scope: &str, conversation: &ConversationView) -> String {
        if conversation.is_single_message() {
            if let Some(key) = self.get_sticky(scope) {
                return key;
            }
        }

        if let Some(key) = self.find_history_key(scope, conversation) {
            if conversation.is_single_message() {
                self.set_sticky(scope.to_string(), key.clone());
            }
            return key;
        }

        let key = conversation.prefix_hash.as_ref().map_or_else(
            || hash_bytes(format!("scope\0{scope}").as_bytes()),
            |prefix_hash| hash_bytes(format!("prefix\0{scope}\0{prefix_hash}").as_bytes()),
        );
        if conversation.is_single_message() {
            self.set_sticky(scope.to_string(), key.clone());
        }
        key
    }

    fn find_history_key(&self, scope: &str, conversation: &ConversationView) -> Option<String> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        prune_histories(&mut inner);
        if let Some(prefix_hash) = conversation.prefix_hash.as_deref() {
            let exact = inner
                .histories
                .iter()
                .filter(|(_, entry)| entry.scope == scope && entry.prefix_hash == prefix_hash)
                .max_by_key(|(_, entry)| entry.last_seen)
                .map(|(key, _)| key.clone());
            if exact.is_some() {
                return exact;
            }
        }

        let mut best: Option<(usize, Instant, String)> = None;
        for (key, entry) in &inner.histories {
            if entry.scope != scope {
                continue;
            }
            let overlap = longest_ordered_overlap(&entry.suffix, &conversation.message_hashes);
            if overlap < MIN_OVERLAP {
                continue;
            }
            if best.as_ref().is_none_or(|(current, last_seen, _)| {
                overlap > *current || (overlap == *current && entry.last_seen > *last_seen)
            }) {
                best = Some((overlap, entry.last_seen, key.clone()));
            }
        }
        best.map(|(_, _, key)| key)
    }

    fn remember_history(&self, scope: String, key: String, conversation: &ConversationView) {
        let prefix_hash = conversation.prefix_hash.clone().unwrap_or_default();
        let suffix = conversation.suffix();
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        prune_histories(&mut inner);
        inner.histories.insert(
            key,
            HistoryEntry {
                scope,
                prefix_hash,
                suffix: suffix.into(),
                last_seen: Instant::now(),
            },
        );
        while inner.histories.len() > HISTORY_LIMIT {
            let Some(oldest) = inner
                .histories
                .iter()
                .min_by_key(|(_, entry)| entry.last_seen)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            inner.histories.remove(&oldest);
        }
    }

    fn session_id_for_key(&self, key: &str) -> String {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        prune_identities(&mut inner);
        if let Some(entry) = inner.identities.get_mut(key) {
            entry.last_seen = Instant::now();
            return entry.session_id.clone();
        }
        let session_id = generate_prefixed_id("ses", true);
        inner.identities.insert(
            key.to_string(),
            IdentityEntry {
                session_id: session_id.clone(),
                last_seen: Instant::now(),
            },
        );
        while inner.identities.len() > IDENTITY_LIMIT {
            let Some(oldest) = inner
                .identities
                .iter()
                .min_by_key(|(_, entry)| entry.last_seen)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            inner.identities.remove(&oldest);
        }
        session_id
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

fn prune_histories(inner: &mut RegistryInner) {
    inner
        .histories
        .retain(|_, entry| entry.last_seen.elapsed() < HISTORY_TTL);
}

fn prune_identities(inner: &mut RegistryInner) {
    inner
        .identities
        .retain(|_, entry| entry.last_seen.elapsed() < IDENTITY_TTL);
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

fn conversation_view(request: &Value, protocol: &str) -> ConversationView {
    let entries = conversation_messages(request, protocol);
    let mut prefix_hashes = Vec::new();
    let mut message_hashes = Vec::with_capacity(entries.len());
    let mut has_model_turn = false;
    for (hash, model_generated) in entries {
        if !has_model_turn && !model_generated {
            prefix_hashes.push(hash.clone());
        }
        if model_generated {
            has_model_turn = true;
        }
        message_hashes.push(hash);
    }
    let prefix_hash = if prefix_hashes.is_empty() {
        None
    } else {
        Some(hash_bytes(prefix_hashes.join(":").as_bytes()))
    };
    ConversationView {
        prefix_hash,
        message_hashes,
        has_model_turn,
    }
}

fn conversation_messages(request: &Value, protocol: &str) -> Vec<(String, bool)> {
    if protocol == "chat" {
        let Some(messages) = request.get("messages").and_then(Value::as_array) else {
            return Vec::new();
        };
        return messages
            .iter()
            .filter_map(|message| {
                let role = message.get("role").and_then(Value::as_str)?;
                if is_system_role_name(role) {
                    return None;
                }
                let model_generated =
                    role_matches_str(role, "assistant") || role_matches_str(role, "function");
                Some((message_hash(role, message), model_generated))
            })
            .collect();
    }

    match request.get("input") {
        Some(Value::String(text)) => {
            let mut input = b"user\0".to_vec();
            input.extend_from_slice(text.as_bytes());
            vec![(hash_bytes(&input), false)]
        }
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| {
                let role = item.get("role").and_then(Value::as_str);
                let kind = item.get("type").and_then(Value::as_str);
                if role.is_some_and(is_system_role_name) {
                    return None;
                }
                let model_generated = role.is_some_and(|role| role_matches_str(role, "assistant"))
                    || kind.is_some_and(|kind| {
                        matches!(
                            kind,
                            "function_call" | "custom_tool_call" | "reasoning" | "tool_search_call"
                        )
                    });
                let label = role.or(kind).unwrap_or("unknown");
                Some((message_hash(label, item), model_generated))
            })
            .collect(),
        Some(other) => vec![(message_hash("unknown", other), false)],
        None => Vec::new(),
    }
}

fn message_hash(role: &str, message: &Value) -> String {
    let mut input = role.to_ascii_lowercase().into_bytes();
    input.push(0);
    let mut has_payload = false;
    if let Some(content) = content_bytes(message.get("content").or_else(|| message.get("text"))) {
        input.extend_from_slice(&content);
        has_payload = true;
    }
    for field in ["tool_calls", "tool_call_id", "name", "arguments"] {
        if let Some(value) = message.get(field) {
            input.push(0);
            if let Some(text) = value.as_str() {
                input.extend_from_slice(text.as_bytes());
            } else if let Ok(encoded) = serde_json::to_vec(value) {
                input.extend_from_slice(&encoded);
            }
            has_payload = true;
        }
    }
    if !has_payload {
        if let Ok(encoded) = serde_json::to_vec(message) {
            input.extend_from_slice(&encoded);
        }
    }
    hash_bytes(&input)
}

fn longest_ordered_overlap(previous: &VecDeque<String>, current: &[String]) -> usize {
    let previous = previous.iter().collect::<Vec<_>>();
    let mut best = 0usize;
    for previous_start in 0..previous.len() {
        for current_start in 0..current.len() {
            let mut length = 0usize;
            while previous_start + length < previous.len()
                && current_start + length < current.len()
                && previous[previous_start + length] == &current[current_start + length]
            {
                length += 1;
            }
            best = best.max(length);
        }
    }
    best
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

fn is_system_role_name(role: &str) -> bool {
    role_matches_str(role, "system") || role_matches_str(role, "developer")
}

fn role_matches_str(role: &str, expected: &str) -> bool {
    role.eq_ignore_ascii_case(expected)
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

fn generate_prefixed_id(prefix: &str, descending: bool) -> String {
    let timestamp_ms = chrono::Utc::now().timestamp_millis().max(0) as u64;
    let sequence = {
        let mut state = ID_SEQUENCE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.0 != timestamp_ms {
            state.0 = timestamp_ms;
            state.1 = 0;
        }
        state.1 = state.1.wrapping_add(1);
        state.1
    };
    let hex = encode_id_timestamp(timestamp_ms, sequence, descending);
    let random = Alphanumeric.sample_string(&mut rand::thread_rng(), 14);
    format!("{prefix}_{hex}{random}")
}

fn encode_id_timestamp(timestamp_ms: u64, sequence: u64, descending: bool) -> String {
    let value = timestamp_ms.wrapping_mul(4096).wrapping_add(sequence);
    let encoded = if descending { !value } else { value };
    format!("{:012x}", encoded & ((1u64 << 48) - 1))
}

fn project_id_from_session_id(session_id: &str) -> String {
    let digest = Sha256::digest(format!("project:{session_id}").as_bytes());
    encode_hex(&digest[..20])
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
                    {"role":"assistant","content":"different answer"},
                    {"role":"user","content":"different follow up"}
                ]
            }),
            &client_headers,
            "responses",
        );
        assert_ne!(first.key, other.key);
    }

    #[test]
    fn harness_prefix_separates_sessions_with_same_first_message() {
        let registry = SessionRegistry::default();
        let client_headers = headers(
            "deepseek-harness/0.2.2-rc.1 (+https://github.com/deepseek-ai/deepseek-harness)",
        );
        let first = registry.resolve(
            &json!({
                "messages": [
                    {"role":"system","content":"system prompt"},
                    {"role":"user","content":"你好"},
                    {"role":"user","content":"runtime context A"},
                    {"role":"user","content":"time A"},
                    {"role":"user","content":"你好了"}
                ]
            }),
            &client_headers,
            "chat",
        );
        let follow_up = registry.resolve(
            &json!({
                "messages": [
                    {"role":"system","content":"system prompt"},
                    {"role":"user","content":"你好"},
                    {"role":"user","content":"runtime context A"},
                    {"role":"user","content":"time A"},
                    {"role":"user","content":"你好了"},
                    {"role":"assistant","content":"answer"},
                    {"role":"user","content":"接下来做什么"}
                ]
            }),
            &client_headers,
            "chat",
        );
        assert_eq!(first.key, follow_up.key);
        assert_ne!(first.task_id, follow_up.task_id);

        let other_session = registry.resolve(
            &json!({
                "messages": [
                    {"role":"system","content":"system prompt"},
                    {"role":"user","content":"你好"},
                    {"role":"user","content":"runtime context B"},
                    {"role":"user","content":"time B"},
                    {"role":"user","content":"你好了"}
                ]
            }),
            &client_headers,
            "chat",
        );
        assert_ne!(first.key, other_session.key);
        assert_ne!(first.project_id, other_session.project_id);
    }

    #[test]
    fn compacted_history_recovers_session_by_recent_overlap() {
        let registry = SessionRegistry::default();
        let client_headers = headers("deepseek-harness/0.2.2-rc.1");
        let original = registry.resolve(
            &json!({
                "messages": [
                    {"role":"user","content":"u1"},
                    {"role":"assistant","content":"a1"},
                    {"role":"user","content":"u2"},
                    {"role":"assistant","content":"a2"},
                    {"role":"user","content":"u3"}
                ]
            }),
            &client_headers,
            "chat",
        );
        let compacted = registry.resolve(
            &json!({
                "messages": [
                    {"role":"assistant","content":"a2"},
                    {"role":"user","content":"u3"},
                    {"role":"assistant","content":"a3"},
                    {"role":"user","content":"u4"}
                ]
            }),
            &client_headers,
            "chat",
        );
        assert_eq!(original.key, compacted.key);

        let unrelated = registry.resolve(
            &json!({
                "messages": [
                    {"role":"assistant","content":"x"},
                    {"role":"user","content":"y"}
                ]
            }),
            &client_headers,
            "chat",
        );
        assert_ne!(original.key, unrelated.key);
    }

    #[test]
    fn overlap_chooses_longest_then_most_recent_candidate() {
        let registry = SessionRegistry::default();
        let client_headers = headers("deepseek-harness/0.2.2-rc.1");
        let longest = registry.resolve(
            &json!({
                "prompt_cache_key":"longest",
                "messages": [
                    {"role":"user","content":"common1"},
                    {"role":"user","content":"common2"},
                    {"role":"user","content":"common3"}
                ]
            }),
            &client_headers,
            "chat",
        );
        let shorter = registry.resolve(
            &json!({
                "prompt_cache_key":"shorter",
                "messages": [
                    {"role":"user","content":"common1"},
                    {"role":"user","content":"common2"}
                ]
            }),
            &client_headers,
            "chat",
        );
        let resolved = registry.resolve(
            &json!({
                "messages": [
                    {"role":"user","content":"summary"},
                    {"role":"user","content":"common1"},
                    {"role":"user","content":"common2"},
                    {"role":"user","content":"common3"}
                ]
            }),
            &client_headers,
            "chat",
        );
        assert_eq!(resolved.key, longest.key);
        assert_ne!(resolved.key, shorter.key);

        let older = registry.resolve(
            &json!({
                "prompt_cache_key":"older",
                "messages": [
                    {"role":"user","content":"tie1"},
                    {"role":"user","content":"tie2"}
                ]
            }),
            &client_headers,
            "chat",
        );
        std::thread::sleep(Duration::from_millis(2));
        let newer = registry.resolve(
            &json!({
                "prompt_cache_key":"newer",
                "messages": [
                    {"role":"user","content":"tie1"},
                    {"role":"user","content":"tie2"}
                ]
            }),
            &client_headers,
            "chat",
        );
        let tied = registry.resolve(
            &json!({
                "messages": [
                    {"role":"user","content":"different summary"},
                    {"role":"user","content":"tie1"},
                    {"role":"user","content":"tie2"}
                ]
            }),
            &client_headers,
            "chat",
        );
        assert_eq!(tied.key, newer.key);
        assert_ne!(tied.key, older.key);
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
    fn generates_official_timestamp_identity_formats() {
        let registry = SessionRegistry::default();
        let client_headers = headers("codex_cli/1.2.3");
        let request = json!({
            "messages": [{"role":"user","content":"stable conversation"}]
        });
        let before = chrono::Utc::now().timestamp_millis().max(0) as u64;
        let first = registry.resolve(&request, &client_headers, "chat");
        let second = registry.resolve(&request, &client_headers, "chat");
        let after = chrono::Utc::now().timestamp_millis().max(0) as u64;
        assert_eq!(first.session_id, second.session_id);
        assert_eq!(first.chat_id, second.chat_id);
        assert_eq!(first.project_id, second.project_id);
        assert_ne!(first.task_id, second.task_id);
        assert!(first.session_id.starts_with("ses_"));
        assert_eq!(first.session_id.len(), 30);
        assert!(first.session_id[4..16]
            .chars()
            .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_uppercase()));
        assert!(first.session_id[16..]
            .chars()
            .all(|character| character.is_ascii_alphanumeric()));
        assert_eq!(first.chat_id.len(), 32);
        assert!(first
            .chat_id
            .chars()
            .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_uppercase()));
        assert!(first.task_id.starts_with("msg_"));
        assert_eq!(first.task_id.len(), 30);
        assert!(first.task_id[4..16]
            .chars()
            .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_uppercase()));
        assert!(first.task_id[16..]
            .chars()
            .all(|character| character.is_ascii_alphanumeric()));
        assert_eq!(first.project_id.len(), 40);
        assert!(first
            .project_id
            .chars()
            .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_uppercase()));

        let modulus = 1u64 << 36;
        let session_timestamp = decode_id_timestamp(&first.session_id, true);
        let task_timestamp = decode_id_timestamp(&first.task_id, false);
        let before = before % modulus;
        let after = after % modulus;
        assert!(session_timestamp >= before && session_timestamp <= after);
        assert!(task_timestamp >= before && task_timestamp <= after);
    }

    #[test]
    fn same_millisecond_sequence_produces_distinct_timestamp_hex() {
        let first = encode_id_timestamp(1_798_090_000_000, 1, true);
        let second = encode_id_timestamp(1_798_090_000_000, 2, true);
        let task_first = encode_id_timestamp(1_798_090_000_000, 1, false);
        let task_second = encode_id_timestamp(1_798_090_000_000, 2, false);
        assert_ne!(first, second);
        assert_ne!(task_first, task_second);
    }

    #[test]
    fn derives_project_id_from_session_id() {
        let first = project_id_from_session_id("ses_one");
        let second = project_id_from_session_id("ses_one");
        let other = project_id_from_session_id("ses_two");
        assert_eq!(first, second);
        assert_ne!(first, other);
        assert_eq!(first.len(), 40);
        assert!(first
            .chars()
            .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_uppercase()));
    }

    fn decode_id_timestamp(value: &str, descending: bool) -> u64 {
        let encoded = u64::from_str_radix(&value[4..16], 16).unwrap();
        let decoded = if descending {
            (!encoded) & ((1u64 << 48) - 1)
        } else {
            encoded
        };
        decoded >> 12
    }
}
