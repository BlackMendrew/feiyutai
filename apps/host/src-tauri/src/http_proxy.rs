use crate::db::HostDb;
use crate::secrets::{redact_secrets, resolve_secret_templates, SecretBackend};
use feiyu_contract::{url_matches_pattern, FeiyuError};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::time::Duration;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRequestParams {
    pub url: String,
    #[serde(default = "default_method")]
    pub method: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub query: HashMap<String, String>,
    #[serde(default)]
    pub body: Option<Value>,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
}

fn default_method() -> String {
    "GET".to_string()
}

fn default_timeout_ms() -> u64 {
    15_000
}

pub async fn execute_http_request(
    params: HttpRequestParams,
    granted_permissions: &HashSet<String>,
    db: &HostDb,
    secret_backend: &dyn SecretBackend,
) -> Result<Value, FeiyuError> {
    // 0. Build final URL with query parameters appended BEFORE allowlist & secret domain checks
    let mut final_url = reqwest::Url::parse(&params.url).map_err(|e| {
        FeiyuError::new(
            "INVALID_ARGUMENT",
            format!("Invalid URL '{}': {e}", params.url),
            "Provide a valid http:// or https:// URL.",
        )
    })?;
    if !params.query.is_empty() {
        let mut pairs = final_url.query_pairs_mut();
        for (k, v) in &params.query {
            pairs.append_pair(k, v);
        }
    }
    let final_url_str = final_url.as_str().to_string();

    // 1. Enforce URL prefix allowlist from granted permissions against the final URL
    let url_allowed = granted_permissions.iter().any(|p| {
        p.strip_prefix("http:request:")
            .map(|pat| url_matches_pattern(&final_url_str, pat))
            .unwrap_or(false)
    });
    if !url_allowed {
        return Err(FeiyuError::new(
            "URL_NOT_ALLOWED",
            format!("URL '{final_url_str}' is not covered by granted http:request permissions"),
            "请在 manifest.json 中声明精确覆盖该 URL 的 `http:request:<urlPrefix>` 权限。",
        ));
    }

    let method = Method::from_str(&params.method.to_ascii_uppercase()).map_err(|_| {
        FeiyuError::new(
            "INVALID_ARGUMENT",
            format!("Unsupported HTTP method '{}'", params.method),
            "Use GET, POST, PUT, PATCH, or DELETE.",
        )
    })?;

    // 2. Resolve {{secret:alias}} in headers and body with strict domain binding check
    let mut injected_secrets = Vec::new();
    let mut header_map = HeaderMap::new();
    for (k, v) in &params.headers {
        let (resolved_v, mut used) =
            resolve_secret_templates(v, &final_url_str, granted_permissions, db, secret_backend)?;
        injected_secrets.append(&mut used);
        let h_name = HeaderName::from_str(k).map_err(|e| {
            FeiyuError::new("INVALID_ARGUMENT", format!("Invalid header name '{k}': {e}"), "Check header names.")
        })?;
        let h_val = HeaderValue::from_str(&resolved_v).map_err(|e| {
            FeiyuError::new("INVALID_ARGUMENT", format!("Invalid header value for '{k}': {e}"), "Check header values.")
        })?;
        header_map.insert(h_name, h_val);
    }

    let resolved_body: Option<String> = match &params.body {
        Some(Value::String(s)) => {
            let (res, mut used) =
                resolve_secret_templates(s, &final_url_str, granted_permissions, db, secret_backend)?;
            injected_secrets.append(&mut used);
            Some(res)
        }
        Some(other) => {
            let serialized = serde_json::to_string(other).map_err(|e| {
                FeiyuError::new("INVALID_ARGUMENT", e.to_string(), "Body must be valid JSON.")
            })?;
            let (res, mut used) = resolve_secret_templates(
                &serialized,
                &final_url_str,
                granted_permissions,
                db,
                secret_backend,
            )?;
            injected_secrets.append(&mut used);
            Some(res)
        }
        None => None,
    };

    // 3. Disable redirects to prevent cross-domain secret leakage on 30x redirects
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_millis(params.timeout_ms.clamp(500, 60_000)))
        .build()
        .map_err(|e| FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "HTTP client init failed."))?;

    let mut req = client.request(method, final_url).headers(header_map);
    if let Some(body_str) = resolved_body {
        if !params.headers.keys().any(|k| k.eq_ignore_ascii_case("content-type"))
            && params.body.as_ref().is_some_and(|b| !b.is_string())
        {
            req = req.header("content-type", "application/json");
        }
        req = req.body(body_str);
    }

    let resp = req.send().await.map_err(|e| {
        if e.is_timeout() {
            FeiyuError::new("TIMEOUT", e.to_string(), "Increase timeoutMs or check network connectivity.")
        } else {
            FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Check URL and network reachability.")
        }
    })?;

    let status = resp.status().as_u16();
    let ok = resp.status().is_success();
    let mut resp_headers = serde_json::Map::new();
    for (k, v) in resp.headers() {
        if let Ok(s) = v.to_str() {
            resp_headers.insert(
                k.as_str().to_string(),
                Value::String(redact_secrets(s, &injected_secrets)),
            );
        }
    }

    let raw_text = resp.text().await.unwrap_or_default();
    let safe_text = redact_secrets(&raw_text, &injected_secrets);
    let safe_data = serde_json::from_str::<Value>(&safe_text).unwrap_or(Value::Null);

    Ok(json!({
        "status": status,
        "ok": ok,
        "headers": resp_headers,
        "data": safe_data,
        "text": safe_text
    }))
}
