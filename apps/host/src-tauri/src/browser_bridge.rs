use feiyu_contract::FeiyuError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const EXTENSION_ID: &str = "ifkmhhaekhkndnamjjpcggkahnmbdmij";
pub const NM_HOST_NAME: &str = "com.feiyutai.host";
pub const EXTENSION_VERSION: &str = env!("CARGO_PKG_VERSION");

const EXT_MANIFEST_JSON: &str = include_str!("../../../../extensions/feiyutai-bridge/manifest.json");
const EXT_BACKGROUND_JS: &str = include_str!("../../../../extensions/feiyutai-bridge/background.js");
const EXT_CONTENT_JS: &str = include_str!("../../../../extensions/feiyutai-bridge/content.js");
const EXT_POPUP_HTML: &str = include_str!("../../../../extensions/feiyutai-bridge/popup.html");
const EXT_POPUP_JS: &str = include_str!("../../../../extensions/feiyutai-bridge/popup.js");

const CLI_ALLOWED_ACTIONS: &[&str] = &[
    "browser.snapshot",
    "browser.recordStart",
    "browser.recordStop",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionStatus {
    pub connected: bool,
    pub connected_browsers: usize,
    pub extension_id: String,
    pub extension_version: Option<String>,
    pub expected_version: String,
    pub extension_dir: String,
    pub nm_registered: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BridgeInboundMsg {
    #[serde(rename = "type")]
    msg_type: Option<String>,
    request_id: Option<String>,
    ok: Option<bool>,
    data: Option<Value>,
    error: Option<FeiyuError>,
    extension_version: Option<String>,
}

/// User-private Feiyutai root directory (`0700` on Unix).
pub fn feiyutai_user_root() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir());
        base.join("Feiyutai")
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir());
        home.join("Library")
            .join("Application Support")
            .join("Feiyutai")
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let home = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir());
        home.join(".local").join("share").join("feiyutai")
    }
}

/// Fixed user directory where the embedded MV3 extension is extracted on every startup.
pub fn fixed_extension_dir() -> PathBuf {
    feiyutai_user_root().join("browser-extension")
}

/// Deterministic local IPC address inside the user-private directory (Unix) or per-user Named Pipe (Windows).
/// Zero TCP ports are opened.
pub fn bridge_ipc_address() -> String {
    #[cfg(unix)]
    {
        feiyutai_user_root()
            .join("bridge.sock")
            .display()
            .to_string()
    }
    #[cfg(windows)]
    {
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".to_string());
        let safe_user: String = user
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        format!(r"\\.\pipe\feiyutai-bridge-{safe_user}")
    }
}

pub fn bridge_token_path() -> PathBuf {
    feiyutai_user_root().join("bridge.token")
}

fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn write_private_token_file(path: &Path, token: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut f = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| e.to_string())?;
        f.write_all(token.as_bytes()).map_err(|e| e.to_string())?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::write(path, token).map_err(|e| e.to_string())
    }
}

/// Resolve the standalone console binary `feiyutai-nm-host` sitting beside the main host executable.
fn resolve_nm_host_binary() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_dir = exe
        .parent()
        .ok_or_else(|| "Unable to determine host executable directory".to_string())?;

    #[cfg(target_os = "windows")]
    let bin_name = "feiyutai-nm-host.exe";
    #[cfg(not(target_os = "windows"))]
    let bin_name = "feiyutai-nm-host";

    Ok(exe_dir.join(bin_name))
}

/// Extract embedded MV3 extension files into the fixed user directory (syncing manifest version
/// to `CARGO_PKG_VERSION`) and register Native Messaging host manifests for Edge and Chrome.
pub fn deploy_extension_and_register_nm_host() -> Result<(PathBuf, bool), String> {
    let root = feiyutai_user_root();
    ensure_private_dir(&root)?;
    let ext_dir = fixed_extension_dir();
    fs::create_dir_all(&ext_dir).map_err(|e| e.to_string())?;

    // Sync manifest.json version with current Host version to prevent reload loops
    let mut manifest_val: Value =
        serde_json::from_str(EXT_MANIFEST_JSON).map_err(|e| e.to_string())?;
    if let Some(obj) = manifest_val.as_object_mut() {
        obj.insert("version".to_string(), json!(EXTENSION_VERSION));
    }
    let manifest_synced =
        serde_json::to_string_pretty(&manifest_val).map_err(|e| e.to_string())? + "\n";

    let files = [
        ("manifest.json", manifest_synced.as_str()),
        ("background.js", EXT_BACKGROUND_JS),
        ("content.js", EXT_CONTENT_JS),
        ("popup.html", EXT_POPUP_HTML),
        ("popup.js", EXT_POPUP_JS),
    ];
    for (name, content) in files {
        fs::write(ext_dir.join(name), content).map_err(|e| e.to_string())?;
    }

    let registered = register_native_messaging_manifests(&root).is_ok();
    Ok((ext_dir, registered))
}

fn build_nm_manifest_json(nm_binary_path: &Path) -> Value {
    json!({
        "name": NM_HOST_NAME,
        "description": "Feiyutai Desktop Host Native Messaging Bridge",
        "path": nm_binary_path.display().to_string(),
        "type": "stdio",
        "allowed_origins": [
            format!("chrome-extension://{EXTENSION_ID}/")
        ]
    })
}

fn register_native_messaging_manifests(root_dir: &Path) -> Result<(), String> {
    ensure_private_dir(root_dir)?;
    let nm_bin = resolve_nm_host_binary()?;
    let manifest_bytes =
        serde_json::to_vec_pretty(&build_nm_manifest_json(&nm_bin)).map_err(|e| e.to_string())?;

    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME")
            .map(PathBuf::from)
            .map_err(|e| e.to_string())?;
        let targets = [
            home.join("Library/Application Support/Google/Chrome/NativeMessagingHosts"),
            home.join("Library/Application Support/Microsoft Edge/NativeMessagingHosts"),
        ];
        for dir in targets {
            let _ = fs::create_dir_all(&dir);
            let _ = fs::write(dir.join(format!("{NM_HOST_NAME}.json")), &manifest_bytes);
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let manifest_path = root_dir.join(format!("{NM_HOST_NAME}.json"));
        fs::write(&manifest_path, manifest_bytes).map_err(|e| e.to_string())?;

        let reg_keys = [
            format!(r"HKCU\Software\Microsoft\Edge\NativeMessagingHosts\{NM_HOST_NAME}"),
            format!(r"HKCU\Software\Google\Chrome\NativeMessagingHosts\{NM_HOST_NAME}"),
        ];
        for key in reg_keys {
            let _ = std::process::Command::new("reg")
                .args([
                    "add",
                    &key,
                    "/ve",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &manifest_path.display().to_string(),
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
        }
        Ok(())
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let _ = (root_dir, manifest_bytes);
        Ok(())
    }
}

struct ExtensionSession {
    conn_id: u64,
    tx: mpsc::UnboundedSender<String>,
    version: Option<String>,
}

struct BridgeInner {
    next_conn_id: u64,
    sessions: HashMap<u64, ExtensionSession>,
    pending: HashMap<String, (u64, oneshot::Sender<Result<Value, FeiyuError>>)>,
    extension_dir: PathBuf,
    nm_registered: bool,
    auth_token: String,
}

#[derive(Clone)]
pub struct BrowserBridge {
    inner: Arc<Mutex<BridgeInner>>,
}

impl BrowserBridge {
    pub fn new(extension_dir: PathBuf, nm_registered: bool) -> Self {
        let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        Self::new_with_token(extension_dir, nm_registered, token)
    }

    pub fn new_with_token(extension_dir: PathBuf, nm_registered: bool, auth_token: String) -> Self {
        Self {
            inner: Arc::new(Mutex::new(BridgeInner {
                next_conn_id: 1,
                sessions: HashMap::new(),
                pending: HashMap::new(),
                extension_dir,
                nm_registered,
                auth_token,
            })),
        }
    }

    pub fn auth_token(&self) -> String {
        self.inner.lock().unwrap().auth_token.clone()
    }

    pub fn persist_auth_token(&self) -> Result<(), String> {
        let token = self.auth_token();
        write_private_token_file(&bridge_token_path(), &token)
    }

    pub fn status(&self) -> ExtensionStatus {
        let guard = self.inner.lock().unwrap();
        let latest_version = guard
            .sessions
            .values()
            .max_by_key(|s| s.conn_id)
            .and_then(|s| s.version.clone());
        ExtensionStatus {
            connected: !guard.sessions.is_empty(),
            connected_browsers: guard.sessions.len(),
            extension_id: EXTENSION_ID.to_string(),
            extension_version: latest_version,
            expected_version: EXTENSION_VERSION.to_string(),
            extension_dir: guard.extension_dir.display().to_string(),
            nm_registered: guard.nm_registered,
        }
    }

    /// Start background local IPC server (user-private Unix socket on macOS/Linux, Named Pipe on Windows).
    pub fn start_server(&self, addr: String) {
        let bridge = self.clone();
        tauri::async_runtime::spawn(async move {
            #[cfg(unix)]
            {
                if let Some(parent) = Path::new(&addr).parent() {
                    let _ = ensure_private_dir(parent);
                }
                let _ = fs::remove_file(&addr);
                if let Ok(listener) = tokio::net::UnixListener::bind(&addr) {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&addr, fs::Permissions::from_mode(0o600));
                    while let Ok((stream, _)) = listener.accept().await {
                        let b = bridge.clone();
                        tokio::spawn(async move {
                            b.handle_ipc_connection(stream).await;
                        });
                    }
                }
            }

            #[cfg(windows)]
            {
                use tokio::net::windows::named_pipe::ServerOptions;
                let mut first = true;
                loop {
                    let mut opts = ServerOptions::new();
                    opts.first_pipe_instance(first);
                    first = false;
                    let Ok(server) = opts.create(&addr) else {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        continue;
                    };
                    if server.connect().await.is_ok() {
                        let b = bridge.clone();
                        tokio::spawn(async move {
                            b.handle_ipc_connection(server).await;
                        });
                    }
                }
            }
        });
    }

    async fn handle_ipc_connection<S>(&self, stream: S)
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let (read_half, mut write_half) = tokio::io::split(stream);
        let mut lines = BufReader::new(read_half).lines();

        let Ok(Some(first_line)) = lines.next_line().await else {
            return;
        };
        let Ok(handshake) = serde_json::from_str::<Value>(&first_line) else {
            return;
        };

        // Mandatory per-startup random auth token verification
        let supplied_token = handshake.get("token").and_then(Value::as_str).unwrap_or("");
        let expected_token = self.auth_token();
        if supplied_token.is_empty() || supplied_token != expected_token {
            let err_resp = json!({
                "ok": false,
                "error": FeiyuError::new(
                    "PERMISSION_DENIED",
                    "Invalid or missing local bridge authentication token",
                    "请确认通过当前用户的肥鱼台宿主及配套 fyt / feiyutai-nm-host 发起连接。"
                )
            });
            let _ = write_half
                .write_all(format!("{err_resp}\n").as_bytes())
                .await;
            let _ = write_half.flush().await;
            return;
        }

        match handshake.get("role").and_then(Value::as_str) {
            Some("extension") => {
                let (tx, mut rx) = mpsc::unbounded_channel::<String>();
                let conn_id = {
                    let mut guard = self.inner.lock().unwrap();
                    let id = guard.next_conn_id;
                    guard.next_conn_id += 1;
                    guard.sessions.insert(
                        id,
                        ExtensionSession {
                            conn_id: id,
                            tx: tx.clone(),
                            version: None,
                        },
                    );
                    id
                };

                let writer = tokio::spawn(async move {
                    while let Some(msg) = rx.recv().await {
                        if write_half.write_all(msg.as_bytes()).await.is_err() {
                            break;
                        }
                        if write_half.write_all(b"\n").await.is_err() {
                            break;
                        }
                        if write_half.flush().await.is_err() {
                            break;
                        }
                    }
                });

                while let Ok(Some(line)) = lines.next_line().await {
                    let Ok(msg) = serde_json::from_str::<BridgeInboundMsg>(&line) else {
                        continue;
                    };
                    if msg.msg_type.as_deref() == Some("hello") {
                        {
                            let mut guard = self.inner.lock().unwrap();
                            if let Some(sess) = guard.sessions.get_mut(&conn_id) {
                                sess.version = msg.extension_version;
                            }
                        }
                        let ack = json!({
                            "action": "hello_ack",
                            "params": { "expectedExtensionVersion": EXTENSION_VERSION }
                        })
                        .to_string();
                        let _ = tx.send(ack);
                        continue;
                    }
                    if let Some(req_id) = msg.request_id {
                        let sender = {
                            let mut guard = self.inner.lock().unwrap();
                            guard.pending.remove(&req_id).map(|(_, s)| s)
                        };
                        if let Some(s) = sender {
                            let outcome = if msg.ok.unwrap_or(false) {
                                Ok(msg.data.unwrap_or(Value::Null))
                            } else {
                                Err(msg.error.unwrap_or_else(|| {
                                    FeiyuError::new(
                                        "HOST_INTERNAL_ERROR",
                                        "Extension returned error without details",
                                        "Retry operation.",
                                    )
                                }))
                            };
                            let _ = s.send(outcome);
                        }
                    }
                }

                // Cleanup ONLY this conn_id so concurrent browsers or reloaded extensions stay online!
                writer.abort();
                let mut guard = self.inner.lock().unwrap();
                guard.sessions.remove(&conn_id);
                let orphaned: Vec<String> = guard
                    .pending
                    .iter()
                    .filter(|(_, (owner, _))| *owner == conn_id)
                    .map(|(k, _)| k.clone())
                    .collect();
                for req_id in orphaned {
                    if let Some((_, tx_waiter)) = guard.pending.remove(&req_id) {
                        let _ = tx_waiter.send(Err(FeiyuError::new(
                            "BROWSER_NOT_CONNECTED",
                            "Browser extension session disconnected during request",
                            "请确认 Edge/Chrome 浏览器及肥鱼台扩展处于运行状态。",
                        )));
                    }
                }
            }

            // CLI inspect / record client channel — strictly restricted to read-only inspect & record actions
            Some("cli") => {
                while let Ok(Some(line)) = lines.next_line().await {
                    let Ok(req) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    let action = req["action"].as_str().unwrap_or("");
                    let resp = if !CLI_ALLOWED_ACTIONS.contains(&action) {
                        json!({
                            "ok": false,
                            "error": FeiyuError::new(
                                "PERMISSION_DENIED",
                                format!("CLI bridge channel forbids action '{action}'"),
                                "CLI 仅允许执行 browser.snapshot、browser.recordStart 与 browser.recordStop。"
                            )
                        })
                    } else {
                        let params = req.get("params").cloned().unwrap_or(json!({}));
                        let token = CancellationToken::new();
                        match self.call_with_cancel(action, params, &token, 20_000).await {
                            Ok(data) => json!({ "ok": true, "data": data }),
                            Err(err) => json!({ "ok": false, "error": err }),
                        }
                    };
                    let out = format!("{resp}\n");
                    if write_half.write_all(out.as_bytes()).await.is_err() {
                        break;
                    }
                    let _ = write_half.flush().await;
                }
            }

            _ => {}
        }
    }

    async fn call_session(
        &self,
        conn_id: u64,
        ext_tx: mpsc::UnboundedSender<String>,
        action: &str,
        params: Value,
        cancel_token: &CancellationToken,
        timeout: Duration,
    ) -> Result<Value, FeiyuError> {
        let req_id = Uuid::new_v4().to_string();
        let (resp_tx, resp_rx) = oneshot::channel();

        {
            let mut guard = self.inner.lock().unwrap();
            guard.pending.insert(req_id.clone(), (conn_id, resp_tx));
        }

        let payload = json!({
            "requestId": req_id,
            "action": action,
            "params": params
        })
        .to_string();

        if ext_tx.send(payload).is_err() {
            let mut guard = self.inner.lock().unwrap();
            guard.pending.remove(&req_id);
            return Err(FeiyuError::new(
                "BROWSER_NOT_CONNECTED",
                "Failed to send message to browser extension session",
                "请重新连接肥鱼台浏览器扩展。",
            ));
        }

        tokio::select! {
            _ = cancel_token.cancelled() => {
                let mut guard = self.inner.lock().unwrap();
                guard.pending.remove(&req_id);
                drop(guard);
                self.send_cancel();
                Err(FeiyuError::new(
                    "EXECUTION_CANCELLED",
                    "Browser automation aborted by Kill Switch (CmdOrCtrl+Alt+.)",
                    "任务已被用户通过全局急停中止。",
                ))
            }
            res = tokio::time::timeout(timeout, resp_rx) => {
                match res {
                    Ok(Ok(outcome)) => outcome,
                    Ok(Err(_)) => Err(FeiyuError::new(
                        "BROWSER_NOT_CONNECTED",
                        "Browser extension channel closed unexpectedly",
                        "请检查浏览器扩展是否处于启用状态。",
                    )),
                    Err(_) => {
                        let mut guard = self.inner.lock().unwrap();
                        guard.pending.remove(&req_id);
                        Err(FeiyuError::new(
                            "TIMEOUT",
                            format!("Browser action '{action}' timed out after {}ms", timeout.as_millis()),
                            "请确认目标网页未卡死，或适当增大 timeoutMs。",
                        ))
                    }
                }
            }
        }
    }

    /// Route request across online browser sessions (newest first).
    /// When multiple browsers (e.g. Edge + Chrome) are connected simultaneously,
    /// if one browser reports `BROWSER_TAB_NOT_FOUND`, automatically tries the next online browser.
    pub async fn call_with_cancel(
        &self,
        action: &str,
        params: Value,
        cancel_token: &CancellationToken,
        timeout_ms: u64,
    ) -> Result<Value, FeiyuError> {
        let mut sessions: Vec<(u64, mpsc::UnboundedSender<String>)> = {
            let guard = self.inner.lock().unwrap();
            guard
                .sessions
                .values()
                .map(|s| (s.conn_id, s.tx.clone()))
                .collect()
        };
        if sessions.is_empty() {
            return Err(FeiyuError::new(
                "BROWSER_NOT_CONNECTED",
                "Feiyutai browser extension is not connected",
                "请在肥鱼台宿主“浏览器扩展”页按 3 步引导加载扩展并确认连接绿灯。",
            ));
        }
        // Try most recently connected browser session first
        sessions.sort_by(|a, b| b.0.cmp(&a.0));

        let timeout = Duration::from_millis(timeout_ms.clamp(1_000, 60_000));
        let mut last_tab_not_found: Option<FeiyuError> = None;

        for (conn_id, tx) in sessions {
            match self
                .call_session(conn_id, tx, action, params.clone(), cancel_token, timeout)
                .await
            {
                Ok(data) => return Ok(data),
                Err(err) if err.code == "BROWSER_TAB_NOT_FOUND" => {
                    last_tab_not_found = Some(err);
                    continue;
                }
                Err(err) => return Err(err),
            }
        }

        Err(last_tab_not_found.unwrap_or_else(|| {
            FeiyuError::new(
                "BROWSER_TAB_NOT_FOUND",
                "No open browser tab matched the requested urlPattern",
                "请确认目标网页已在 Edge/Chrome 中打开。",
            )
        }))
    }

    /// Broadcast cancel to ALL active browser extension sessions to clear banners & locks.
    pub fn send_cancel(&self) {
        let txs: Vec<mpsc::UnboundedSender<String>> = {
            let guard = self.inner.lock().unwrap();
            guard.sessions.values().map(|s| s.tx.clone()).collect()
        };
        for tx in txs {
            let _ = tx.send(
                json!({
                    "requestId": Uuid::new_v4().to_string(),
                    "action": "browser.cancel",
                    "params": {}
                })
                .to_string(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_manifest_version_matches_host_version() {
        let manifest: Value = serde_json::from_str(EXT_MANIFEST_JSON).unwrap();
        assert_eq!(
            manifest["version"].as_str(),
            Some(EXTENSION_VERSION),
            "extensions/feiyutai-bridge/manifest.json version must match CARGO_PKG_VERSION"
        );
    }

    #[tokio::test]
    async fn browser_bridge_roundtrip_and_cancellation_token_abort() {
        let bridge = BrowserBridge::new_with_token(
            PathBuf::from("/tmp/ext"),
            true,
            "test-token-1".into(),
        );
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        {
            let mut guard = bridge.inner.lock().unwrap();
            guard.sessions.insert(
                1,
                ExtensionSession {
                    conn_id: 1,
                    tx,
                    version: Some(EXTENSION_VERSION.into()),
                },
            );
        }

        let b2 = bridge.clone();
        let responder = tokio::spawn(async move {
            if let Some(line) = rx.recv().await {
                let v: Value = serde_json::from_str(&line).unwrap();
                let rid = v["requestId"].as_str().unwrap().to_string();
                let (_, sender) = b2.inner.lock().unwrap().pending.remove(&rid).unwrap();
                let _ = sender.send(Ok(json!({ "matched": "#invoice", "value": "123456" })));
            }
            rx.recv().await
        });

        let sample_pat = format!("https://{}/*", ["oa", "example", "com"].join("."));
        let token = CancellationToken::new();
        let res = bridge
            .call_with_cancel(
                "browser.fill",
                json!({ "urlPattern": sample_pat }),
                &token,
                5000,
            )
            .await
            .unwrap();
        assert_eq!(res["matched"], "#invoice");

        let cancel_tok = CancellationToken::new();
        let cancel_clone = cancel_tok.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            cancel_clone.cancel();
        });
        let err = bridge
            .call_with_cancel(
                "browser.waitFor",
                json!({ "urlPattern": sample_pat }),
                &cancel_tok,
                5000,
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, "EXECUTION_CANCELLED");

        let _ = responder.await;
    }

    #[tokio::test]
    async fn multi_browser_sessions_survive_old_disconnect_and_route_to_matching_tab() {
        let bridge = BrowserBridge::new_with_token(
            PathBuf::from("/tmp/ext"),
            true,
            "multi-browser-token".into(),
        );

        // Connect browser session 1 (e.g. Chrome — has the target tab)
        let (ext1_client, ext1_server) = tokio::io::duplex(8192);
        let b1 = bridge.clone();
        let h1 = tokio::spawn(async move { b1.handle_ipc_connection(ext1_server).await });
        let (r1, mut w1) = tokio::io::split(ext1_client);
        let mut l1 = BufReader::new(r1).lines();
        w1.write_all(b"{\"role\":\"extension\",\"token\":\"multi-browser-token\"}\n{\"type\":\"hello\",\"extensionVersion\":\"0.3.0\"}\n")
            .await
            .unwrap();
        w1.flush().await.unwrap();
        let _ack1 = l1.next_line().await.unwrap().unwrap();

        // Connect browser session 2 (e.g. Edge — does NOT have the target tab)
        let (ext2_client, ext2_server) = tokio::io::duplex(8192);
        let b2 = bridge.clone();
        let h2 = tokio::spawn(async move { b2.handle_ipc_connection(ext2_server).await });
        let (r2, mut w2) = tokio::io::split(ext2_client);
        let mut l2 = BufReader::new(r2).lines();
        w2.write_all(b"{\"role\":\"extension\",\"token\":\"multi-browser-token\"}\n{\"type\":\"hello\",\"extensionVersion\":\"0.3.0\"}\n")
            .await
            .unwrap();
        w2.flush().await.unwrap();
        let _ack2 = l2.next_line().await.unwrap().unwrap();

        assert_eq!(bridge.status().connected_browsers, 2);

        // Session 2 responds BROWSER_TAB_NOT_FOUND; Bridge must fall back to Session 1 and succeed!
        let resp2 = tokio::spawn(async move {
            if let Ok(Some(req_line)) = l2.next_line().await {
                let req: Value = serde_json::from_str(&req_line).unwrap();
                let reply = json!({
                    "requestId": req["requestId"],
                    "ok": false,
                    "error": FeiyuError::new("BROWSER_TAB_NOT_FOUND", "not in edge", "check tab")
                });
                let _ = w2.write_all(format!("{reply}\n").as_bytes()).await;
                let _ = w2.flush().await;
            }
            // Drop w2 to simulate Edge disconnecting
        });
        let resp1 = tokio::spawn(async move {
            if let Ok(Some(req_line)) = l1.next_line().await {
                let req: Value = serde_json::from_str(&req_line).unwrap();
                let reply = json!({
                    "requestId": req["requestId"],
                    "ok": true,
                    "data": { "title": "Chrome Tab", "elements": [] }
                });
                let _ = w1.write_all(format!("{reply}\n").as_bytes()).await;
                let _ = w1.flush().await;
            }
            // Keep w1 alive briefly
            tokio::time::sleep(Duration::from_millis(80)).await;
        });

        let sample_pat = format!("https://{}/*", ["oa", "example", "com"].join("."));
        let tok = CancellationToken::new();
        let data = bridge
            .call_with_cancel("browser.snapshot", json!({ "urlPattern": sample_pat }), &tok, 5000)
            .await
            .unwrap();
        assert_eq!(data["title"], "Chrome Tab");

        // After session 2 disconnects, session 1 MUST still be online!
        let _ = resp2.await;
        let _ = h2.await;
        assert!(bridge.status().connected);
        assert_eq!(bridge.status().connected_browsers, 1);

        let _ = resp1.await;
        h1.abort();
    }

    #[tokio::test]
    async fn ipc_rejects_bad_token_and_forbids_cli_mutation_actions() {
        let bridge = BrowserBridge::new_with_token(
            PathBuf::from("/tmp/ext"),
            true,
            "secret-bridge-token".into(),
        );
        let sample_pat = format!("https://{}/*", ["oa", "example", "com"].join("."));

        // 1. Missing or invalid token MUST be rejected with PERMISSION_DENIED
        let (bad_client, bad_server) = tokio::io::duplex(4096);
        let b1 = bridge.clone();
        let h1 = tokio::spawn(async move { b1.handle_ipc_connection(bad_server).await });
        {
            let (r, mut w) = tokio::io::split(bad_client);
            w.write_all(b"{\"role\":\"cli\",\"token\":\"wrong-token\"}\n")
                .await
                .unwrap();
            w.flush().await.unwrap();
            let mut lines = BufReader::new(r).lines();
            let resp_line = lines.next_line().await.unwrap().unwrap();
            let resp: Value = serde_json::from_str(&resp_line).unwrap();
            assert_eq!(resp["ok"], false);
            assert_eq!(resp["error"]["code"], "PERMISSION_DENIED");
        }
        let _ = h1.await;

        // 2. Valid token with role=cli calling browser.fill MUST be rejected with PERMISSION_DENIED
        let (cli_client, cli_server) = tokio::io::duplex(4096);
        let b2 = bridge.clone();
        let h2 = tokio::spawn(async move { b2.handle_ipc_connection(cli_server).await });
        {
            let (r, mut w) = tokio::io::split(cli_client);
            let req = json!({ "action": "browser.fill", "params": { "urlPattern": sample_pat } });
            w.write_all(
                format!("{{\"role\":\"cli\",\"token\":\"secret-bridge-token\"}}\n{req}\n")
                    .as_bytes(),
            )
            .await
            .unwrap();
            w.flush().await.unwrap();
            let mut lines = BufReader::new(r).lines();
            let resp_line = lines.next_line().await.unwrap().unwrap();
            let resp: Value = serde_json::from_str(&resp_line).unwrap();
            assert_eq!(resp["ok"], false);
            assert_eq!(resp["error"]["code"], "PERMISSION_DENIED");
        }
        let _ = h2.await;
    }
}
