use feiyu_contract::{FeiyuError, API_VERSION_V1};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use tauri::{State, WebviewWindow};

#[derive(Debug, Clone)]
pub struct VerifiedToolContext {
    pub tool_id: String,
    pub version: String,
    pub fingerprint: String,
    pub granted_permissions: HashSet<String>,
}

#[derive(Default)]
pub struct HostState {
    /// WindowLabel -> VerifiedToolContext mapping.
    /// IPC calls ONLY trust WebviewWindow::label(), never frontend-supplied tool IDs.
    pub window_contexts: Mutex<HashMap<String, VerifiedToolContext>>,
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

#[tauri::command]
fn host_info() -> HostInfo {
    HostInfo {
        host_version: env!("CARGO_PKG_VERSION"),
        api_version: API_VERSION_V1,
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
    }
}

/// Single controlled IPC gateway exposed to tool WebViews.
#[tauri::command]
fn feiyu_invoke(
    window: WebviewWindow,
    state: State<'_, HostState>,
    request: InvokeRequest,
) -> Result<Value, FeiyuError> {
    let label = window.label().to_string();
    let contexts = state.window_contexts.lock().map_err(|_| {
        FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            "Host state lock poisoned",
            "Restart Feiyutai host and retry.",
        )
    })?;

    let ctx = contexts.get(&label).ok_or_else(|| {
        FeiyuError::new(
            "PERMISSION_DENIED",
            format!("Window '{label}' is not bound to any verified tool context"),
            "Tools must be launched via the Feiyutai host bundle loader.",
        )
    })?;

    Err(FeiyuError::new(
        "HOST_INTERNAL_ERROR",
        format!(
            "Capability '{}.{}' for tool '{}' will be wired in Phase 2",
            request.module, request.method, ctx.tool_id
        ),
        "Phase 1 shell verifies window identity binding and packaging.",
    ))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(HostState::default())
        .invoke_handler(tauri::generate_handler![host_info, feiyu_invoke])
        .run(tauri::generate_context!())
        .expect("error while running Feiyutai host");
}
