mod bundle_manager;
mod db;
mod diagnostics;
mod fs_excel;
mod http_proxy;
mod secrets;

use bundle_manager::{inspect_bundle_for_import, install_verified_bundle, BundleImportPreview};
use chrono::Utc;
use db::{HostDb, InstalledToolRecord, SecretBindingRecord};
use diagnostics::{build_diagnostic_markdown, sanitize_json_for_trace, DiagnosticsStore, IpcTraceEntry};
use feiyu_bundle::TrustedAuthorKey;
use feiyu_contract::{FeiyuError, API_VERSION_V1};
use fs_excel::{
    pick_files_dialog, read_excel_or_csv, save_excel_dialog, save_file_dialog, ExcelSheetIn,
    FileHandleRegistry,
};
use http_proxy::{execute_http_request, HttpRequestParams};
use secrets::{OsKeyringBackend, SecretBackend};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::http::{header::CONTENT_TYPE, Response, StatusCode};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use uuid::Uuid;

const FEIYU_CSS: &str = include_str!("../../ui/feiyu.css");
const TOOL_SHELL_HTML: &str = include_str!("../../ui/tool-shell.html");
const TOOL_SHELL_JS: &str = include_str!("../../ui/tool-shell.js");

/// Initialization script injected into every tool WebView (all frames) to enforce
/// storage isolation by blocking browser-native storage APIs (Section 10.2).
const TOOL_SANDBOX_INIT_SCRIPT: &str = r#"
(() => {
  const blocked = (name) => () => {
    throw new Error(`Feiyutai sandbox forbids '${name}'. Use FeiyuHost.storage instead.`);
  };
  for (const prop of ['localStorage', 'sessionStorage', 'indexedDB']) {
    try {
      Object.defineProperty(window, prop, {
        configurable: false,
        get: blocked(prop),
      });
    } catch {}
  }
  try {
    Object.defineProperty(document, 'cookie', {
      configurable: false,
      get: () => '',
      set: blocked('document.cookie'),
    });
  } catch {}
})();
"#;

#[derive(Debug, Clone)]
pub struct VerifiedToolContext {
    pub tool_id: String,
    pub tool_name: String,
    pub version: String,
    pub fingerprint: String,
    pub granted_permissions: HashSet<String>,
}

pub struct HostState {
    pub db: Arc<HostDb>,
    pub tools_root: PathBuf,
    pub window_contexts: Mutex<HashMap<String, VerifiedToolContext>>,
    pub file_handles: FileHandleRegistry,
    pub diagnostics: DiagnosticsStore,
    pub secret_backend: Arc<dyn SecretBackend>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostInfo {
    pub host_version: &'static str,
    pub api_version: u32,
    pub os: &'static str,
    pub arch: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvokeRequest {
    pub module: String,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

fn ensure_main_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Host management API is restricted to the main window.".to_string());
    }
    Ok(())
}

// --- Main Host Dashboard Commands ---

#[tauri::command]
fn host_info() -> HostInfo {
    HostInfo {
        host_version: env!("CARGO_PKG_VERSION"),
        api_version: API_VERSION_V1,
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
    }
}

#[tauri::command]
fn pick_fyt_file(window: WebviewWindow) -> Result<Option<String>, String> {
    ensure_main_window(&window)?;
    let path = rfd::FileDialog::new()
        .set_title("选择肥鱼台工具包（.fyt）")
        .add_filter("Feiyutai Bundle", &["fyt"])
        .pick_file();
    Ok(path.map(|p| p.display().to_string()))
}

#[tauri::command]
fn pick_trust_file(window: WebviewWindow) -> Result<Option<String>, String> {
    ensure_main_window(&window)?;
    let path = rfd::FileDialog::new()
        .set_title("选择团队信任公钥配置（team-trust.json）")
        .add_filter("JSON", &["json"])
        .pick_file();
    Ok(path.map(|p| p.display().to_string()))
}

#[tauri::command]
fn inspect_bundle(
    window: WebviewWindow,
    state: State<'_, HostState>,
    fyt_path: String,
) -> Result<BundleImportPreview, String> {
    ensure_main_window(&window)?;
    inspect_bundle_for_import(Path::new(&fyt_path), &state.db)
}

#[tauri::command]
fn install_bundle(
    window: WebviewWindow,
    state: State<'_, HostState>,
    fyt_path: String,
    approved_permissions: Vec<String>,
) -> Result<InstalledToolRecord, String> {
    ensure_main_window(&window)?;
    install_verified_bundle(
        Path::new(&fyt_path),
        &approved_permissions,
        &state.tools_root,
        &state.db,
    )
}

#[tauri::command]
fn list_tools(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<Vec<InstalledToolRecord>, String> {
    ensure_main_window(&window)?;
    state.db.list_installed_tools()
}

#[tauri::command]
fn uninstall_tool(
    window: WebviewWindow,
    state: State<'_, HostState>,
    tool_id: String,
) -> Result<(), String> {
    ensure_main_window(&window)?;
    if !feiyu_contract::is_valid_tool_id(&tool_id) {
        return Err(format!("Invalid tool id '{tool_id}'"));
    }
    if state.db.get_installed_tool(&tool_id)?.is_some() {
        let safe_dir = state.tools_root.join(&tool_id);
        if safe_dir.exists() && safe_dir.starts_with(&state.tools_root) {
            let _ = fs::remove_dir_all(&safe_dir);
        }
    }
    state.file_handles.clear_tool(&tool_id);
    state.db.remove_installed_tool(&tool_id)
}

#[tauri::command]
fn import_team_trust(
    window: WebviewWindow,
    state: State<'_, HostState>,
    file_path: String,
) -> Result<usize, String> {
    ensure_main_window(&window)?;
    let raw = fs::read_to_string(&file_path).map_err(|e| e.to_string())?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let keys: Vec<TrustedAuthorKey> = if val.is_array() {
        serde_json::from_value(val).map_err(|e| e.to_string())?
    } else if let Some(arr) = val.get("trustedKeys") {
        serde_json::from_value(arr.clone()).map_err(|e| e.to_string())?
    } else {
        return Err("Invalid team-trust.json format: expected array or { trustedKeys: [...] }".into());
    };
    state.db.upsert_team_trust_keys(&keys)
}

#[tauri::command]
fn list_team_trust(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<Vec<TrustedAuthorKey>, String> {
    ensure_main_window(&window)?;
    Ok(state.db.load_trust_store()?.trusted_keys)
}

#[tauri::command]
fn save_secret(
    window: WebviewWindow,
    state: State<'_, HostState>,
    alias: String,
    value: String,
    url_pattern: String,
) -> Result<(), String> {
    ensure_main_window(&window)?;
    let alias_trimmed = alias.trim();
    if alias_trimmed.is_empty()
        || !alias_trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("凭证别名仅支持字母、数字、下划线和短横线。".into());
    }
    if !(url_pattern.starts_with("https://") || url_pattern.starts_with("http://")) {
        return Err("绑定域名模式必须以 https:// 或 http:// 开头，例如 https://oa.example.com/*".into());
    }
    state.secret_backend.set_secret(alias_trimmed, &value)?;
    state.db.upsert_secret_binding(alias_trimmed, &url_pattern)?;
    Ok(())
}

#[tauri::command]
fn list_secrets(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<Vec<SecretBindingRecord>, String> {
    ensure_main_window(&window)?;
    state.db.list_secret_bindings()
}

#[tauri::command]
fn delete_secret(
    window: WebviewWindow,
    state: State<'_, HostState>,
    alias: String,
) -> Result<(), String> {
    ensure_main_window(&window)?;
    state.secret_backend.delete_secret(&alias)?;
    state.db.delete_secret_binding(&alias)?;
    Ok(())
}

fn is_allowed_tool_navigation(url: &tauri::Url, allowed_tool_id: &str) -> bool {
    let is_feiyu_origin = (url.scheme() == "feiyu" && url.host_str() == Some("localhost"))
        || (url.scheme() == "http" && url.host_str() == Some("feiyu.localhost"));
    if !is_feiyu_origin {
        return false;
    }
    let path = url.path().trim_start_matches('/');
    if path == "kit/tool-shell.html" {
        return url
            .query_pairs()
            .any(|(k, v)| k == "toolId" && v == allowed_tool_id);
    }
    if let Some(rest) = path.strip_prefix("tool/") {
        let mut parts = rest.splitn(2, '/');
        let target_tool_id = parts.next().unwrap_or("");
        let rel = parts.next().unwrap_or("");
        return target_tool_id == allowed_tool_id && is_safe_rel_path(rel);
    }
    false
}

#[tauri::command]
fn launch_tool(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, HostState>,
    tool_id: String,
) -> Result<String, String> {
    ensure_main_window(&window)?;
    if !feiyu_contract::is_valid_tool_id(&tool_id) {
        return Err(format!("Invalid tool id '{tool_id}'"));
    }
    let tool = state
        .db
        .get_installed_tool(&tool_id)?
        .ok_or_else(|| format!("Tool '{tool_id}' is not installed."))?;

    let win_label = format!("tool-{}", Uuid::new_v4().simple());
    let ctx = VerifiedToolContext {
        tool_id: tool.id.clone(),
        tool_name: tool.name.clone(),
        version: tool.version.clone(),
        fingerprint: tool.fingerprint.clone(),
        granted_permissions: tool.granted_permissions.iter().cloned().collect(),
    };
    state
        .window_contexts
        .lock()
        .map_err(|_| "Context lock poisoned".to_string())?
        .insert(win_label.clone(), ctx);

    #[cfg(target_os = "windows")]
    let origin = "http://feiyu.localhost";
    #[cfg(not(target_os = "windows"))]
    let origin = "feiyu://localhost";

    let entry_url = if tool.has_custom_view {
        format!("{origin}/tool/{}/index.html", tool.id)
    } else {
        format!("{origin}/kit/tool-shell.html?toolId={}", tool.id)
    };
    let parsed_url: tauri::Url = entry_url.parse().map_err(|e| format!("Invalid tool URL: {e}"))?;

    let label_for_close = win_label.clone();
    let app_for_close = app.clone();
    let allowed_tool_id = tool.id.clone();

    let builder = WebviewWindowBuilder::new(&app, &win_label, WebviewUrl::External(parsed_url))
        .title(format!("{} — 肥鱼台", tool.name))
        .inner_size(860.0, 620.0)
        .initialization_script_for_all_frames(TOOL_SANDBOX_INIT_SCRIPT)
        .on_navigation(move |url| is_allowed_tool_navigation(url, &allowed_tool_id));

    let tool_win = builder.build().map_err(|e| e.to_string())?;
    tool_win.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            if let Some(st) = app_for_close.try_state::<HostState>() {
                let removed_tool_id = if let Ok(mut map) = st.window_contexts.lock() {
                    let removed = map.remove(&label_for_close).map(|c| c.tool_id);
                    if let Some(ref tid) = removed {
                        let still_open = map.values().any(|c| &c.tool_id == tid);
                        if still_open {
                            None
                        } else {
                            removed
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(tid) = removed_tool_id {
                    st.file_handles.clear_tool(&tid);
                }
                st.diagnostics.clear(&label_for_close);
            }
        }
    });

    Ok(win_label)
}

// --- Tool Sandbox Controlled IPC Gateway ---

fn require_perm(ctx: &VerifiedToolContext, perm: &str) -> Result<(), FeiyuError> {
    if ctx.granted_permissions.contains(perm) {
        Ok(())
    } else {
        Err(FeiyuError::new(
            "PERMISSION_DENIED",
            format!("Tool '{}' lacks granted permission '{perm}'", ctx.tool_id),
            format!("Declare '{perm}' in manifest.json and approve it during import."),
        )
        .with_fix_command("fyt check --fix"))
    }
}

fn open_external_url_os(url: &str) -> Result<(), FeiyuError> {
    let parsed = tauri::Url::parse(url).map_err(|e| {
        FeiyuError::new(
            "INVALID_ARGUMENT",
            format!("Invalid external URL: {e}"),
            "Provide a valid https:// or mailto: URL.",
        )
    })?;
    if !matches!(parsed.scheme(), "https" | "mailto") {
        return Err(FeiyuError::new(
            "INVALID_ARGUMENT",
            format!("Scheme '{}' is not allowed by sys.openExternal", parsed.scheme()),
            "Only https:// and mailto: URLs are permitted.",
        ));
    }

    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(url).status();
    #[cfg(target_os = "windows")]
    let status = Command::new("cmd").args(["/C", "start", "", url]).status();
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let status = Command::new("xdg-open").arg(url).status();

    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            format!("OS opener exited with status {s}"),
            "Check default browser configuration.",
        )),
        Err(e) => Err(FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            format!("Failed to launch external URL: {e}"),
            "Check default browser configuration.",
        )),
    }
}

#[tauri::command]
async fn feiyu_invoke(
    window: WebviewWindow,
    state: State<'_, HostState>,
    request: InvokeRequest,
) -> Result<Value, FeiyuError> {
    let started = Instant::now();
    let label = window.label().to_string();
    let ctx = {
        let contexts = state.window_contexts.lock().map_err(|_| {
            FeiyuError::new(
                "HOST_INTERNAL_ERROR",
                "Host state lock poisoned",
                "Restart Feiyutai host and retry.",
            )
        })?;
        contexts.get(&label).cloned().ok_or_else(|| {
            FeiyuError::new(
                "PERMISSION_DENIED",
                format!("Window '{label}' is not bound to any verified tool context"),
                "Tools must be launched via the Feiyutai host bundle loader.",
            )
        })?
    };

    let api_name = format!("{}.{}", request.module, request.method);
    let params_summary = sanitize_json_for_trace(&request.params);

    let result = dispatch_capability(
        &window,
        &ctx,
        &state,
        &request.module,
        &request.method,
        request.params,
    )
    .await;

    state.diagnostics.record(
        &label,
        IpcTraceEntry {
            timestamp: Utc::now().to_rfc3339(),
            api: api_name,
            duration_ms: started.elapsed().as_millis() as u64,
            ok: result.is_ok(),
            params_summary,
            error_code: result.as_ref().err().map(|e| e.code.clone()),
        },
    );

    result
}

async fn dispatch_capability(
    window: &WebviewWindow,
    ctx: &VerifiedToolContext,
    state: &HostState,
    module: &str,
    method: &str,
    params: Value,
) -> Result<Value, FeiyuError> {
    match (module, method) {
        // --- ui (Green, window foregrounding) ---
        ("ui", "openWindow") => {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            Ok(Value::Null)
        }

        // --- storage (Green, SQLite isolated by tool_id, 50 MB quota) ---
        ("storage", "get") => {
            require_perm(ctx, "storage:kv")?;
            let key = params["key"].as_str().ok_or_else(|| {
                FeiyuError::new("INVALID_ARGUMENT", "storage.get requires string 'key'", "Pass { key }.")
            })?;
            let val = state.db.kv_get(&ctx.tool_id, key)?;
            Ok(json!({ "value": val }))
        }
        ("storage", "set") => {
            require_perm(ctx, "storage:kv")?;
            let key = params["key"].as_str().ok_or_else(|| {
                FeiyuError::new("INVALID_ARGUMENT", "storage.set requires string 'key'", "Pass { key, value }.")
            })?;
            let value = params.get("value").cloned().unwrap_or(Value::Null);
            state.db.kv_set(&ctx.tool_id, key, &value)?;
            Ok(Value::Null)
        }
        ("storage", "remove") => {
            require_perm(ctx, "storage:kv")?;
            let key = params["key"].as_str().ok_or_else(|| {
                FeiyuError::new("INVALID_ARGUMENT", "storage.remove requires string 'key'", "Pass { key }.")
            })?;
            state.db.kv_remove(&ctx.tool_id, key)?;
            Ok(Value::Null)
        }
        ("storage", "listKeys") => {
            require_perm(ctx, "storage:kv")?;
            let prefix = params.get("prefix").and_then(Value::as_str);
            let keys = state.db.kv_list_keys(&ctx.tool_id, prefix)?;
            Ok(json!({ "keys": keys }))
        }

        // --- clipboard (Green write / Yellow read) ---
        ("clipboard", "write") => {
            require_perm(ctx, "clipboard:write")?;
            let text = params["text"].as_str().ok_or_else(|| {
                FeiyuError::new("INVALID_ARGUMENT", "clipboard.write requires string 'text'", "Pass { text }.")
            })?;
            let mut cb = arboard::Clipboard::new().map_err(|e| {
                FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Clipboard unavailable.")
            })?;
            cb.set_text(text.to_string()).map_err(|e| {
                FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Failed to write clipboard.")
            })?;
            Ok(Value::Null)
        }
        ("clipboard", "read") => {
            require_perm(ctx, "clipboard:read")?;
            let mut cb = arboard::Clipboard::new().map_err(|e| {
                FeiyuError::new("HOST_INTERNAL_ERROR", e.to_string(), "Clipboard unavailable.")
            })?;
            let text = cb.get_text().unwrap_or_default();
            Ok(json!({ "text": text }))
        }

        // --- fs (Green, native OS dialogs + Rust native .xlsx/.csv) ---
        ("fs", "pickFile") => {
            require_perm(ctx, "fs:pick")?;
            let accept: Vec<String> = params
                .get("accept")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default();
            let multiple = params.get("multiple").and_then(Value::as_bool).unwrap_or(false);
            let title = params.get("title").and_then(Value::as_str);
            let files = pick_files_dialog(&ctx.tool_id, &accept, multiple, title, &state.file_handles)?;
            Ok(json!({ "files": files }))
        }
        ("fs", "saveFile") => {
            require_perm(ctx, "fs:save")?;
            let default_name = params["defaultName"].as_str().ok_or_else(|| {
                FeiyuError::new("INVALID_ARGUMENT", "fs.saveFile requires 'defaultName'", "Pass { defaultName, data }.")
            })?;
            let data = params["data"].as_str().ok_or_else(|| {
                FeiyuError::new("INVALID_ARGUMENT", "fs.saveFile requires string 'data'", "Pass { defaultName, data }.")
            })?;
            let encoding = params.get("encoding").and_then(Value::as_str).unwrap_or("utf8");
            match save_file_dialog(default_name, data, encoding)? {
                Some(file_name) => Ok(json!({ "saved": true, "fileName": file_name })),
                None => Ok(json!({ "saved": false })),
            }
        }
        ("fs", "readExcel") => {
            require_perm(ctx, "fs:pick")?;
            let handle = params["file"].as_str().ok_or_else(|| {
                FeiyuError::new("INVALID_ARGUMENT", "fs.readExcel requires file handle 'file'", "Pass { file: picked.handle }.")
            })?;
            let sheet = params.get("sheet").and_then(Value::as_str);
            let path = state.file_handles.resolve(&ctx.tool_id, handle)?;
            let sheets = read_excel_or_csv(&path, sheet)?;
            Ok(json!({ "sheets": sheets }))
        }
        ("fs", "saveExcel") => {
            require_perm(ctx, "fs:save")?;
            let default_name = params["defaultName"].as_str().ok_or_else(|| {
                FeiyuError::new("INVALID_ARGUMENT", "fs.saveExcel requires 'defaultName'", "Pass { defaultName, sheets }.")
            })?;
            let sheets: Vec<ExcelSheetIn> = serde_json::from_value(
                params.get("sheets").cloned().unwrap_or(Value::Array(vec![])),
            )
            .map_err(|e| {
                FeiyuError::new("INVALID_ARGUMENT", format!("Invalid sheets array: {e}"), "Check feiyu.d.ts for saveExcel.")
            })?;
            match save_excel_dialog(default_name, &sheets)? {
                Some(file_name) => Ok(json!({ "saved": true, "fileName": file_name })),
                None => Ok(json!({ "saved": false })),
            }
        }

        // --- http (Red, prefix allowlist + host secret injection + response redaction) ---
        ("http", "request") => {
            let req_params: HttpRequestParams = serde_json::from_value(params).map_err(|e| {
                FeiyuError::new("INVALID_ARGUMENT", format!("Invalid http.request params: {e}"), "Pass { url, method?, headers?, query?, body? }.")
            })?;
            execute_http_request(
                req_params,
                &ctx.granted_permissions,
                &state.db,
                state.secret_backend.as_ref(),
            )
            .await
        }

        // --- sys (Green) ---
        ("sys", "notify") => {
            require_perm(ctx, "sys:notify")?;
            Ok(Value::Null)
        }
        ("sys", "openExternal") => {
            require_perm(ctx, "sys:openExternal")?;
            let url = params["url"].as_str().ok_or_else(|| {
                FeiyuError::new("INVALID_ARGUMENT", "sys.openExternal requires string 'url'", "Pass { url }.")
            })?;
            open_external_url_os(url)?;
            Ok(json!({ "opened": true }))
        }

        _ => Err(FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            format!("Capability '{module}.{method}' is scheduled for Phase 3/4"),
            "Phase 2 implements fs, storage, clipboard, http, secret, sys, and declarative UI.",
        )),
    }
}

#[tauri::command]
fn get_tool_diagnostics(
    window: WebviewWindow,
    state: State<'_, HostState>,
    last_error: Option<FeiyuError>,
    copy_to_clipboard: Option<bool>,
) -> Result<String, String> {
    let label = window.label().to_string();
    let ctx = state
        .window_contexts
        .lock()
        .map_err(|_| "Lock poisoned".to_string())?
        .get(&label)
        .cloned()
        .ok_or_else(|| "Not a tool window".to_string())?;

    // Load known secret values to guarantee redaction of lastError and trace output
    let mut known_secrets = Vec::new();
    if let Ok(bindings) = state.db.list_secret_bindings() {
        for b in bindings {
            if let Ok(Some(val)) = state.secret_backend.get_secret(&b.alias) {
                if !val.is_empty() {
                    known_secrets.push(val);
                }
            }
        }
    }

    let traces = state.diagnostics.get_traces(&label);
    let md = build_diagnostic_markdown(
        &ctx.tool_id,
        &ctx.version,
        env!("CARGO_PKG_VERSION"),
        &traces,
        last_error.as_ref(),
        &known_secrets,
    );

    if copy_to_clipboard.unwrap_or(true) {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(md.clone());
        }
    }
    Ok(md)
}

// --- Custom `feiyu://` Protocol Handler ---

fn content_type_for(path: &str) -> &'static str {
    if path.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if path.ends_with(".js") || path.ends_with(".mjs") {
        "application/javascript; charset=utf-8"
    } else if path.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if path.ends_with(".json") {
        "application/json; charset=utf-8"
    } else if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".svg") {
        "image/svg+xml"
    } else {
        "application/octet-stream"
    }
}

fn is_safe_rel_path(rel: &str) -> bool {
    if rel.is_empty() || rel.starts_with('/') || rel.contains('\\') {
        return false;
    }
    Path::new(rel)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
}

fn handle_feiyu_protocol(
    tools_root: &Path,
    uri: &str,
    caller_tool_id: Option<&str>,
) -> Response<Vec<u8>> {
    let parsed = match tauri::Url::parse(uri) {
        Ok(u) => u,
        Err(_) => {
            return Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .body(b"Invalid feiyu URI".to_vec())
                .unwrap();
        }
    };

    let host = parsed.host_str().unwrap_or("");
    let raw_path = parsed.path().trim_start_matches('/');

    let (namespace, subpath) = if host == "kit" || host == "tool" {
        (host, raw_path)
    } else {
        let mut segs = raw_path.splitn(2, '/');
        (segs.next().unwrap_or(""), segs.next().unwrap_or(""))
    };

    // Built-in kit assets: /kit/feiyu.css, /kit/tool-shell.html, /kit/tool-shell.js
    if namespace == "kit" {
        return match subpath {
            "feiyu.css" => Response::builder()
                .header(CONTENT_TYPE, "text/css; charset=utf-8")
                .body(FEIYU_CSS.as_bytes().to_vec())
                .unwrap(),
            "tool-shell.html" => Response::builder()
                .header(CONTENT_TYPE, "text/html; charset=utf-8")
                .body(TOOL_SHELL_HTML.as_bytes().to_vec())
                .unwrap(),
            "tool-shell.js" => Response::builder()
                .header(CONTENT_TYPE, "application/javascript; charset=utf-8")
                .body(TOOL_SHELL_JS.as_bytes().to_vec())
                .unwrap(),
            _ => Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(b"Kit resource not found".to_vec())
                .unwrap(),
        };
    }

    // Installed tool assets: /tool/<tool_id>/<rel_path>
    // Enforce strict cross-tool isolation: requesting window MUST be bound to <tool_id>.
    if namespace == "tool" {
        let mut parts = subpath.splitn(2, '/');
        let tool_id = parts.next().unwrap_or("");
        let rel = parts.next().unwrap_or("");
        if !feiyu_contract::is_valid_tool_id(tool_id) || !is_safe_rel_path(rel) {
            return Response::builder()
                .status(StatusCode::FORBIDDEN)
                .body(b"Forbidden path".to_vec())
                .unwrap();
        }
        if caller_tool_id != Some(tool_id) {
            return Response::builder()
                .status(StatusCode::FORBIDDEN)
                .body(b"Cross-tool resource access denied".to_vec())
                .unwrap();
        }
        let target = tools_root.join(tool_id).join(rel);
        return match fs::read(&target) {
            Ok(bytes) => Response::builder()
                .header(CONTENT_TYPE, content_type_for(rel))
                .body(bytes)
                .unwrap(),
            Err(_) => Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(b"Tool file not found".to_vec())
                .unwrap(),
        };
    }

    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .body(b"Unknown feiyu host".to_vec())
        .unwrap()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("failed to resolve app_data_dir");
            let db_path = data_dir.join("feiyutai.db");
            let tools_root = data_dir.join("tools");
            fs::create_dir_all(&tools_root)?;

            let db = Arc::new(HostDb::open(&db_path).expect("failed to initialize HostDb"));
            app.manage(HostState {
                db,
                tools_root,
                window_contexts: Mutex::new(HashMap::new()),
                file_handles: FileHandleRegistry::default(),
                diagnostics: DiagnosticsStore::default(),
                secret_backend: Arc::new(OsKeyringBackend),
            });
            Ok(())
        })
        .register_uri_scheme_protocol("feiyu", |ctx, request| {
            let label = ctx.webview_label();
            let (tools_root, caller_tool_id) = ctx
                .app_handle()
                .try_state::<HostState>()
                .map(|s| {
                    let tid = s
                        .window_contexts
                        .lock()
                        .ok()
                        .and_then(|m| m.get(label).map(|c| c.tool_id.clone()));
                    (s.tools_root.clone(), tid)
                })
                .unwrap_or_default();
            handle_feiyu_protocol(
                &tools_root,
                &request.uri().to_string(),
                caller_tool_id.as_deref(),
            )
        })
        .invoke_handler(tauri::generate_handler![
            host_info,
            pick_fyt_file,
            pick_trust_file,
            inspect_bundle,
            install_bundle,
            list_tools,
            uninstall_tool,
            import_team_trust,
            list_team_trust,
            save_secret,
            list_secrets,
            delete_secret,
            launch_tool,
            feiyu_invoke,
            get_tool_diagnostics,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Feiyutai host");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_cross_tool_isolation_in_navigation_and_protocol() {
        let ok_shell: tauri::Url = "feiyu://localhost/kit/tool-shell.html?toolId=com.example.a"
            .parse()
            .unwrap();
        let bad_shell: tauri::Url = "feiyu://localhost/kit/tool-shell.html?toolId=com.example.b"
            .parse()
            .unwrap();
        let ok_win: tauri::Url = "http://feiyu.localhost/tool/com.example.a/tool.js"
            .parse()
            .unwrap();
        let bad_win: tauri::Url = "http://feiyu.localhost/tool/com.example.b/tool.js"
            .parse()
            .unwrap();

        assert!(is_allowed_tool_navigation(&ok_shell, "com.example.a"));
        assert!(!is_allowed_tool_navigation(&bad_shell, "com.example.a"));
        assert!(is_allowed_tool_navigation(&ok_win, "com.example.a"));
        assert!(!is_allowed_tool_navigation(&bad_win, "com.example.a"));

        let resp_denied = handle_feiyu_protocol(
            Path::new("/tmp"),
            "feiyu://localhost/tool/com.example.b/tool.js",
            Some("com.example.a"),
        );
        assert_eq!(resp_denied.status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn end_to_end_import_protocol_storage_and_diagnostics() {
        let work = std::env::temp_dir().join("feiyutai_e2e_phase2");
        let _ = fs::remove_dir_all(&work);
        let src = work.join("src");
        let tools_root = work.join("tools");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&tools_root).unwrap();

        let manifest = r#"{
          "id": "com.example.e2e-smoke",
          "name": "E2E Smoke",
          "version": "1.0.0",
          "author": "qa",
          "description": "Phase 2 E2E test",
          "apiVersion": 1,
          "minHostVersion": "0.1.0",
          "platforms": ["windows", "macos"],
          "entry": { "logic": "tool.js", "view": null },
          "permissions": ["storage:kv", "fs:save"]
        }"#;
        fs::write(src.join("manifest.json"), manifest).unwrap();
        fs::write(
            src.join("tool.js"),
            "export default { ui: { type: 'page', title: 'Smoke', sections: [] }, actions: {} };",
        )
        .unwrap();

        let key = feiyu_bundle::generate_developer_key("qa");
        let fyt = work.join("e2e-smoke.fyt");
        feiyu_bundle::pack_bundle(&src, &fyt, &key).unwrap();

        let db = HostDb::open_in_memory().unwrap();
        let preview = inspect_bundle_for_import(&fyt, &db).unwrap();
        assert_eq!(preview.id, "com.example.e2e-smoke");
        assert_eq!(preview.upgrade_kind, "fresh");
        assert_eq!(preview.permissions.len(), 2);

        let installed = install_verified_bundle(
            &fyt,
            &["storage:kv".into(), "fs:save".into()],
            &tools_root,
            &db,
        )
        .unwrap();
        assert_eq!(installed.granted_permissions.len(), 2);

        let shell_resp = handle_feiyu_protocol(
            &tools_root,
            "feiyu://localhost/kit/tool-shell.html?toolId=com.example.e2e-smoke",
            Some("com.example.e2e-smoke"),
        );
        assert_eq!(shell_resp.status(), StatusCode::OK);
        let js_resp = handle_feiyu_protocol(
            &tools_root,
            "http://feiyu.localhost/kit/tool-shell.js",
            Some("com.example.e2e-smoke"),
        );
        assert_eq!(js_resp.status(), StatusCode::OK);
        let tool_resp = handle_feiyu_protocol(
            &tools_root,
            "feiyu://localhost/tool/com.example.e2e-smoke/tool.js",
            Some("com.example.e2e-smoke"),
        );
        assert_eq!(tool_resp.status(), StatusCode::OK);

        db.kv_set("com.example.e2e-smoke", "k1", &json!({ "ok": true }))
            .unwrap();
        assert_eq!(
            db.kv_get("com.example.e2e-smoke", "k1").unwrap(),
            Some(json!({ "ok": true }))
        );
        let diag = build_diagnostic_markdown(
            "com.example.e2e-smoke",
            "1.0.0",
            env!("CARGO_PKG_VERSION"),
            &[],
            None,
            &[],
        );
        assert!(diag.contains("com.example.e2e-smoke"));

        let _ = fs::remove_dir_all(&work);
    }
}
