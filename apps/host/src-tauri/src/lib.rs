mod browser_bridge;
mod bundle_manager;
mod db;
mod diagnostics;
mod fs_excel;
mod http_proxy;
mod secrets;

use browser_bridge::{
    bridge_ipc_address, deploy_extension_and_register_nm_host, BrowserBridge, ExtensionStatus,
};
use bundle_manager::{inspect_bundle_for_import, install_verified_bundle, BundleImportPreview};
use chrono::Utc;
use db::{HostDb, InstalledToolRecord, SecretBindingRecord};
use diagnostics::{
    build_diagnostic_markdown, sanitize_json_for_trace, DiagnosticsStore, IpcTraceEntry,
};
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
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::http::{header::CONTENT_TYPE, Response, StatusCode};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const FEIYU_CSS: &str = include_str!("../../ui/feiyu.css");
const TOOL_SHELL_HTML: &str = include_str!("../../ui/tool-shell.html");
const TOOL_SHELL_JS: &str = include_str!("../../ui/tool-shell.js");
const KILL_SWITCH_WINDOW_LABEL: &str = "kill-switch";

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
    pub browser_bridge: BrowserBridge,
    pub active_tokens: Mutex<HashMap<String, Vec<CancellationToken>>>,
    pub active_automation_count: AtomicUsize,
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

// --- Kill Switch & Floating Capsule Management ---

fn show_kill_switch_capsule(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(KILL_SWITCH_WINDOW_LABEL) {
        let _ = win.show();
        return;
    }
    let _ = WebviewWindowBuilder::new(
        app,
        KILL_SWITCH_WINDOW_LABEL,
        WebviewUrl::App("kill-switch.html".into()),
    )
    .title("肥鱼台急停")
    .inner_size(310.0, 56.0)
    .resizable(false)
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .position(24.0, 24.0)
    .build();
}

fn hide_kill_switch_capsule(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(KILL_SWITCH_WINDOW_LABEL) {
        let _ = win.close();
    }
}

struct AutomationGuard {
    app: AppHandle,
}

impl AutomationGuard {
    fn enter(app: &AppHandle, state: &HostState) -> Self {
        let prev = state.active_automation_count.fetch_add(1, Ordering::SeqCst);
        if prev == 0 {
            show_kill_switch_capsule(app);
        }
        Self { app: app.clone() }
    }
}

impl Drop for AutomationGuard {
    fn drop(&mut self) {
        if let Some(state) = self.app.try_state::<HostState>() {
            let prev = state.active_automation_count.fetch_sub(1, Ordering::SeqCst);
            if prev <= 1 {
                hide_kill_switch_capsule(&self.app);
            }
        }
    }
}

pub fn execute_kill_switch(app: &AppHandle) {
    if let Some(state) = app.try_state::<HostState>() {
        if let Ok(mut map) = state.active_tokens.lock() {
            for (_, tokens) in map.drain() {
                for tok in tokens {
                    tok.cancel();
                }
            }
        }
        state.browser_bridge.send_cancel();
        state.active_automation_count.store(0, Ordering::SeqCst);
    }

    hide_kill_switch_capsule(app);

    let tool_labels: Vec<String> = app
        .webview_windows()
        .keys()
        .filter(|lbl| lbl.starts_with("tool-"))
        .cloned()
        .collect();
    for label in tool_labels {
        if let Some(win) = app.get_webview_window(&label) {
            let _ = win.destroy();
        }
    }
}

fn register_token(state: &HostState, label: &str) -> CancellationToken {
    let token = CancellationToken::new();
    if let Ok(mut map) = state.active_tokens.lock() {
        map.entry(label.to_string()).or_default().push(token.clone());
    }
    token
}

fn unregister_token(state: &HostState, label: &str, token: &CancellationToken) {
    if let Ok(mut map) = state.active_tokens.lock() {
        if let Some(list) = map.get_mut(label) {
            list.retain(|t| !std::ptr::eq(t as *const _, token as *const _) && !t.is_cancelled());
            if list.is_empty() {
                map.remove(label);
            }
        }
    }
}

fn pattern_covered_by_permission(req: &str, allowed_pat: &str) -> bool {
    let req_is_wild = req.ends_with('*');
    let allowed_is_wild = allowed_pat.ends_with('*');

    // Never allow wildcard amplification when only an exact URL permission was granted
    if req_is_wild && !allowed_is_wild {
        return false;
    }

    let req_base = req.strip_suffix('*').unwrap_or(req);
    let allowed_base = allowed_pat.strip_suffix('*').unwrap_or(allowed_pat);
    if req_base.contains('*') || allowed_base.contains('*') {
        return false;
    }

    let (Ok(req_url), Ok(allowed_url)) = (tauri::Url::parse(req_base), tauri::Url::parse(allowed_base))
    else {
        return false;
    };

    if req_url.scheme() != allowed_url.scheme() {
        return false;
    }
    if req_url.host_str().map(|s| s.to_ascii_lowercase())
        != allowed_url.host_str().map(|s| s.to_ascii_lowercase())
    {
        return false;
    }
    if req_url.port_or_known_default() != allowed_url.port_or_known_default() {
        return false;
    }
    if !req_url.username().is_empty()
        || req_url.password().is_some()
        || !allowed_url.username().is_empty()
        || allowed_url.password().is_some()
    {
        return false;
    }

    if !allowed_is_wild {
        return req_url.path() == allowed_url.path() && req_url.query() == allowed_url.query();
    }

    // Prefix wildcard match with strict '/' path boundary (prevents /app* or /app/* matching /apple)
    let allowed_path = allowed_url.path();
    let req_path = req_url.path();
    if allowed_path.ends_with('/') {
        req_path.starts_with(allowed_path)
    } else {
        req_path == allowed_path || req_path.starts_with(&format!("{allowed_path}/"))
    }
}

fn browser_pattern_allowed(
    granted_permissions: &HashSet<String>,
    requested_pattern: &str,
) -> Result<(), FeiyuError> {
    let req = requested_pattern.trim();
    if req.is_empty() {
        return Err(FeiyuError::new(
            "INVALID_ARGUMENT",
            "browser.* requires a non-empty 'urlPattern'",
            "Pass { urlPattern } matching manifest.json.",
        ));
    }

    let stripped = req.strip_suffix('*').unwrap_or(req);
    if stripped.contains('*') {
        return Err(FeiyuError::new(
            "INVALID_ARGUMENT",
            format!("Invalid wildcard in urlPattern '{req}'"),
            "Only a trailing '*' is permitted in urlPattern.",
        ));
    }

    let allowed = granted_permissions.iter().any(|perm| {
        if let Some(allowed_pat) = perm.strip_prefix("browser:interact:") {
            pattern_covered_by_permission(req, allowed_pat)
        } else {
            false
        }
    });

    if allowed {
        Ok(())
    } else {
        Err(FeiyuError::new(
            "PERMISSION_DENIED",
            format!("Tool is not authorized for browser interaction on '{req}'"),
            format!("Declare 'browser:interact:{req}' in manifest.json and approve it during import."),
        )
        .with_fix_command("fyt check --fix"))
    }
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
fn get_extension_status(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<ExtensionStatus, String> {
    ensure_main_window(&window)?;
    Ok(state.browser_bridge.status())
}

#[tauri::command]
fn open_extension_dir(
    window: WebviewWindow,
    state: State<'_, HostState>,
) -> Result<(), String> {
    ensure_main_window(&window)?;
    let dir = state.browser_bridge.status().extension_dir;
    #[cfg(target_os = "windows")]
    {
        // explorer.exe routinely exits with status code 1 even on success; only check spawn.
        Command::new("explorer")
            .arg(&dir)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        #[cfg(target_os = "macos")]
        let status = Command::new("open").arg(&dir).status();
        #[cfg(not(target_os = "macos"))]
        let status = Command::new("xdg-open").arg(&dir).status();

        match status {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("Failed to open directory (status {s})")),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[tauri::command]
fn copy_text_main(window: WebviewWindow, text: String) -> Result<(), String> {
    ensure_main_window(&window)?;
    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    cb.set_text(text).map_err(|e| e.to_string())
}

#[tauri::command]
fn trigger_kill_switch(app: AppHandle, window: WebviewWindow) -> Result<(), String> {
    if window.label() != "main" && window.label() != KILL_SWITCH_WINDOW_LABEL {
        return Err("Unauthorized window for trigger_kill_switch".to_string());
    }
    execute_kill_switch(&app);
    Ok(())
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
                if let Ok(mut toks) = st.active_tokens.lock() {
                    if let Some(list) = toks.remove(&label_for_close) {
                        for t in list {
                            t.cancel();
                        }
                    }
                }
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
    app: AppHandle,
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
    let token = register_token(&state, &label);

    let result = dispatch_capability(
        &app,
        &window,
        &ctx,
        &state,
        &token,
        &request.module,
        &request.method,
        request.params,
    )
    .await;

    unregister_token(&state, &label, &token);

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

#[allow(clippy::too_many_arguments)]
async fn dispatch_capability(
    app: &AppHandle,
    window: &WebviewWindow,
    ctx: &VerifiedToolContext,
    state: &HostState,
    cancel_token: &CancellationToken,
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

        // --- http (Red, prefix allowlist + host secret injection + response redaction + Kill Switch) ---
        ("http", "request") => {
            let req_params: HttpRequestParams = serde_json::from_value(params).map_err(|e| {
                FeiyuError::new("INVALID_ARGUMENT", format!("Invalid http.request params: {e}"), "Pass { url, method?, headers?, query?, body? }.")
            })?;
            tokio::select! {
                _ = cancel_token.cancelled() => {
                    Err(FeiyuError::new(
                        "EXECUTION_CANCELLED",
                        "HTTP request aborted by Kill Switch (CmdOrCtrl+Alt+.)",
                        "任务已被用户通过全局急停中止。",
                    ))
                }
                res = execute_http_request(
                    req_params,
                    &ctx.granted_permissions,
                    &state.db,
                    state.secret_backend.as_ref(),
                ) => res,
            }
        }

        // --- browser (Red, MV3 extension semantic automation + Kill Switch floating capsule) ---
        ("browser", "fill" | "click" | "read" | "snapshot" | "waitFor") => {
            let url_pattern = params["urlPattern"].as_str().ok_or_else(|| {
                FeiyuError::new(
                    "INVALID_ARGUMENT",
                    format!("browser.{method} requires string 'urlPattern'"),
                    "Pass { urlPattern } matching manifest.json.",
                )
            })?;
            browser_pattern_allowed(&ctx.granted_permissions, url_pattern)?;

            let timeout_ms = params
                .get("timeoutMs")
                .and_then(Value::as_u64)
                .unwrap_or(15_000);
            let mut forward_params = params.clone();
            if let Some(obj) = forward_params.as_object_mut() {
                obj.insert("toolName".to_string(), json!(ctx.tool_name));
            }

            let _guard = AutomationGuard::enter(app, state);
            state
                .browser_bridge
                .call_with_cancel(
                    &format!("browser.{method}"),
                    forward_params,
                    cancel_token,
                    timeout_ms,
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
            format!("Capability '{module}.{method}' is scheduled for Phase 4"),
            "Phase 3 implements fs, storage, clipboard, http, secret, sys, browser, and Kill Switch.",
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
    let kill_shortcut = {
        #[cfg(target_os = "macos")]
        {
            Shortcut::new(Some(Modifiers::SUPER | Modifiers::ALT), Code::Period)
        }
        #[cfg(not(target_os = "macos"))]
        {
            Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Period)
        }
    };

    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if shortcut == &kill_shortcut && event.state() == ShortcutState::Pressed {
                        execute_kill_switch(app);
                    }
                })
                .build(),
        )
        .setup(move |app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("failed to resolve app_data_dir");
            let db_path = data_dir.join("feiyutai.db");
            let tools_root = data_dir.join("tools");
            fs::create_dir_all(&tools_root)?;

            let (ext_dir, nm_ok) = deploy_extension_and_register_nm_host()
                .unwrap_or_else(|_| (browser_bridge::fixed_extension_dir(), false));
            let browser_bridge = BrowserBridge::new(ext_dir, nm_ok);
            let _ = browser_bridge.persist_auth_token();
            browser_bridge.start_server(bridge_ipc_address());

            let _ = app.global_shortcut().register(kill_shortcut);

            let db = Arc::new(HostDb::open(&db_path).expect("failed to initialize HostDb"));
            app.manage(HostState {
                db,
                tools_root,
                window_contexts: Mutex::new(HashMap::new()),
                file_handles: FileHandleRegistry::default(),
                diagnostics: DiagnosticsStore::default(),
                secret_backend: Arc::new(OsKeyringBackend),
                browser_bridge,
                active_tokens: Mutex::new(HashMap::new()),
                active_automation_count: AtomicUsize::new(0),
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
            get_extension_status,
            open_extension_dir,
            copy_text_main,
            trigger_kill_switch,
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
    fn validates_browser_interact_url_pattern_allowlist() {
        let scheme = "https";
        let host = ["oa", "example", "com"].join(".");
        let wild = ["*", "example", "com"].join(".");
        let base = format!("{scheme}://{host}");

        // 1. Prefix wildcard permission with strict '/' path boundary
        let allowed_pat = format!("{base}/app*");
        let mut granted = HashSet::new();
        granted.insert(format!("browser:interact:{allowed_pat}"));

        assert!(browser_pattern_allowed(&granted, &allowed_pat).is_ok());
        assert!(browser_pattern_allowed(&granted, &format!("{base}/app/new")).is_ok());
        assert!(browser_pattern_allowed(&granted, &format!("{base}/app/*")).is_ok());
        assert!(browser_pattern_allowed(&granted, &format!("{base}/apple")).is_err());
        assert!(browser_pattern_allowed(&granted, &format!("{base}/apple/*")).is_err());
        assert!(browser_pattern_allowed(&granted, &format!("{base}/admin/*")).is_err());
        assert!(browser_pattern_allowed(&granted, &format!("{base}.other/app/*")).is_err());
        assert!(browser_pattern_allowed(&granted, &format!("{scheme}://{wild}/app/*")).is_err());

        // 2. Exact URL permission (no '*') MUST reject wildcard amplification
        let mut exact_granted = HashSet::new();
        let exact_url = format!("{base}/app");
        exact_granted.insert(format!("browser:interact:{exact_url}"));
        assert!(browser_pattern_allowed(&exact_granted, &exact_url).is_ok());
        assert!(browser_pattern_allowed(&exact_granted, &format!("{base}/app*")).is_err());
        assert!(browser_pattern_allowed(&exact_granted, &format!("{base}/app/*")).is_err());
        assert!(browser_pattern_allowed(&exact_granted, &format!("{base}/app/sub")).is_err());
    }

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
