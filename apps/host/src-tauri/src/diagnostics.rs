use chrono::Utc;
use feiyu_contract::FeiyuError;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

const MAX_TRACE_ENTRIES: usize = 20;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcTraceEntry {
    pub timestamp: String,
    pub api: String,
    pub duration_ms: u64,
    pub ok: bool,
    pub params_summary: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
}

#[derive(Default)]
pub struct DiagnosticsStore {
    traces: Mutex<HashMap<String, VecDeque<IpcTraceEntry>>>,
}

impl DiagnosticsStore {
    pub fn record(&self, window_label: &str, entry: IpcTraceEntry) {
        if let Ok(mut map) = self.traces.lock() {
            let queue = map.entry(window_label.to_string()).or_default();
            if queue.len() >= MAX_TRACE_ENTRIES {
                queue.pop_front();
            }
            queue.push_back(entry);
        }
    }

    pub fn get_traces(&self, window_label: &str) -> Vec<IpcTraceEntry> {
        self.traces
            .lock()
            .ok()
            .and_then(|m| m.get(window_label).map(|q| q.iter().cloned().collect()))
            .unwrap_or_default()
    }

    pub fn clear(&self, window_label: &str) {
        if let Ok(mut map) = self.traces.lock() {
            map.remove(window_label);
        }
    }
}

/// Recursively scrub sensitive keys (authorization, cookie, secret, token, password)
/// before storing in diagnostic traces.
pub fn sanitize_json_for_trace(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut clean = serde_json::Map::new();
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                if lower.contains("authorization")
                    || lower.contains("cookie")
                    || lower.contains("secret")
                    || lower.contains("token")
                    || lower.contains("password")
                {
                    clean.insert(k.clone(), Value::String("***".to_string()));
                } else {
                    clean.insert(k.clone(), sanitize_json_for_trace(v));
                }
            }
            Value::Object(clean)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(sanitize_json_for_trace).collect()),
        Value::String(s) => {
            if s.len() > 200 {
                Value::String(format!("{}... ({} chars)", &s[..200], s.len()))
            } else {
                Value::String(s.clone())
            }
        }
        other => other.clone(),
    }
}

pub fn build_diagnostic_markdown(
    tool_id: &str,
    tool_version: &str,
    host_version: &str,
    traces: &[IpcTraceEntry],
    last_error: Option<&FeiyuError>,
    known_secrets: &[String],
) -> String {
    let redacted_error = last_error.map(|err| {
        let mut e = err.clone();
        e.message = crate::secrets::redact_secrets(&e.message, known_secrets);
        e.hint = crate::secrets::redact_secrets(&e.hint, known_secrets);
        e
    });
    let payload = serde_json::json!({
        "generatedAt": Utc::now().to_rfc3339(),
        "environment": {
            "toolId": tool_id,
            "toolVersion": tool_version,
            "hostVersion": host_version,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH
        },
        "lastError": redacted_error,
        "recentIpcTraces": traces
    });
    let serialized = serde_json::to_string_pretty(&payload).unwrap_or_default();
    let safe_json = crate::secrets::redact_secrets(&serialized, known_secrets);
    format!(
        "## 肥鱼台工具诊断包（已自动脱敏）\n\n```json\n{}\n```\n",
        safe_json
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redacts_sensitive_fields_in_trace_summary() {
        let sample_url = ["https://oa.example.com", "/api/items"].concat();
        let raw = json!({
            "url": sample_url,
            "headers": {
                "Authorization": "Bearer super_secret",
                "Cookie": "sid=abc",
                "Content-Type": "application/json"
            }
        });
        let sanitized = sanitize_json_for_trace(&raw);
        assert_eq!(sanitized["headers"]["Authorization"], "***");
        assert_eq!(sanitized["headers"]["Cookie"], "***");
        assert_eq!(sanitized["headers"]["Content-Type"], "application/json");
    }

    #[test]
    fn redacts_loaded_secrets_from_last_error_in_diagnostics() {
        let err = FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            "upstream rejected token=sk-live-secret-998877",
            "retry later",
        );
        let md = build_diagnostic_markdown(
            "com.example.demo",
            "1.0.0",
            "0.1.0",
            &[],
            Some(&err),
            &["sk-live-secret-998877".to_string()],
        );
        assert!(!md.contains("sk-live-secret-998877"));
        assert!(md.contains("***"));
    }
}
