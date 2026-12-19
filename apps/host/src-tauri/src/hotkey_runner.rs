use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};

pub const HEADLESS_MAX_CONCURRENCY: usize = 2;
pub const HEADLESS_MIN_INTERVAL_SECS: u64 = 2;
pub const HEADLESS_HARD_TIMEOUT_SECS: u64 = 60;

#[derive(Debug, Clone)]
pub struct HotkeyBinding {
    pub tool_id: String,
    pub handler: String,
    pub keys: String,
}

#[derive(Debug, Clone)]
pub struct HeadlessRunInfo {
    #[allow(dead_code)]
    pub tool_id: String,
    #[allow(dead_code)]
    pub handler: String,
    pub promoted_to_foreground: bool,
}

#[derive(Default)]
struct HotkeyInner {
    bindings: HashMap<Shortcut, HotkeyBinding>,
    last_triggered: HashMap<(String, String), Instant>,
    active_headless: HashMap<String, HeadlessRunInfo>,
}

/// Coordinates tool background hotkey registrations, concurrency cap (<= 2),
/// per-trigger minimum interval (>= 2s), and 60s headless timeout / foreground promotion.
#[derive(Default)]
pub struct HotkeyManager {
    inner: Mutex<HotkeyInner>,
}

impl HotkeyManager {
    pub fn replace_bindings(&self, new_bindings: HashMap<Shortcut, HotkeyBinding>) -> Vec<Shortcut> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let old: Vec<Shortcut> = inner.bindings.keys().copied().collect();
        inner.bindings = new_bindings;
        old
    }

    pub fn lookup(&self, shortcut: &Shortcut) -> Option<HotkeyBinding> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.bindings.get(shortcut).cloned()
    }

    /// Enforce concurrency cap (<= 2) and minimum interval (>= 2s) before launching a headless window.
    pub fn try_reserve_headless(
        &self,
        window_label: &str,
        tool_id: &str,
        handler: &str,
        now: Instant,
    ) -> Result<(), String> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let key = (tool_id.to_string(), handler.to_string());

        if let Some(last) = inner.last_triggered.get(&key) {
            if now.duration_since(*last) < Duration::from_secs(HEADLESS_MIN_INTERVAL_SECS) {
                return Err("Trigger throttled: minimum interval is 2 seconds.".to_string());
            }
        }

        let active_count = inner
            .active_headless
            .values()
            .filter(|r| !r.promoted_to_foreground)
            .count();
        if active_count >= HEADLESS_MAX_CONCURRENCY {
            return Err("Headless trigger concurrency limit (2) reached.".to_string());
        }

        inner.last_triggered.insert(key, now);
        inner.active_headless.insert(
            window_label.to_string(),
            HeadlessRunInfo {
                tool_id: tool_id.to_string(),
                handler: handler.to_string(),
                promoted_to_foreground: false,
            },
        );
        Ok(())
    }

    pub fn mark_promoted(&self, window_label: &str) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(info) = inner.active_headless.get_mut(window_label) {
            info.promoted_to_foreground = true;
        }
    }

    pub fn is_still_headless(&self, window_label: &str) -> bool {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .active_headless
            .get(window_label)
            .map(|i| !i.promoted_to_foreground)
            .unwrap_or(false)
    }

    pub fn finish_headless(&self, window_label: &str) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.active_headless.remove(window_label);
    }
}

/// Parse declarative shortcut strings such as `CmdOrCtrl+Alt+I`, `Ctrl+Shift+K`, `Alt+F2`.
pub fn parse_shortcut_string(raw: &str) -> Result<Shortcut, String> {
    let parts: Vec<&str> = raw
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return Err("Empty shortcut string".to_string());
    }

    let mut mods = Modifiers::empty();
    let mut key_code: Option<Code> = None;

    for part in parts {
        let upper = part.to_ascii_uppercase();
        match upper.as_str() {
            "CMDORCTRL" | "COMMANDORCONTROL" => {
                #[cfg(target_os = "macos")]
                {
                    mods |= Modifiers::SUPER;
                }
                #[cfg(not(target_os = "macos"))]
                {
                    mods |= Modifiers::CONTROL;
                }
            }
            "CTRL" | "CONTROL" => mods |= Modifiers::CONTROL,
            "CMD" | "COMMAND" | "SUPER" | "META" => mods |= Modifiers::SUPER,
            "ALT" | "OPTION" => mods |= Modifiers::ALT,
            "SHIFT" => mods |= Modifiers::SHIFT,
            _ => {
                if key_code.is_some() {
                    return Err(format!("Multiple key codes in shortcut '{raw}'"));
                }
                key_code = Some(parse_key_code(&upper)?);
            }
        }
    }

    let code = key_code.ok_or_else(|| format!("Shortcut '{raw}' is missing a main key"))?;
    let mods_opt = if mods.is_empty() { None } else { Some(mods) };
    Ok(Shortcut::new(mods_opt, code))
}

fn parse_key_code(upper: &str) -> Result<Code, String> {
    let code = match upper {
        "A" => Code::KeyA,
        "B" => Code::KeyB,
        "C" => Code::KeyC,
        "D" => Code::KeyD,
        "E" => Code::KeyE,
        "F" => Code::KeyF,
        "G" => Code::KeyG,
        "H" => Code::KeyH,
        "I" => Code::KeyI,
        "J" => Code::KeyJ,
        "K" => Code::KeyK,
        "L" => Code::KeyL,
        "M" => Code::KeyM,
        "N" => Code::KeyN,
        "O" => Code::KeyO,
        "P" => Code::KeyP,
        "Q" => Code::KeyQ,
        "R" => Code::KeyR,
        "S" => Code::KeyS,
        "T" => Code::KeyT,
        "U" => Code::KeyU,
        "V" => Code::KeyV,
        "W" => Code::KeyW,
        "X" => Code::KeyX,
        "Y" => Code::KeyY,
        "Z" => Code::KeyZ,
        "0" => Code::Digit0,
        "1" => Code::Digit1,
        "2" => Code::Digit2,
        "3" => Code::Digit3,
        "4" => Code::Digit4,
        "5" => Code::Digit5,
        "6" => Code::Digit6,
        "7" => Code::Digit7,
        "8" => Code::Digit8,
        "9" => Code::Digit9,
        "F1" => Code::F1,
        "F2" => Code::F2,
        "F3" => Code::F3,
        "F4" => Code::F4,
        "F5" => Code::F5,
        "F6" => Code::F6,
        "F7" => Code::F7,
        "F8" => Code::F8,
        "F9" => Code::F9,
        "F10" => Code::F10,
        "F11" => Code::F11,
        "F12" => Code::F12,
        "SPACE" => Code::Space,
        "ENTER" | "RETURN" => Code::Enter,
        "TAB" => Code::Tab,
        "." | "PERIOD" => Code::Period,
        "," | "COMMA" => Code::Comma,
        "/" | "SLASH" => Code::Slash,
        _ => return Err(format!("Unsupported shortcut key '{upper}'")),
    };
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cross_platform_shortcut_strings() {
        assert!(parse_shortcut_string("CmdOrCtrl+Alt+I").is_ok());
        assert!(parse_shortcut_string("Ctrl+Shift+L").is_ok());
        assert!(parse_shortcut_string("Alt+F8").is_ok());
        assert!(parse_shortcut_string("CmdOrCtrl+").is_err());
        assert!(parse_shortcut_string("UnknownKey").is_err());
    }

    #[test]
    fn enforces_headless_min_interval_and_concurrency_cap() {
        let mgr = HotkeyManager::default();
        let t0 = Instant::now();

        // First trigger succeeds
        assert!(mgr.try_reserve_headless("tool-1", "com.example.a", "onCap", t0).is_ok());
        // Same trigger within 2s is throttled
        assert!(mgr
            .try_reserve_headless("tool-2", "com.example.a", "onCap", t0 + Duration::from_secs(1))
            .is_err());
        // Second different trigger succeeds (concurrency = 2)
        assert!(mgr
            .try_reserve_headless("tool-2", "com.example.b", "onCap", t0 + Duration::from_secs(1))
            .is_ok());
        // Third concurrent headless trigger rejected (cap = 2)
        assert!(mgr
            .try_reserve_headless("tool-3", "com.example.c", "onCap", t0 + Duration::from_secs(3))
            .is_err());

        // Promoting tool-1 to foreground frees a headless concurrency slot
        mgr.mark_promoted("tool-1");
        assert!(!mgr.is_still_headless("tool-1"));
        assert!(mgr
            .try_reserve_headless("tool-3", "com.example.c", "onCap", t0 + Duration::from_secs(3))
            .is_ok());

        // Finishing tool-2 releases slot
        mgr.finish_headless("tool-2");
        assert!(!mgr.is_still_headless("tool-2"));
    }
}
