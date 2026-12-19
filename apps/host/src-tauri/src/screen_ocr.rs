use base64::Engine;
use feiyu_contract::FeiyuError;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRegionResult {
    pub image: String,
    pub width: u32,
    pub height: u32,
    pub mime_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrBox {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrBlock {
    pub text: String,
    pub confidence: f64,
    #[serde(rename = "box")]
    pub bbox: OcrBox,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrRecognizeResult {
    pub text: String,
    pub blocks: Vec<OcrBlock>,
}

/// Manages opaque screen-capture image handles strictly isolated per `tool_id`.
/// Temporary PNG files are deleted when the owning tool window closes or uninstalls.
#[derive(Default)]
pub struct ImageHandleRegistry {
    entries: Mutex<HashMap<String, (String, PathBuf)>>,
}

impl ImageHandleRegistry {
    pub fn register(&self, tool_id: &str, path: PathBuf) -> String {
        let handle = format!("img_{}", Uuid::new_v4().simple());
        if let Ok(mut map) = self.entries.lock() {
            map.insert(handle.clone(), (tool_id.to_string(), path));
        }
        handle
    }

    pub fn resolve(&self, tool_id: &str, handle: &str) -> Result<PathBuf, FeiyuError> {
        let map = self.entries.lock().map_err(|_| {
            FeiyuError::new(
                "HOST_INTERNAL_ERROR",
                "Image handle registry lock poisoned",
                "Restart Feiyutai host and retry.",
            )
        })?;
        match map.get(handle) {
            Some((owner, path)) if owner == tool_id => {
                if path.exists() {
                    Ok(path.clone())
                } else {
                    Err(FeiyuError::new(
                        "INVALID_ARGUMENT",
                        format!("Image handle '{handle}' temporary file is no longer available"),
                        "请重新调用 screen.captureRegion 获取截图。",
                    ))
                }
            }
            Some(_) => Err(FeiyuError::new(
                "PERMISSION_DENIED",
                format!("Image handle '{handle}' does not belong to tool '{tool_id}'"),
                "工具只能读取自己发起截屏生成的图片句柄。",
            )),
            None => Err(FeiyuError::new(
                "INVALID_ARGUMENT",
                format!("Unknown or expired image handle '{handle}'"),
                "请先调用 FeiyuHost.screen.captureRegion() 获取有效的图片句柄。",
            )),
        }
    }

    pub fn clear_tool(&self, tool_id: &str) {
        if let Ok(mut map) = self.entries.lock() {
            let mut to_remove = Vec::new();
            for (h, (owner, path)) in map.iter() {
                if owner == tool_id {
                    let _ = fs::remove_file(path);
                    to_remove.push(h.clone());
                }
            }
            for h in to_remove {
                map.remove(&h);
            }
        }
    }
}

impl Drop for ImageHandleRegistry {
    fn drop(&mut self) {
        if let Ok(mut map) = self.entries.lock() {
            for (_, (_, path)) in map.drain() {
                let _ = fs::remove_file(path);
            }
        }
    }
}

pub fn private_capture_dir() -> Result<PathBuf, FeiyuError> {
    let dir = std::env::temp_dir().join("feiyutai-captures");
    fs::create_dir_all(&dir).map_err(|e| {
        FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            format!("Failed to create capture temp dir: {e}"),
            "检查系统临时目录写权限。",
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

/// Read PNG dimensions directly from IHDR header (bytes 16..24).
pub fn read_png_dimensions(png_bytes: &[u8]) -> Result<(u32, u32), FeiyuError> {
    const PNG_SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if png_bytes.len() < 24 || png_bytes[0..8] != PNG_SIG || &png_bytes[12..16] != b"IHDR" {
        return Err(FeiyuError::new(
            "INVALID_ARGUMENT",
            "Captured image is not a valid PNG",
            "请重试区域截屏。",
        ));
    }
    let width = u32::from_be_bytes([png_bytes[16], png_bytes[17], png_bytes[18], png_bytes[19]]);
    let height = u32::from_be_bytes([png_bytes[20], png_bytes[21], png_bytes[22], png_bytes[23]]);
    Ok((width, height))
}

#[cfg(any(target_os = "windows", test))]
fn encode_rgba_to_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, FeiyuError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| {
            FeiyuError::new(
                "HOST_INTERNAL_ERROR",
                format!("PNG header error: {e}"),
                "请重试截屏。",
            )
        })?;
        writer.write_image_data(rgba).map_err(|e| {
            FeiyuError::new(
                "HOST_INTERNAL_ERROR",
                format!("PNG encode error: {e}"),
                "请重试截屏。",
            )
        })?;
    }
    Ok(out)
}

/// Resolve an image reference (either an opaque `ImageHandleRegistry` handle or a `data:image/...;base64,...` URL)
/// into raw PNG bytes + a readable local file path (optional temp cleanup guard).
pub struct ResolvedImageFile {
    pub path: PathBuf,
    cleanup_on_drop: bool,
}

impl Drop for ResolvedImageFile {
    fn drop(&mut self) {
        if self.cleanup_on_drop {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub fn resolve_image_input(
    tool_id: &str,
    image_ref: &str,
    registry: &ImageHandleRegistry,
) -> Result<ResolvedImageFile, FeiyuError> {
    let trimmed = image_ref.trim();
    if trimmed.is_empty() {
        return Err(FeiyuError::new(
            "INVALID_ARGUMENT",
            "Missing 'image' parameter",
            "请传入 screen.captureRegion() 返回的图片句柄或 data:image/png;base64,...。",
        ));
    }

    if let Some(rest) = trimmed.strip_prefix("data:image/") {
        let Some((_, b64)) = rest.split_once(";base64,") else {
            return Err(FeiyuError::new(
                "INVALID_ARGUMENT",
                "Invalid image data URL (missing ;base64,)",
                "请传入合法的 base64 图片数据 URL。",
            ));
        };
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64.trim())
            .map_err(|e| {
                FeiyuError::new(
                    "INVALID_ARGUMENT",
                    format!("Failed to decode base64 image: {e}"),
                    "请检查图片 base64 编码是否完整。",
                )
            })?;
        let dir = private_capture_dir()?;
        let tmp_path = dir.join(format!("inline_{}.png", Uuid::new_v4().simple()));
        fs::write(&tmp_path, &bytes).map_err(|e| {
            FeiyuError::new(
                "HOST_INTERNAL_ERROR",
                format!("Failed to stage inline image: {e}"),
                "检查系统临时目录权限。",
            )
        })?;
        return Ok(ResolvedImageFile {
            path: tmp_path,
            cleanup_on_drop: true,
        });
    }

    let path = registry.resolve(tool_id, trimmed)?;
    Ok(ResolvedImageFile {
        path,
        cleanup_on_drop: false,
    })
}

pub fn read_image_as_base64_data_url(
    tool_id: &str,
    image_ref: &str,
    registry: &ImageHandleRegistry,
) -> Result<String, FeiyuError> {
    let trimmed = image_ref.trim();
    if trimmed.starts_with("data:image/") && trimmed.contains(";base64,") {
        return Ok(trimmed.to_string());
    }
    let path = registry.resolve(tool_id, trimmed)?;
    let bytes = fs::read(&path).map_err(|e| {
        FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            format!("Failed to read captured image: {e}"),
            "请重新截屏后再试。",
        )
    })?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(format!("data:image/png;base64,{b64}"))
}

// --- Interactive Region Screen Capture ---

pub async fn capture_region(
    tool_id: &str,
    _hint: Option<&str>,
    registry: &ImageHandleRegistry,
    cancel_token: &CancellationToken,
) -> Result<CaptureRegionResult, FeiyuError> {
    #[cfg(target_os = "macos")]
    {
        capture_region_macos(tool_id, registry, cancel_token).await
    }
    #[cfg(target_os = "windows")]
    {
        capture_region_windows(tool_id, registry, cancel_token).await
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (tool_id, registry, cancel_token);
        Err(FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            "Interactive region capture is only supported on macOS and Windows",
            "请在 macOS 或 Windows 桌面端使用 screen.captureRegion。",
        ))
    }
}

#[cfg(target_os = "macos")]
async fn capture_region_macos(
    tool_id: &str,
    registry: &ImageHandleRegistry,
    cancel_token: &CancellationToken,
) -> Result<CaptureRegionResult, FeiyuError> {
    let dir = private_capture_dir()?;
    let tmp_path = dir.join(format!("shot_{}.png", Uuid::new_v4().simple()));

    let mut child = tokio::process::Command::new("/usr/sbin/screencapture")
        .args(["-i", "-x", "-t", "png"])
        .arg(&tmp_path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| {
            FeiyuError::new(
                "HOST_INTERNAL_ERROR",
                format!("Failed to invoke macOS screencapture: {e}"),
                "确认系统自带 /usr/sbin/screencapture 可用。",
            )
        })?;

    let mut stderr_pipe = child.stderr.take();
    let status = tokio::select! {
        _ = cancel_token.cancelled() => {
            let _ = child.kill().await;
            let _ = fs::remove_file(&tmp_path);
            return Err(FeiyuError::new(
                "EXECUTION_CANCELLED",
                "Screen capture aborted by Kill Switch",
                "截屏已被全局急停中止。",
            ));
        }
        res = child.wait() => {
            res.map_err(|e| {
                let _ = fs::remove_file(&tmp_path);
                FeiyuError::new(
                    "HOST_INTERNAL_ERROR",
                    format!("screencapture process failed: {e}"),
                    "请重试截屏。",
                )
            })?
        }
    };
    let _ = status;
    let mut stderr_bytes = Vec::new();
    if let Some(ref mut pipe) = stderr_pipe {
        use tokio::io::AsyncReadExt;
        let _ = pipe.read_to_end(&mut stderr_bytes).await;
    }
    let stderr = String::from_utf8_lossy(&stderr_bytes).to_string();
    if !tmp_path.exists() || fs::metadata(&tmp_path).map(|m| m.len()).unwrap_or(0) == 0 {
        let _ = fs::remove_file(&tmp_path);
        let lower_err = stderr.to_ascii_lowercase();
        if lower_err.contains("could not create image")
            || lower_err.contains("permission")
            || lower_err.contains("denied")
        {
            return Err(FeiyuError::new(
                "PERMISSION_DENIED",
                "macOS Screen Recording permission is required for screen.captureRegion",
                "请在「系统设置 → 隐私与安全性 → 录屏与系统录音」中勾选“肥鱼台（Feiyutai）”，并重新打开肥鱼台后再试。",
            ));
        }
        return Err(FeiyuError::new(
            "USER_CANCELLED",
            "User cancelled region capture",
            "用户已按 Esc 取消框选截屏。",
        ));
    }

    let bytes = fs::read(&tmp_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            format!("Failed to read captured PNG: {e}"),
            "请重试截屏。",
        )
    })?;
    let (width, height) = read_png_dimensions(&bytes).inspect_err(|_| {
        let _ = fs::remove_file(&tmp_path);
    })?;

    let handle = registry.register(tool_id, tmp_path);
    Ok(CaptureRegionResult {
        image: handle,
        width,
        height,
        mime_type: "image/png".to_string(),
    })
}

#[cfg(target_os = "windows")]
async fn capture_region_windows(
    tool_id: &str,
    registry: &ImageHandleRegistry,
    cancel_token: &CancellationToken,
) -> Result<CaptureRegionResult, FeiyuError> {
    use std::os::windows::process::CommandExt;
    use std::time::{Duration, Instant};
    use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let seq_before = unsafe { GetClipboardSequenceNumber() };
    let fg_before: usize = unsafe { GetForegroundWindow() }.0 as usize;

    // Launch native Windows 10/11 Snipping overlay (supports HiDPI, multi-monitor, Esc cancel)
    std::process::Command::new("explorer.exe")
        .arg("ms-screenclip:")
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| {
            FeiyuError::new(
                "HOST_INTERNAL_ERROR",
                format!("Failed to launch Windows screen snipping overlay: {e}"),
                "请确认 Windows 截图工具（Snipping Tool / ms-screenclip）可用。",
            )
        })?;

    let deadline = Instant::now() + Duration::from_secs(60);
    let mut captured_png: Option<(Vec<u8>, u32, u32)> = None;
    let mut overlay_hwnd: Option<usize> = None;
    let mut overlay_exited_at: Option<Instant> = None;

    while Instant::now() < deadline {
        tokio::select! {
            _ = cancel_token.cancelled() => {
                return Err(FeiyuError::new(
                    "EXECUTION_CANCELLED",
                    "Screen capture aborted by Kill Switch",
                    "截屏已被全局急停中止。",
                ));
            }
            _ = tokio::time::sleep(Duration::from_millis(150)) => {}
        }

        let seq_now = unsafe { GetClipboardSequenceNumber() };
        if seq_now != seq_before {
            let mut img_opt = arboard::Clipboard::new()
                .ok()
                .and_then(|mut cb| cb.get_image().ok());
            if img_opt.is_none() {
                // Brief single retry in case Snipping Tool is still flushing the DIB/PNG handle
                tokio::time::sleep(Duration::from_millis(150)).await;
                img_opt = arboard::Clipboard::new()
                    .ok()
                    .and_then(|mut cb| cb.get_image().ok());
            }
            if let Some(img) = img_opt {
                let w = img.width as u32;
                let h = img.height as u32;
                let png_bytes = encode_rgba_to_png(w, h, &img.bytes)?;
                captured_png = Some((png_bytes, w, h));
                break;
            }
            // Clipboard changed to non-image content while waiting: exit promptly as cancelled
            return Err(FeiyuError::new(
                "USER_CANCELLED",
                "Screen capture cancelled (clipboard updated with non-image content)",
                "未检测到截图图片（用户可能已取消框选或复制了其他内容）。",
            ));
        }

        // Detect Windows snipping overlay closing (e.g. user pressed Esc) so we don't hang 60s
        let fg_now: usize = unsafe { GetForegroundWindow() }.0 as usize;
        if overlay_hwnd.is_none() {
            if fg_now != 0 && fg_now != fg_before {
                overlay_hwnd = Some(fg_now);
            }
        } else if Some(fg_now) != overlay_hwnd {
            let exited_at = *overlay_exited_at.get_or_insert_with(Instant::now);
            if exited_at.elapsed() >= Duration::from_millis(650) {
                break;
            }
        }
    }

    let Some((png_bytes, width, height)) = captured_png else {
        return Err(FeiyuError::new(
            "USER_CANCELLED",
            "Screen capture timed out or was cancelled",
            "未检测到截图结果（用户可能已按 Esc 取消框选）。",
        ));
    };

    let dir = private_capture_dir()?;
    let tmp_path = dir.join(format!("shot_{}.png", Uuid::new_v4().simple()));
    fs::write(&tmp_path, &png_bytes).map_err(|e| {
        FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            format!("Failed to save captured PNG: {e}"),
            "检查临时目录写入权限。",
        )
    })?;

    let handle = registry.register(tool_id, tmp_path);
    Ok(CaptureRegionResult {
        image: handle,
        width,
        height,
        mime_type: "image/png".to_string(),
    })
}

// --- Dual-Platform System Native OCR ---

pub async fn ocr_recognize(
    tool_id: &str,
    image_ref: &str,
    lang: &str,
    registry: &ImageHandleRegistry,
) -> Result<OcrRecognizeResult, FeiyuError> {
    let resolved = resolve_image_input(tool_id, image_ref, registry)?;
    let path_owned = resolved.path.clone();
    let lang_owned = lang.to_string();

    let res = tokio::task::spawn_blocking(move || {
        // Keep `resolved` alive for the duration of native OCR call
        let _keep_alive = resolved;
        ocr_recognize_native_blocking(&path_owned, &lang_owned)
    })
    .await
    .map_err(|e| {
        FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            format!("OCR worker thread failed: {e}"),
            "请重试文字识别。",
        )
    })?;

    res
}

#[cfg(target_os = "macos")]
mod macos_vision {
    use super::*;
    use std::ffi::{CStr, CString};
    use std::os::raw::c_char;

    extern "C" {
        fn feiyu_macos_ocr_recognize(image_path: *const c_char, lang: *const c_char) -> *mut c_char;
        fn feiyu_macos_ocr_free(ptr: *mut c_char);
    }

    #[derive(Deserialize)]
    struct NativeOcrEnvelope {
        ok: bool,
        text: Option<String>,
        blocks: Option<Vec<OcrBlock>>,
        code: Option<String>,
        message: Option<String>,
    }

    pub fn recognize(image_path: &Path, lang: &str) -> Result<OcrRecognizeResult, FeiyuError> {
        let c_path = CString::new(image_path.to_string_lossy().as_bytes()).map_err(|_| {
            FeiyuError::new("INVALID_ARGUMENT", "Invalid image path", "请重试截屏。")
        })?;
        let c_lang = CString::new(lang).unwrap_or_else(|_| CString::new("auto").unwrap());

        let raw_ptr = unsafe { feiyu_macos_ocr_recognize(c_path.as_ptr(), c_lang.as_ptr()) };
        if raw_ptr.is_null() {
            return Err(FeiyuError::new(
                "HOST_INTERNAL_ERROR",
                "macOS Vision OCR returned null response",
                "请重试文字识别。",
            ));
        }

        let json_str = unsafe {
            let s = CStr::from_ptr(raw_ptr).to_string_lossy().into_owned();
            feiyu_macos_ocr_free(raw_ptr);
            s
        };

        let env: NativeOcrEnvelope = serde_json::from_str(&json_str).map_err(|e| {
            FeiyuError::new(
                "HOST_INTERNAL_ERROR",
                format!("Failed to parse macOS Vision OCR output: {e}"),
                "请重试文字识别。",
            )
        })?;

        if !env.ok {
            return Err(FeiyuError::new(
                env.code.unwrap_or_else(|| "HOST_INTERNAL_ERROR".to_string()),
                env.message.unwrap_or_else(|| "macOS Vision OCR error".to_string()),
                "确认图片格式正常后重试。",
            ));
        }

        Ok(OcrRecognizeResult {
            text: env.text.unwrap_or_default(),
            blocks: env.blocks.unwrap_or_default(),
        })
    }
}

#[cfg(target_os = "windows")]
mod windows_ocr {
    use super::*;
    use windows::core::HSTRING;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::BitmapDecoder;
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

    pub fn recognize(image_path: &Path, lang: &str) -> Result<OcrRecognizeResult, FeiyuError> {
        let bytes = fs::read(image_path).map_err(|e| {
            FeiyuError::new(
                "INVALID_ARGUMENT",
                format!("Failed to read image for Windows OCR: {e}"),
                "请重新截屏后再试。",
            )
        })?;

        let engine = build_ocr_engine(lang)?;

        let stream = InMemoryRandomAccessStream::new().map_err(win_err)?;
        let writer = DataWriter::CreateDataWriter(&stream).map_err(win_err)?;
        writer.WriteBytes(&bytes).map_err(win_err)?;
        writer.StoreAsync().map_err(win_err)?.get().map_err(win_err)?;
        writer.FlushAsync().map_err(win_err)?.get().map_err(win_err)?;
        stream.Seek(0).map_err(win_err)?;

        let decoder = BitmapDecoder::CreateAsync(&stream)
            .map_err(win_err)?
            .get()
            .map_err(win_err)?;
        let bitmap = decoder
            .GetSoftwareBitmapAsync()
            .map_err(win_err)?
            .get()
            .map_err(win_err)?;

        let result = engine
            .RecognizeAsync(&bitmap)
            .map_err(win_err)?
            .get()
            .map_err(win_err)?;

        let mut lines_text = Vec::new();
        let mut blocks = Vec::new();

        let lines = result.Lines().map_err(win_err)?;
        for i in 0..lines.Size().map_err(win_err)? {
            let line = lines.GetAt(i).map_err(win_err)?;
            let raw_text = line.Text().map_err(win_err)?.to_string();
            let text = normalize_winrt_cjk_spacing(&raw_text);
            if text.is_empty() {
                continue;
            }
            lines_text.push(text.clone());

            let words = line.Words().map_err(win_err)?;
            let mut min_x = f32::MAX;
            let mut min_y = f32::MAX;
            let mut max_x = 0.0f32;
            let mut max_y = 0.0f32;
            let mut has_word = false;
            for w_idx in 0..words.Size().map_err(win_err)? {
                if let Ok(word) = words.GetAt(w_idx) {
                    if let Ok(rect) = word.BoundingRect() {
                        has_word = true;
                        min_x = min_x.min(rect.X);
                        min_y = min_y.min(rect.Y);
                        max_x = max_x.max(rect.X + rect.Width);
                        max_y = max_y.max(rect.Y + rect.Height);
                    }
                }
            }
            let bbox = if has_word {
                OcrBox {
                    x: min_x.round() as i64,
                    y: min_y.round() as i64,
                    width: (max_x - min_x).max(0.0).round() as i64,
                    height: (max_y - min_y).max(0.0).round() as i64,
                }
            } else {
                OcrBox {
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                }
            };

            blocks.push(OcrBlock {
                text,
                confidence: 0.9,
                bbox,
            });
        }

        let full_text = if lines_text.is_empty() {
            normalize_winrt_cjk_spacing(&result.Text().map_err(win_err)?.to_string())
        } else {
            lines_text.join("\n")
        };

        Ok(OcrRecognizeResult {
            text: full_text,
            blocks,
        })
    }

    fn build_ocr_engine(lang: &str) -> Result<OcrEngine, FeiyuError> {
        let want_zh = lang == "zh-Hans" || lang == "auto";
        let target_tag = if lang == "en" { "en-US" } else { "zh-Hans-CN" };

        if let Ok(l) = Language::CreateLanguage(&HSTRING::from(target_tag)) {
            if OcrEngine::IsLanguageSupported(&l).unwrap_or(false) {
                if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&l) {
                    return Ok(engine);
                }
            }
        }
        if want_zh {
            if let Ok(l) = Language::CreateLanguage(&HSTRING::from("zh-Hans")) {
                if OcrEngine::IsLanguageSupported(&l).unwrap_or(false) {
                    if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&l) {
                        return Ok(engine);
                    }
                }
            }
            if lang == "zh-Hans" {
                return Err(FeiyuError::new(
                    "OCR_LANGUAGE_MISSING",
                    "Windows OCR language pack 'zh-Hans' is not installed",
                    "请在「Windows 设置 → 时间和语言 → 语言和区域」中添加「中文（简体）」语言包并安装其“光学字符识别（OCR）”可选功能，完成后重试。",
                ));
            }
        }

        OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| {
            FeiyuError::new(
                "OCR_LANGUAGE_MISSING",
                "No Windows OCR language pack is available on this machine",
                "请在「Windows 设置 → 时间和语言 → 语言和区域」中安装「中文（简体）」或「英语」语言包及其 OCR 组件。",
            )
        })
    }

    fn win_err(e: windows::core::Error) -> FeiyuError {
        FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            format!("Windows OCR error: {e}"),
            "请确认系统 OCR 语言包正常后重试。",
        )
    }
}

#[allow(dead_code)]
fn is_cjk_or_fullwidth(c: char) -> bool {
    matches!(
        c,
        '\u{3000}'..='\u{303F}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FF00}'..='\u{FFEF}'
            | '¥'
    )
}

/// Normalize horizontal CJK spacing and fullwidth decimal points emitted by Windows WinRT OCR.
/// Preserves spaces between ASCII words/numbers (e.g. `"Hello World 123"`).
#[allow(dead_code)]
pub fn normalize_winrt_cjk_spacing(input: &str) -> String {
    let mut out_lines = Vec::new();
    for line in input.split('\n') {
        let chars: Vec<char> = line.chars().collect();
        let mut buf = String::with_capacity(line.len());
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == ' ' || c == '\t' {
                let mut j = i;
                while j < chars.len() && (chars[j] == ' ' || chars[j] == '\t') {
                    j += 1;
                }
                let prev = buf.chars().last();
                let next = chars.get(j).copied();
                let strip_cjk_gap = matches!((prev, next), (Some(p), Some(n)) if is_cjk_or_fullwidth(p) && is_cjk_or_fullwidth(n));
                let strip_decimal_gap = matches!((prev, next), (Some(p), Some(n)) if (p.is_ascii_digit() && n == '．') || (p == '．' && n.is_ascii_digit()));
                if !strip_cjk_gap && !strip_decimal_gap {
                    buf.push(' ');
                }
                i = j;
                continue;
            }
            if c == '．' {
                let prev_digit = buf.chars().last().map(|p| p.is_ascii_digit()).unwrap_or(false);
                let mut k = i + 1;
                while k < chars.len() && (chars[k] == ' ' || chars[k] == '\t') {
                    k += 1;
                }
                let next_digit = chars.get(k).map(|n| n.is_ascii_digit()).unwrap_or(false);
                if prev_digit && next_digit {
                    buf.push('.');
                    i = k;
                    continue;
                }
            }
            buf.push(c);
            i += 1;
        }
        out_lines.push(buf);
    }
    out_lines.join("\n")
}

fn ocr_recognize_native_blocking(
    image_path: &Path,
    lang: &str,
) -> Result<OcrRecognizeResult, FeiyuError> {
    #[cfg(target_os = "macos")]
    {
        macos_vision::recognize(image_path, lang)
    }
    #[cfg(target_os = "windows")]
    {
        windows_ocr::recognize(image_path, lang)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (image_path, lang);
        Err(FeiyuError::new(
            "HOST_INTERNAL_ERROR",
            "System native OCR is only supported on macOS and Windows",
            "请在 macOS 或 Windows 桌面端调用 ocr.recognize。",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolates_image_handles_by_tool_id_and_cleans_up() {
        let dir = private_capture_dir().unwrap();
        let p = dir.join(format!("test_handle_{}.png", Uuid::new_v4().simple()));
        let rgba = vec![255u8; 4 * 4 * 4];
        let png = encode_rgba_to_png(4, 4, &rgba).unwrap();
        fs::write(&p, &png).unwrap();

        let (w, h) = read_png_dimensions(&png).unwrap();
        assert_eq!((w, h), (4, 4));

        let reg = ImageHandleRegistry::default();
        let handle = reg.register("com.example.a", p.clone());
        assert!(reg.resolve("com.example.a", &handle).is_ok());
        assert_eq!(
            reg.resolve("com.example.b", &handle).unwrap_err().code,
            "PERMISSION_DENIED"
        );

        reg.clear_tool("com.example.a");
        assert!(!p.exists());
        assert_eq!(
            reg.resolve("com.example.a", &handle).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
    }

    #[test]
    fn resolves_inline_base64_data_url_and_cleans_up_temp_file() {
        let rgba = vec![200u8; 8 * 8 * 4];
        let png = encode_rgba_to_png(8, 8, &rgba).unwrap();
        let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
        let data_url = format!("data:image/png;base64,{b64}");

        let reg = ImageHandleRegistry::default();
        let temp_path = {
            let resolved = resolve_image_input("com.example.a", &data_url, &reg).unwrap();
            assert!(resolved.path.exists());
            resolved.path.clone()
        };
        assert!(!temp_path.exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn invokes_native_macos_vision_ocr_bridge_safely() {
        let dir = private_capture_dir().unwrap();
        let p = dir.join(format!("test_vision_{}.png", Uuid::new_v4().simple()));
        let rgba = vec![255u8; 64 * 32 * 4];
        let png = encode_rgba_to_png(64, 32, &rgba).unwrap();
        fs::write(&p, &png).unwrap();

        match ocr_recognize_native_blocking(&p, "zh-Hans") {
            Ok(res) => {
                assert!(res.text.is_empty());
                assert!(res.blocks.is_empty());
            }
            Err(e) => {
                // Inside restricted headless/sandboxed CI environments Vision XPC/Metal may be unavailable;
                // verify the ObjC FFI bridge still returns a structured FeiyuError cleanly without crashing.
                assert_eq!(e.code, "HOST_INTERNAL_ERROR");
            }
        }
        let _ = fs::remove_file(&p);
    }

    #[test]
    fn normalizes_winrt_cjk_spacing_and_preserves_english() {
        assert_eq!(normalize_winrt_cjk_spacing("发 票 代 码"), "发票代码");
        assert_eq!(
            normalize_winrt_cjk_spacing("Hello World 123"),
            "Hello World 123"
        );
        assert_eq!(
            normalize_winrt_cjk_spacing("价 税 合 计 （ 小 写 ） ： ¥ 1280 ． 50"),
            "价税合计（小写）：¥ 1280.50"
        );
        assert_eq!(normalize_winrt_cjk_spacing("1280．50"), "1280.50");

        // Exact raw Windows 11 Windows.Media.Ocr (zh-Hans-CN) output
        let raw_win11_ocr = "发 票 代 码\n发 票 号 码 ．\n开 票 日 期 ：\n增 值 税 电 子 普 通 发 票\n0440019001 1 1\n88997766\n2026 一 1 2 一 1 9\n购 买 方 名 称 ： 飞 鱼 台 氵 则 试 科 技 有 限 公 司\n价 税 合 计 （ 小 写 ） ： ¥ 1280 ． 50";
        let normalized = normalize_winrt_cjk_spacing(raw_win11_ocr);
        assert!(normalized.contains("发票代码\n发票号码．\n开票日期：\n增值税电子普通发票\n"));
        assert!(normalized.contains("购买方名称：飞鱼台氵则试科技有限公司\n"));
        assert!(normalized.contains("价税合计（小写）：¥ 1280.50"));
    }
}
