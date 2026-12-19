use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

pub const CONTRACT_V1_JSON: &str = include_str!("../../../spec/contract.v1.json");
pub const API_VERSION_V1: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RiskLevel {
    Green,
    Yellow,
    Red,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeiyuError {
    pub code: String,
    pub message: String,
    pub hint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix_command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<Value>,
}

impl FeiyuError {
    pub fn new(
        code: impl Into<String>,
        message: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            hint: hint.into(),
            fix_command: None,
            context: None,
        }
    }

    pub fn with_fix_command(mut self, cmd: impl Into<String>) -> Self {
        self.fix_command = Some(cmd.into());
        self
    }

    pub fn with_context(mut self, ctx: Value) -> Self {
        self.context = Some(ctx);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub api_version: u32,
    pub min_host_version: String,
    pub platforms: Vec<String>,
    pub entry: EntryConfig,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub triggers: Vec<TriggerSpec>,
    #[serde(default)]
    pub requires: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryConfig {
    pub logic: String,
    pub view: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerSpec {
    #[serde(rename = "type")]
    pub trigger_type: String,
    pub handler: String,
    #[serde(default)]
    pub keys: Option<String>,
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default)]
    pub dir: Option<String>,
    #[serde(default)]
    pub glob: Option<String>,
    #[serde(default)]
    pub expr: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContractSpec {
    pub api_version: u32,
    pub min_host_version: String,
    pub forbidden_web_apis: Vec<ForbiddenApiRule>,
    pub modules: Vec<ModuleSpec>,
    pub errors: Vec<ErrorSpec>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForbiddenApiRule {
    pub pattern: String,
    pub name: String,
    pub replacement: String,
    pub code: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleSpec {
    pub name: String,
    pub description: String,
    pub methods: Vec<MethodSpec>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MethodSpec {
    pub name: String,
    pub risk: RiskLevel,
    pub permission: Option<String>,
    pub description: String,
    pub params_type: String,
    pub return_type: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorSpec {
    pub code: String,
    pub summary: String,
    pub hint: String,
    pub fix_command: Option<String>,
}

pub fn load_contract_v1() -> ContractSpec {
    serde_json::from_str(CONTRACT_V1_JSON).expect("embedded spec/contract.v1.json must be valid")
}

/// Hardcoded risk classification enforced by the host.
/// Unknown permissions default to Red (fail-closed).
pub fn classify_permission_risk(permission: &str) -> RiskLevel {
    match permission {
        "fs:pick" | "fs:save" | "storage:kv" | "clipboard:write" | "sys:notify"
        | "sys:openExternal" => RiskLevel::Green,
        "clipboard:read" | "screen:capture" | "ocr:recognize" | "hotkey" | "trigger:hotkey" => {
            RiskLevel::Yellow
        }
        p if p.starts_with("http:request:")
            || p.starts_with("browser:interact:")
            || p.starts_with("secret:use:")
            || p.starts_with("mcp:call:")
            || p == "ai:chat"
            || p == "ai:vision" =>
        {
            RiskLevel::Red
        }
        _ => RiskLevel::Red,
    }
}

fn has_suspicious_raw_encoding(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.contains('\\')
        || lower.contains("%2e")
        || lower.contains("%2f")
        || lower.contains("%5c")
        || lower.contains("/../")
        || lower.ends_with("/..")
        || lower.contains("/./")
}

/// Strictly match a concrete URL against a prefix/wildcard allowlist pattern using standard URL parsing.
/// Enforces exact scheme, host, and port equality, rejects userinfo and encoded traversal (`%2e`, `%2f`, `..`),
/// and matches against the normalized URL path.
pub fn url_matches_pattern(url_str: &str, pattern: &str) -> bool {
    if has_suspicious_raw_encoding(url_str) || has_suspicious_raw_encoding(pattern) {
        return false;
    }

    let parsed_url = match Url::parse(url_str) {
        Ok(u) => u,
        Err(_) => return false,
    };
    if !matches!(parsed_url.scheme(), "http" | "https") {
        return false;
    }
    if !parsed_url.username().is_empty() || parsed_url.password().is_some() {
        return false;
    }

    let (is_wildcard, pat_base) = match pattern.strip_suffix('*') {
        Some(prefix) => (true, prefix),
        None => (false, pattern),
    };
    // Reject extra wildcards in host/path
    if pat_base.contains('*') {
        return false;
    }

    let parsed_pat = match Url::parse(pat_base) {
        Ok(u) => u,
        Err(_) => return false,
    };
    if !matches!(parsed_pat.scheme(), "http" | "https") {
        return false;
    }
    if !parsed_pat.username().is_empty() || parsed_pat.password().is_some() {
        return false;
    }

    // Strict origin match: scheme + host + effective port
    if parsed_url.scheme() != parsed_pat.scheme() {
        return false;
    }
    match (parsed_url.host_str(), parsed_pat.host_str()) {
        (Some(u_host), Some(p_host)) if u_host.eq_ignore_ascii_case(p_host) => {}
        _ => return false,
    }
    if parsed_url.port_or_known_default() != parsed_pat.port_or_known_default() {
        return false;
    }

    let url_path = parsed_url.path();
    let pat_path = parsed_pat.path();

    if is_wildcard {
        url_path.starts_with(pat_path)
    } else {
        url_path == pat_path && parsed_url.query() == parsed_pat.query()
    }
}

/// Validate that a tool ID follows reverse-DNS format (e.g. `com.example.invoice-autofill`).
pub fn is_valid_tool_id(id: &str) -> bool {
    let re = regex::Regex::new(r"^[a-z][a-z0-9-]*(\.[a-z0-9-]+)+$").unwrap();
    re.is_match(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_embedded_contract() {
        let spec = load_contract_v1();
        assert_eq!(spec.api_version, 1);
        assert!(!spec.modules.is_empty());
        assert!(!spec.errors.is_empty());
    }

    #[test]
    fn classifies_risk_levels_fail_closed() {
        assert_eq!(classify_permission_risk("storage:kv"), RiskLevel::Green);
        assert_eq!(classify_permission_risk("ocr:recognize"), RiskLevel::Yellow);
        assert_eq!(
            classify_permission_risk("http:request:https://oa.example.com/api/*"),
            RiskLevel::Red
        );
        assert_eq!(
            classify_permission_risk("secret:use:oa_token"),
            RiskLevel::Red
        );
        assert_eq!(classify_permission_risk("unknown:cap"), RiskLevel::Red);
    }

    #[test]
    fn matches_url_patterns_strictly() {
        let pat = "https://oa.example.com/api/*";
        let ok_url = ["https://oa.example.com", "/api/items"].concat();
        let bad_path = ["https://oa.example.com", "/other/items"].concat();
        let host_suffix_bypass = ["https://oa.example.com", ".example.org/api/items"].concat();
        let port_mismatch = ["https://oa.example.com", ":8443/api/items"].concat();
        let scheme_mismatch = ["http://oa.example.com", "/api/items"].concat();
        let userinfo = ["https://oa.example.com", "@", "oa.example.com", "/api/items"].concat();
        let dot_traversal = ["https://oa.example.com", "/api/../admin"].concat();
        let encoded_traversal = ["https://oa.example.com", "/api/%2e%2e/admin"].concat();

        assert!(url_matches_pattern(&ok_url, pat));
        assert!(!url_matches_pattern(&bad_path, pat));
        assert!(!url_matches_pattern(&host_suffix_bypass, pat));
        assert!(!url_matches_pattern(&port_mismatch, pat));
        assert!(!url_matches_pattern(&scheme_mismatch, pat));
        assert!(!url_matches_pattern(&userinfo, pat));
        assert!(!url_matches_pattern(&dot_traversal, pat));
        assert!(!url_matches_pattern(&encoded_traversal, pat));
    }
}
