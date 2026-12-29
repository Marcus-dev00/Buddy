//! Unified configurable global hotkey manager for Buddy.
//!
//! Replaces the 3 separate hardcoded `RegisterHotKey` threads with one managed
//! Win32 message-loop thread that supports:
//! - Live rebinding without restarting Buddy (via `PostThreadMessageW(WM_APP + 1)`)
//! - Canonical shortcut parsing & validation (`Ctrl+Alt+B`, `Alt+Shift+S`, etc.)
//! - Duplicate & OS-level conflict detection reported to the UI via `get_hotkey_status`
//!   and `buddy://hotkey-conflicts` events.

use crate::screen_share::ScreenShareManager;
use crate::snip::{begin_snip_capture, SnipState};
use crate::win32_sensors::{handle_toggle_hotkey, AppSensorState};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

#[cfg(windows)]
use windows::Win32::Foundation::{LPARAM, WPARAM};
#[cfg(windows)]
use windows::Win32::System::Threading::GetCurrentThreadId;
#[cfg(windows)]
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_APP, WM_HOTKEY, WM_USER,
};

pub const DEFAULT_HOTKEY_TOGGLE: &str = "Ctrl+Alt+B";
pub const DEFAULT_HOTKEY_SNIP: &str = "Alt+Shift+S";
pub const DEFAULT_HOTKEY_SHARE: &str = "Alt+Shift+P";

const HOTKEY_ID_TOGGLE: i32 = 103;
const HOTKEY_ID_SNIP: i32 = 101;
const HOTKEY_ID_SHARE: i32 = 102;

#[cfg(windows)]
const WM_HOTKEY_RELOAD: u32 = WM_APP + 1;

// Platform-independent modifier bitmask (matches Win32 MOD_ALT/CONTROL/SHIFT/WIN values).
const BIT_ALT: u32 = 0x0001;
const BIT_CONTROL: u32 = 0x0002;
const BIT_SHIFT: u32 = 0x0004;
const BIT_WIN: u32 = 0x0008;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub mod_bits: u32,
    pub vk: u32,
    pub canonical: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HotkeyConfig {
    pub toggle: String,
    pub snip: String,
    pub share: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            toggle: DEFAULT_HOTKEY_TOGGLE.to_string(),
            snip: DEFAULT_HOTKEY_SNIP.to_string(),
            share: DEFAULT_HOTKEY_SHARE.to_string(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HotkeyBindingStatus {
    pub id: String, // "toggle" | "snip" | "share"
    pub shortcut: String,
    pub enabled: bool,
    pub registered: bool,
    pub conflict: Option<String>,
}

/// Parses a human-readable shortcut string such as `"Ctrl+Alt+B"` or `"Alt+Shift+S"`.
/// Returns `Ok(None)` when empty or explicitly `"disabled"` / `"none"`.
pub fn parse_hotkey_string(raw: &str) -> Result<Option<ParsedHotkey>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("disabled")
    {
        return Ok(None);
    }

    let mut mod_bits: u32 = 0;
    let mut key_token: Option<(u32, String)> = None;

    for part in trimmed.split('+') {
        let tok = part.trim();
        if tok.is_empty() {
            continue;
        }
        let lower = tok.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => mod_bits |= BIT_CONTROL,
            "alt" | "option" => mod_bits |= BIT_ALT,
            "shift" => mod_bits |= BIT_SHIFT,
            "win" | "meta" | "super" | "cmd" => mod_bits |= BIT_WIN,
            _ => {
                if key_token.is_some() {
                    return Err(format!("Multiple primary keys in shortcut '{trimmed}'"));
                }
                let parsed = parse_virtual_key(&lower)
                    .ok_or_else(|| format!("Unsupported key '{tok}' in shortcut '{trimmed}'"))?;
                key_token = Some(parsed);
            }
        }
    }

    if mod_bits == 0 {
        return Err(format!(
            "Shortcut '{trimmed}' must include at least one modifier (Ctrl, Alt, Shift, or Win)"
        ));
    }

    let (vk, key_label) = key_token
        .ok_or_else(|| format!("Shortcut '{trimmed}' is missing a primary key"))?;

    let mut parts: Vec<String> = Vec::with_capacity(5);
    if (mod_bits & BIT_CONTROL) != 0 {
        parts.push("Ctrl".to_string());
    }
    if (mod_bits & BIT_ALT) != 0 {
        parts.push("Alt".to_string());
    }
    if (mod_bits & BIT_SHIFT) != 0 {
        parts.push("Shift".to_string());
    }
    if (mod_bits & BIT_WIN) != 0 {
        parts.push("Win".to_string());
    }
    parts.push(key_label);

    Ok(Some(ParsedHotkey {
        mod_bits,
        vk,
        canonical: parts.join("+"),
    }))
}

fn parse_virtual_key(lower: &str) -> Option<(u32, String)> {
    // Single ASCII letter A-Z
    if lower.len() == 1 {
        let b = lower.as_bytes()[0];
        if b.is_ascii_alphabetic() {
            let up = b.to_ascii_uppercase();
            return Some((up as u32, (up as char).to_string()));
        }
        if b.is_ascii_digit() {
            return Some((b as u32, (b as char).to_string()));
        }
    }

    // Function keys F1-F12
    if let Some(rest) = lower.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=12).contains(&n) {
                return Some((0x70 + (n - 1), format!("F{n}")));
            }
        }
    }

    match lower {
        "space" => Some((0x20, "Space".to_string())),
        "tab" => Some((0x09, "Tab".to_string())),
        "enter" | "return" => Some((0x0D, "Enter".to_string())),
        "backspace" => Some((0x08, "Backspace".to_string())),
        "delete" | "del" => Some((0x2E, "Delete".to_string())),
        "insert" | "ins" => Some((0x2D, "Insert".to_string())),
        "home" => Some((0x24, "Home".to_string())),
        "end" => Some((0x23, "End".to_string())),
        "pageup" | "pgup" => Some((0x21, "PageUp".to_string())),
        "pagedown" | "pgdn" => Some((0x22, "PageDown".to_string())),
        "up" | "arrowup" => Some((0x26, "Up".to_string())),
        "down" | "arrowdown" => Some((0x28, "Down".to_string())),
        "left" | "arrowleft" => Some((0x25, "Left".to_string())),
        "right" | "arrowright" => Some((0x27, "Right".to_string())),
        "-" | "minus" => Some((0xBD, "-".to_string())),
        "=" | "equal" => Some((0xBB, "=".to_string())),
        "[" | "bracketleft" => Some((0xDB, "[".to_string())),
        "]" | "bracketright" => Some((0xDD, "]".to_string())),
        ";" | "semicolon" => Some((0xBA, ";".to_string())),
        "'" | "quote" => Some((0xDE, "'".to_string())),
        "," | "comma" => Some((0xBC, ",".to_string())),
        "." | "period" => Some((0xBE, ".".to_string())),
        "/" | "slash" => Some((0xBF, "/".to_string())),
        "`" | "backquote" | "tilde" => Some((0xC0, "`".to_string())),
        "\\" | "backslash" => Some((0xDC, "\\".to_string())),
        _ => None,
    }
}

/// Validates and checks for duplicate shortcut bindings before OS registration.
pub fn plan_hotkey_bindings(
    cfg: &HotkeyConfig,
) -> Vec<(i32, &'static str, String, Result<Option<ParsedHotkey>, String>)> {
    let items = [
        (HOTKEY_ID_TOGGLE, "toggle", cfg.toggle.clone()),
        (HOTKEY_ID_SNIP, "snip", cfg.snip.clone()),
        (HOTKEY_ID_SHARE, "share", cfg.share.clone()),
    ];
    let mut seen: HashSet<(u32, u32)> = HashSet::new();
    let mut out = Vec::with_capacity(3);
    for (id, name, raw) in items {
        let parsed = match parse_hotkey_string(&raw) {
            Ok(Some(hk)) => {
                if !seen.insert((hk.mod_bits, hk.vk)) {
                    Err(format!(
                        "Duplicate shortcut '{}' already assigned to another Buddy action",
                        hk.canonical
                    ))
                } else {
                    Ok(Some(hk))
                }
            }
            other => other,
        };
        out.push((id, name, raw, parsed));
    }
    out
}

#[cfg(windows)]
fn to_win32_mods(mod_bits: u32) -> HOT_KEY_MODIFIERS {
    let mut mods = MOD_NOREPEAT;
    if (mod_bits & BIT_ALT) != 0 {
        mods |= MOD_ALT;
    }
    if (mod_bits & BIT_CONTROL) != 0 {
        mods |= MOD_CONTROL;
    }
    if (mod_bits & BIT_SHIFT) != 0 {
        mods |= MOD_SHIFT;
    }
    if (mod_bits & BIT_WIN) != 0 {
        mods |= MOD_WIN;
    }
    mods
}

struct SyncState {
    generation: u64,
    statuses: Vec<HotkeyBindingStatus>,
}

pub struct HotkeyManager {
    thread_id: AtomicU32,
    desired: Mutex<HotkeyConfig>,
    sync: Mutex<SyncState>,
    sync_cv: Condvar,
}

impl Default for HotkeyManager {
    fn default() -> Self {
        Self {
            thread_id: AtomicU32::new(0),
            desired: Mutex::new(HotkeyConfig::default()),
            sync: Mutex::new(SyncState {
                generation: 0,
                statuses: Vec::new(),
            }),
            sync_cv: Condvar::new(),
        }
    }
}

impl HotkeyManager {
    pub fn start(
        self: &Arc<Self>,
        app: AppHandle,
        sensor_state: Arc<AppSensorState>,
        snip_state: Arc<SnipState>,
        share_mgr: Arc<ScreenShareManager>,
        initial: HotkeyConfig,
    ) {
        if let Ok(mut g) = self.desired.lock() {
            *g = initial;
        }

        #[cfg(windows)]
        {
            let mgr = Arc::clone(self);
            std::thread::spawn(move || unsafe {
                // Force creation of the thread message queue before publishing thread_id.
                let mut init_msg = MSG::default();
                let _ = PeekMessageW(&mut init_msg, None, WM_USER, WM_USER, PM_NOREMOVE);
                let tid = GetCurrentThreadId();
                mgr.thread_id.store(tid, Ordering::Release);

                let mut registered_ids: Vec<i32> = Vec::new();
                mgr.apply_current_bindings(&app, &mut registered_ids);

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if msg.message == WM_HOTKEY_RELOAD {
                        mgr.apply_current_bindings(&app, &mut registered_ids);
                    } else if msg.message == WM_HOTKEY {
                        match msg.wParam.0 as i32 {
                            HOTKEY_ID_TOGGLE => {
                                handle_toggle_hotkey(&app, &sensor_state);
                            }
                            HOTKEY_ID_SNIP => {
                                begin_snip_capture(&app, &snip_state);
                            }
                            HOTKEY_ID_SHARE => {
                                share_mgr.toggle_pause(&app, &sensor_state);
                            }
                            _ => {}
                        }
                    }
                }

                for id in registered_ids {
                    let _ = UnregisterHotKey(None, id);
                }
            });
        }

        #[cfg(not(windows))]
        {
            let _ = (app, sensor_state, snip_state, share_mgr);
        }
    }

    pub fn reload(&self, cfg: HotkeyConfig) -> Vec<HotkeyBindingStatus> {
        let prev_gen = {
            if let Ok(mut g) = self.desired.lock() {
                *g = cfg;
            }
            self.sync.lock().map(|s| s.generation).unwrap_or(0)
        };

        #[cfg(windows)]
        {
            let tid = self.thread_id.load(Ordering::Acquire);
            if tid != 0 {
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_HOTKEY_RELOAD, WPARAM(0), LPARAM(0));
                }
                if let Ok(guard) = self.sync.lock() {
                    let wait_res = self.sync_cv.wait_timeout_while(
                        guard,
                        Duration::from_millis(350),
                        |s| s.generation == prev_gen,
                    );
                    if let Ok((s, _)) = wait_res {
                        return s.statuses.clone();
                    }
                }
            }
        }

        #[cfg(not(windows))]
        let _ = prev_gen;

        self.status()
    }

    pub fn status(&self) -> Vec<HotkeyBindingStatus> {
        self.sync
            .lock()
            .map(|s| s.statuses.clone())
            .unwrap_or_default()
    }

    #[cfg(windows)]
    unsafe fn apply_current_bindings(&self, app: &AppHandle, registered_ids: &mut Vec<i32>) {
        for id in registered_ids.drain(..) {
            let _ = UnregisterHotKey(None, id);
        }

        let cfg = self
            .desired
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let plan = plan_hotkey_bindings(&cfg);
        let mut statuses: Vec<HotkeyBindingStatus> = Vec::with_capacity(plan.len());
        let mut conflicts: Vec<HotkeyBindingStatus> = Vec::new();

        for (win_id, action_id, raw, parsed) in plan {
            match parsed {
                Ok(None) => {
                    statuses.push(HotkeyBindingStatus {
                        id: action_id.to_string(),
                        shortcut: String::new(),
                        enabled: false,
                        registered: false,
                        conflict: None,
                    });
                }
                Ok(Some(hk)) => {
                    let mods = to_win32_mods(hk.mod_bits);
                    if RegisterHotKey(None, win_id, mods, hk.vk).is_ok() {
                        registered_ids.push(win_id);
                        crate::logger::log_info(
                            "hotkey",
                            &format!("registered global hotkey [{action_id}] = {}", hk.canonical),
                        );
                        statuses.push(HotkeyBindingStatus {
                            id: action_id.to_string(),
                            shortcut: hk.canonical,
                            enabled: true,
                            registered: true,
                            conflict: None,
                        });
                    } else {
                        let msg = format!(
                            "{} is already in use by another application",
                            hk.canonical
                        );
                        crate::logger::log_warn(
                            "hotkey",
                            &format!("failed to register [{action_id}] = {}: {msg}", hk.canonical),
                        );
                        let st = HotkeyBindingStatus {
                            id: action_id.to_string(),
                            shortcut: hk.canonical,
                            enabled: true,
                            registered: false,
                            conflict: Some(msg),
                        };
                        conflicts.push(st.clone());
                        statuses.push(st);
                    }
                }
                Err(err) => {
                    crate::logger::log_warn(
                        "hotkey",
                        &format!("invalid hotkey for [{action_id}] ('{raw}'): {err}"),
                    );
                    let st = HotkeyBindingStatus {
                        id: action_id.to_string(),
                        shortcut: raw,
                        enabled: true,
                        registered: false,
                        conflict: Some(err),
                    };
                    conflicts.push(st.clone());
                    statuses.push(st);
                }
            }
        }

        if let Ok(mut s) = self.sync.lock() {
            s.statuses = statuses.clone();
            s.generation = s.generation.wrapping_add(1);
            self.sync_cv.notify_all();
        }

        let _ = app.emit("buddy://hotkey-status", &statuses);
        if !conflicts.is_empty() {
            let _ = app.emit("buddy://hotkey-conflicts", &conflicts);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_valid_hotkeys_and_canonicalize() {
        let p = parse_hotkey_string("alt + ctrl + b").unwrap().unwrap();
        assert_eq!(p.canonical, "Ctrl+Alt+B");
        assert_eq!(p.vk, 0x42);
        assert_eq!(p.mod_bits, BIT_CONTROL | BIT_ALT);

        let f9 = parse_hotkey_string("Shift+Win+f9").unwrap().unwrap();
        assert_eq!(f9.canonical, "Shift+Win+F9");
        assert_eq!(f9.vk, 0x78);

        let sp = parse_hotkey_string("ctrl+shift+space").unwrap().unwrap();
        assert_eq!(sp.canonical, "Ctrl+Shift+Space");
        assert_eq!(sp.vk, 0x20);
    }

    #[test]
    fn parse_disabled_or_invalid_hotkeys() {
        assert!(parse_hotkey_string("").unwrap().is_none());
        assert!(parse_hotkey_string("Disabled").unwrap().is_none());
        assert!(parse_hotkey_string("B").is_err(), "modifier required");
        assert!(parse_hotkey_string("Ctrl+Alt").is_err(), "primary key required");
        assert!(parse_hotkey_string("Ctrl+A+B").is_err(), "two primary keys");
        assert!(parse_hotkey_string("Ctrl+UnknownKey").is_err());
    }

    #[test]
    fn plan_detects_duplicate_shortcuts() {
        let cfg = HotkeyConfig {
            toggle: "Ctrl+Alt+B".into(),
            snip: "alt+ctrl+b".into(),
            share: "Alt+Shift+P".into(),
        };
        let plan = plan_hotkey_bindings(&cfg);
        assert!(plan[0].3.is_ok());
        assert!(plan[1].3.is_err(), "duplicate toggle/snip must conflict");
        assert!(plan[2].3.is_ok());
    }
}
