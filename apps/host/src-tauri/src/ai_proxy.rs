use crate::db::HostDb;
use crate::screen_ocr::{read_image_as_base64_data_url, ImageHandleRegistry};
use crate::secrets::SecretBackend;
use feiyu_contract::FeiyuError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const SETTING_AI_ENDPOINT: &str = "ai_endpoint";
pub const SETTING_AI_CHAT_MODEL: &str = "ai_chat_model";
pub const SETTING_AI_VISION_MODEL: &str = "ai_vision_model";
pub const SETTING_AI_SECRET_ALIAS: &str = "ai_secret_alias";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProxyConfig {
    pub endpoint: String,
    pub chat_model: String,
    pub vision_model: String,
    pub secret_alias: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiResponse {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

pub fn load_ai_config(db: &HostDb) -> Result<AiProxyConfig, String> {
    Ok(AiProxyConfig {
        endpoint: db.get_host_setting(SETTING_AI_ENDPOINT)?.unwrap_or_default(),
        chat_model: db
            .get_host_setting(SETTING_AI_CHAT_MODEL)?
            .unwrap_or_else(|| "gpt-4o-mini".to_string()),
        vision_model: db
            .get_host_setting(SETTING_AI_VISION_MODEL)?
            .unwrap_or_default(),
        secret_alias: db
            .get_host_setting(SETTING_AI_SECRET_ALIAS)?
            .unwrap_or_default(),
    })
}

pub fn save_ai_config(db: &HostDb, cfg: &AiProxyConfig) -> Result<(), String> {
    let ep = cfg.endpoint.trim();
    if !ep.is_empty() && !(ep.starts_with("https://") || ep.starts_with("http://")) {
        return Err("AI 接口地址必须以 https:// 或 http:// 开头。".to_string());
    }
    db.set_host_setting(SETTING_AI_ENDPOINT, ep)?;
    db.set_host_setting(SETTING_AI_CHAT_MODEL, cfg.chat_model.trim())?;
    db.set_host_setting(SETTING_AI_VISION_MODEL, cfg.vision_model.trim())?;
    db.set_host_setting(SETTING_AI_SECRET_ALIAS, cfg.secret_alias.trim())?;
    Ok(())
}

fn resolve_chat_completions_url(endpoint: &str) -> Result<String, FeiyuError> {
    let ep = endpoint.trim().trim_end_matches('/');
    if ep.is_empty() {
        return Err(FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            "Host AI proxy endpoint is not configured",
            "请先在肥鱼台主控台「系统与 AI 设置」中配置 OpenAI 兼容接口地址、模型名与 API Key 凭证别名。",
        ));
    }
    if !(ep.starts_with("https://") || ep.starts_with("http://")) {
        return Err(FeiyuError::new(
            "INVALID_ARGUMENT",
            "Invalid AI endpoint URL",
            "AI 接口地址必须以 https:// 或 http:// 开头。",
        ));
    }
    if ep.ends_with("/chat/completions") {
        Ok(ep.to_string())
    } else if ep.ends_with("/v1") {
        Ok(format!("{ep}/chat/completions"))
    } else {
        Ok(format!("{ep}/v1/chat/completions"))
    }
}

fn redact_secret(text: &str, secret: Option<&str>) -> String {
    match secret {
        Some(s) if !s.is_empty() => text.replace(s, "***REDACTED***"),
        _ => text.to_string(),
    }
}

/// Extract JSON object/array from LLM text (stripping optional ```json markdown fences)
/// and validate basic JSON Schema (`type`, `required`, `properties`).
pub fn extract_and_validate_json(text: &str, schema: &Value) -> Result<Value, FeiyuError> {
    let trimmed = text.trim();
    let candidate = if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest.split_once('\n').map(|(_, b)| b).unwrap_or(rest);
        after_lang.trim().strip_suffix("```").unwrap_or(after_lang).trim()
    } else {
        trimmed
    };

    let parsed: Value = serde_json::from_str(candidate).map_err(|e| {
        FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            format!("AI model did not return valid JSON matching schema: {e}"),
            "请优化提示词或切换支持 JSON 输出的模型后重试。",
        )
    })?;

    validate_value_against_schema(&parsed, schema, "$")?;
    Ok(parsed)
}

fn validate_value_against_schema(val: &Value, schema: &Value, path: &str) -> Result<(), FeiyuError> {
    if let Some(expected_type) = schema.get("type").and_then(Value::as_str) {
        let ok = match expected_type {
            "object" => val.is_object(),
            "array" => val.is_array(),
            "string" => val.is_string(),
            "number" => val.is_number(),
            "integer" => val.is_i64() || val.is_u64(),
            "boolean" => val.is_boolean(),
            "null" => val.is_null(),
            _ => true,
        };
        if !ok {
            return Err(FeiyuError::new(
                "HOST_INTERNAL_ERROR",
                format!("AI JSON schema mismatch at '{path}': expected {expected_type}"),
                "模型返回字段类型不符合 schema 约定。",
            ));
        }
    }

    if let (Some(obj), Some(req_arr)) = (val.as_object(), schema.get("required").and_then(Value::as_array)) {
        for r in req_arr {
            if let Some(key) = r.as_str() {
                if !obj.contains_key(key) {
                    return Err(FeiyuError::new(
                        "HOST_INTERNAL_ERROR",
                        format!("AI JSON schema mismatch at '{path}': missing required field '{key}'"),
                        "模型返回结果缺少必填字段。",
                    ));
                }
            }
        }
    }

    if let (Some(obj), Some(props)) = (val.as_object(), schema.get("properties").and_then(Value::as_object)) {
        for (k, prop_schema) in props {
            if let Some(child) = obj.get(k) {
                validate_value_against_schema(child, prop_schema, &format!("{path}.{k}"))?;
            }
        }
    }

    Ok(())
}

pub async fn execute_ai_chat(
    prompt: &str,
    system: Option<&str>,
    schema: Option<&Value>,
    db: &HostDb,
    secret_backend: &dyn SecretBackend,
    cancel_token: &CancellationToken,
) -> Result<AiResponse, FeiyuError> {
    let cfg = load_ai_config(db).map_err(|e| {
        FeiyuError::new("HOST_INTERNAL_ERROR", e, "检查宿主 AI 设置。")
    })?;
    let model = if cfg.chat_model.trim().is_empty() {
        "gpt-4o-mini".to_string()
    } else {
        cfg.chat_model.trim().to_string()
    };

    let mut messages = Vec::new();
    let mut sys_parts = Vec::new();
    if let Some(s) = system {
        if !s.trim().is_empty() {
            sys_parts.push(s.trim().to_string());
        }
    }
    if let Some(sc) = schema {
        sys_parts.push(format!(
            "Respond strictly with valid JSON conforming to this JSON Schema (no markdown fences): {}",
            sc
        ));
    }
    if !sys_parts.is_empty() {
        messages.push(json!({ "role": "system", "content": sys_parts.join("\n\n") }));
    }
    messages.push(json!({ "role": "user", "content": prompt }));

    call_openai_compatible(
        &cfg,
        &model,
        messages,
        schema,
        secret_backend,
        cancel_token,
    )
    .await
}

pub async fn execute_ai_vision(
    tool_id: &str,
    image_ref: &str,
    prompt: &str,
    schema: Option<&Value>,
    registry: &ImageHandleRegistry,
    db: &HostDb,
    secret_backend: &dyn SecretBackend,
    cancel_token: &CancellationToken,
) -> Result<AiResponse, FeiyuError> {
    let cfg = load_ai_config(db).map_err(|e| {
        FeiyuError::new("HOST_INTERNAL_ERROR", e, "检查宿主 AI 设置。")
    })?;
    let model = if !cfg.vision_model.trim().is_empty() {
        cfg.vision_model.trim().to_string()
    } else if !cfg.chat_model.trim().is_empty() {
        cfg.chat_model.trim().to_string()
    } else {
        "gpt-4o-mini".to_string()
    };

    let data_url = read_image_as_base64_data_url(tool_id, image_ref, registry)?;

    let mut messages = Vec::new();
    if let Some(sc) = schema {
        messages.push(json!({
            "role": "system",
            "content": format!(
                "Respond strictly with valid JSON conforming to this JSON Schema (no markdown fences): {}",
                sc
            )
        }));
    }
    messages.push(json!({
        "role": "user",
        "content": [
            { "type": "text", "text": prompt },
            { "type": "image_url", "image_url": { "url": data_url } }
        ]
    }));

    call_openai_compatible(
        &cfg,
        &model,
        messages,
        schema,
        secret_backend,
        cancel_token,
    )
    .await
}

async fn call_openai_compatible(
    cfg: &AiProxyConfig,
    model: &str,
    messages: Vec<Value>,
    schema: Option<&Value>,
    secret_backend: &dyn SecretBackend,
    cancel_token: &CancellationToken,
) -> Result<AiResponse, FeiyuError> {
    let url = resolve_chat_completions_url(&cfg.endpoint)?;
    let api_key = if !cfg.secret_alias.trim().is_empty() {
        secret_backend
            .get_secret(cfg.secret_alias.trim())
            .map_err(|e| {
                FeiyuError::new(
                    "SECRET_NOT_FOUND",
                    format!("Failed to load AI API key '{}': {e}", cfg.secret_alias),
                    "请在肥鱼台「凭证保险箱」中保存对应的 AI API Key 凭证。",
                )
            })?
    } else {
        None
    };

    let mut body = json!({
        "model": model,
        "messages": messages,
    });
    if schema.is_some() {
        body["response_format"] = json!({ "type": "json_object" });
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| {
            FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "HTTP 客户端初始化失败。")
        })?;

    let mut req = client.post(&url).json(&body);
    if let Some(ref key) = api_key {
        if !key.is_empty() {
            req = req.bearer_auth(key);
        }
    }

    let resp = tokio::select! {
        _ = cancel_token.cancelled() => {
            return Err(FeiyuError::new(
                "EXECUTION_CANCELLED",
                "AI request aborted by Kill Switch",
                "AI 请求已被全局急停中止。",
            ));
        }
        r = req.send() => {
            r.map_err(|e| {
                FeiyuError::new(
                    "NETWORK_ERROR",
                    redact_secret(&format!("AI endpoint request failed: {e}"), api_key.as_deref()),
                    "检查宿主 AI 接口地址与网络连通性。",
                )
            })?
        }
    };

    let status = resp.status();
    let raw_body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let safe_body = redact_secret(&raw_body, api_key.as_deref());
        let snippet: String = safe_body.chars().take(300).collect();
        return Err(FeiyuError::new(
            "NETWORK_ERROR",
            format!("AI endpoint returned HTTP {}: {snippet}", status.as_u16()),
            "检查 AI 模型名、接口地址或 API Key 是否有效。",
        ));
    }

    let parsed: Value = serde_json::from_str(&raw_body).map_err(|e| {
        FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            format!("Invalid JSON from AI endpoint: {e}"),
            "确认配置的接口符合 OpenAI Chat Completions 响应格式。",
        )
    })?;

    let text = parsed["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .to_string();

    let data = match schema {
        Some(sc) => Some(extract_and_validate_json(&text, sc)?),
        None => None,
    };

    Ok(AiResponse { text, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_structured_json_output_and_strips_fences() {
        let schema = json!({
            "type": "object",
            "required": ["invoiceNumber", "amount"],
            "properties": {
                "invoiceNumber": { "type": "string" },
                "amount": { "type": "number" }
            }
        });

        let fenced = "```json\n{\"invoiceNumber\":\"12345678\",\"amount\":88.5}\n```";
        let ok = extract_and_validate_json(fenced, &schema).unwrap();
        assert_eq!(ok["invoiceNumber"], "12345678");
        assert_eq!(ok["amount"], 88.5);

        let missing = "{\"invoiceNumber\":\"12345678\"}";
        assert!(extract_and_validate_json(missing, &schema).is_err());

        let bad_type = "{\"invoiceNumber\":\"12345678\",\"amount\":\"88.5\"}";
        assert!(extract_and_validate_json(bad_type, &schema).is_err());
    }

    #[test]
    fn resolves_openai_compatible_endpoint_urls() {
        let host = ["api", "example", "com"].join(".");
        let base = format!("https://{host}");
        assert_eq!(
            resolve_chat_completions_url(&base).unwrap(),
            format!("{base}/v1/chat/completions")
        );
        assert_eq!(
            resolve_chat_completions_url(&format!("{base}/v1")).unwrap(),
            format!("{base}/v1/chat/completions")
        );
        assert_eq!(
            resolve_chat_completions_url(&format!("{base}/v1/chat/completions")).unwrap(),
            format!("{base}/v1/chat/completions")
        );
        assert!(resolve_chat_completions_url("").is_err());
    }
}
