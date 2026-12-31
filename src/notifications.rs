//! Live Windows 10/11 toast notification watcher, read-only SQLite parser,
//! background COM STA icon extraction, and pure-Rust whisper-soft chime.
//!
//! Reads `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db` strictly read-only
//! via a persistent connection polling `MAX(Id)` every 250ms (bypasses NTFS `-wal` metadata
//! caching so new notifications pop in real time with zero MSIX, zero UAC, zero injection).

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_core::{w, PCWSTR};

use crate::app_icons::{
    extract_file_icon, extract_shell_aumid_icon, find_and_focus_app_window, find_running_app_icon,
};
use crate::events::{AppEvent, EventBus};
use crate::memory::media::decode_image_file;
use crate::memory::BgraImage;
use crate::tools::search::AppIndex;

const FILETIME_UNIX_EPOCH_100NS: i64 = 116_444_736_000_000_000;
const MAX_DISMISSED_IDS: usize = 200;
const FRESH_ARRIVAL_WINDOW_MS: i64 = 180_000;
const POLL_INTERVAL_MS: u64 = 250;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationItem {
    pub id: i64,
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub arrival_ms: i64,
    pub launch_uri: Option<String>,
    pub icon_hint_path: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct NotificationsState {
    pub cleared_before_id: i64,
    pub dismissed_ids: Vec<i64>,
    #[serde(skip)]
    path: PathBuf,
}

impl NotificationsState {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("notifications_state.json");
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(mut parsed) = serde_json::from_str::<NotificationsState>(&text) {
                parsed.path = path;
                if parsed.dismissed_ids.len() > MAX_DISMISSED_IDS {
                    let drop_n = parsed.dismissed_ids.len() - MAX_DISMISSED_IDS;
                    parsed.dismissed_ids.drain(0..drop_n);
                }
                return parsed;
            }
        }
        Self {
            cleared_before_id: 0,
            dismissed_ids: Vec::new(),
            path,
        }
    }

    pub fn save(&self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let tmp = self.path.with_extension("json.tmp");
            if fs::write(&tmp, json).is_ok() {
                if self.path.exists() {
                    let _ = fs::remove_file(&self.path);
                }
                let _ = fs::rename(&tmp, &self.path);
            }
        }
    }

    pub fn is_hidden(&self, id: i64) -> bool {
        id <= self.cleared_before_id || self.dismissed_ids.contains(&id)
    }

    pub fn dismiss(&mut self, id: i64) {
        self.dismiss_many(&[id]);
    }

    pub fn dismiss_many(&mut self, ids: &[i64]) {
        let mut changed = false;
        for &id in ids {
            if !self.dismissed_ids.contains(&id) {
                self.dismissed_ids.push(id);
                changed = true;
            }
        }
        if self.dismissed_ids.len() > MAX_DISMISSED_IDS {
            let drop_n = self.dismissed_ids.len() - MAX_DISMISSED_IDS;
            self.dismissed_ids.drain(0..drop_n);
        }
        if changed {
            self.save();
        }
    }

    pub fn clear_up_to(&mut self, max_id: i64) {
        if max_id > self.cleared_before_id {
            self.cleared_before_id = max_id;
        }
        self.dismissed_ids.retain(|&id| id > self.cleared_before_id);
        self.save();
    }
}

pub fn filetime_to_epoch_ms(ft: i64) -> i64 {
    if ft <= FILETIME_UNIX_EPOCH_100NS {
        0
    } else {
        (ft - FILETIME_UNIX_EPOCH_100NS) / 10_000
    }
}

fn now_epoch_ms_i64() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Synthesizes a whisper-soft, glassy two-note PCM WAV chime (~220ms, 44.1kHz 16-bit mono).
/// Pure Rust, zero audio assets, cached once via `OnceLock`.
fn synthesize_chime_wav() -> Vec<u8> {
    let sample_rate: u32 = 44_100;
    let duration_s: f32 = 0.22;
    let num_samples = (sample_rate as f32 * duration_s) as usize;
    let data_bytes = (num_samples * 2) as u32;

    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    // Gentle ascending fifth: G5 (783.99 Hz) -> D6 (1174.66 Hz) with soft glassy decay.
    let tau = std::f32::consts::TAU;
    for i in 0..num_samples {
        let t = i as f32 / sample_rate as f32;
        let mut s = 0.0f32;

        // First soft ping at t = 0
        let att1 = (t / 0.005).min(1.0);
        let env1 = att1 * (-t * 20.0).exp();
        s += env1 * (0.78 * (tau * 783.99 * t).sin() + 0.16 * (tau * 1567.98 * t).sin());

        // Second higher harmonic ping at t = 0.068s
        if t >= 0.068 {
            let t2 = t - 0.068;
            let att2 = (t2 / 0.006).min(1.0);
            let env2 = att2 * (-t2 * 18.0).exp();
            s += env2 * (0.72 * (tau * 1174.66 * t2).sin() + 0.14 * (tau * 2349.32 * t2).sin());
        }

        // Whisper-soft peak amplitude (~18% full scale)
        let sample = (s * 0.18 * i16::MAX as f32).clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

pub fn play_notification_chime() {
    static CHIME_WAV: OnceLock<Vec<u8>> = OnceLock::new();
    let wav = CHIME_WAV.get_or_init(synthesize_chime_wav);
    unsafe {
        let _ = PlaySoundW(
            PCWSTR(wav.as_ptr() as *const u16),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

fn unescape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';') else {
            out.push('&');
            rest = after;
            continue;
        };
        let ent = &after[..semi];
        match ent {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                if let Ok(code) = u32::from_str_radix(&ent[2..], 16) {
                    if let Some(ch) = char::from_u32(code) {
                        out.push(ch);
                    }
                }
            }
            _ if ent.starts_with('#') => {
                if let Ok(code) = ent[1..].parse::<u32>() {
                    if let Some(ch) = char::from_u32(code) {
                        out.push(ch);
                    }
                }
            }
            _ => {
                out.push('&');
                out.push_str(ent);
                out.push(';');
            }
        }
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    out
}

fn clean_xml_text(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(inner) = s
        .strip_prefix("<![CDATA[")
        .and_then(|x| x.strip_suffix("]]>"))
    {
        s = inner;
    }
    let decoded = unescape_xml(s);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_xml_attr(tag: &str, attr_name: &str) -> Option<String> {
    let needle_eq = format!("{attr_name}=\"");
    let lower_tag = tag.to_ascii_lowercase();
    let lower_needle = needle_eq.to_ascii_lowercase();
    let start = lower_tag.find(&lower_needle)? + lower_needle.len();
    let end = tag[start..].find('"')? + start;
    Some(unescape_xml(&tag[start..end]))
}

fn is_safe_launch_uri(uri: &str) -> bool {
    let low = uri.trim().to_ascii_lowercase();
    low.starts_with("https://")
        || low.starts_with("http://")
        || low.starts_with("ms-settings:")
        || low.starts_with("ms-screensketch:")
}

fn percent_decode_path(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn normalize_local_icon_path(src: &str) -> Option<String> {
    let trimmed = src.trim();
    if trimmed.is_empty() {
        return None;
    }
    let decoded = if let Some(rest) = trimmed
        .strip_prefix("file:///")
        .or_else(|| trimmed.strip_prefix("FILE:///"))
    {
        percent_decode_path(rest).replace('/', "\\")
    } else if trimmed.len() >= 3
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
    {
        trimmed.to_string()
    } else {
        return None;
    };
    let lower = decoded.to_ascii_lowercase();
    let is_img = lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".bmp")
        || lower.ends_with(".ico");
    if is_img { Some(decoded) } else { None }
}

fn extract_icon_hint_from_xml(xml: &str) -> Option<String> {
    let lower = xml.to_ascii_lowercase();
    let mut fallback = None;
    let mut cursor = 0usize;
    while let Some(rel) = lower[cursor..].find("<image") {
        let start = cursor + rel;
        let Some(gt_rel) = xml[start..].find('>') else {
            break;
        };
        let tag = &xml[start..=start + gt_rel];
        cursor = start + gt_rel + 1;
        let Some(src) = extract_xml_attr(tag, "src") else {
            continue;
        };
        let Some(path) = normalize_local_icon_path(&src) else {
            continue;
        };
        let is_logo = extract_xml_attr(tag, "placement")
            .is_some_and(|p| p.eq_ignore_ascii_case("appLogoOverride"));
        if is_logo {
            return Some(path);
        }
        if fallback.is_none() {
            fallback = Some(path);
        }
    }
    fallback
}

/// Parses a Windows Toast XML payload into ordered text lines (excluding attribution),
/// an optional safe protocol launch URI, and an optional local logo image path.
pub fn parse_toast_xml_full(xml: &str) -> (Vec<String>, Option<String>, Option<String>) {
    let (texts, launch_uri) = parse_toast_xml(xml);
    let icon_hint = extract_icon_hint_from_xml(xml);
    (texts, launch_uri, icon_hint)
}

/// Parses a Windows Toast XML payload into ordered text lines (excluding attribution)
/// and an optional safe protocol launch URI.
pub fn parse_toast_xml(xml: &str) -> (Vec<String>, Option<String>) {
    let mut launch_uri = None;
    if let Some(toast_pos) = xml.to_ascii_lowercase().find("<toast") {
        if let Some(close) = xml[toast_pos..].find('>') {
            let tag = &xml[toast_pos..=toast_pos + close];
            let act_type = extract_xml_attr(tag, "activationType")
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if act_type == "protocol" {
                if let Some(uri) = extract_xml_attr(tag, "launch") {
                    if is_safe_launch_uri(&uri) {
                        launch_uri = Some(uri);
                    }
                }
            }
        }
    }

    let mut texts = Vec::new();
    let lower = xml.to_ascii_lowercase();
    let mut cursor = 0usize;
    while let Some(rel) = lower[cursor..].find("<text") {
        let start = cursor + rel;
        let next_ch = xml.as_bytes().get(start + 5).copied();
        if !matches!(next_ch, Some(b' ') | Some(b'>') | Some(b'/') | Some(b'\t') | Some(b'\r') | Some(b'\n')) {
            cursor = start + 5;
            continue;
        }
        let Some(gt_rel) = xml[start..].find('>') else {
            break;
        };
        let open_end = start + gt_rel;
        let open_tag = &xml[start..=open_end];
        if open_tag.ends_with("/>") {
            cursor = open_end + 1;
            continue;
        }
        let is_attribution = extract_xml_attr(open_tag, "placement")
            .is_some_and(|p| p.eq_ignore_ascii_case("attribution"));

        let content_start = open_end + 1;
        let Some(end_rel) = lower[content_start..].find("</text>") else {
            break;
        };
        let content_end = content_start + end_rel;
        if !is_attribution {
            let cleaned = clean_xml_text(&xml[content_start..content_end]);
            if !cleaned.is_empty() {
                texts.push(cleaned);
            }
        }
        cursor = content_end + "</text>".len();
    }

    (texts, launch_uri)
}

/// Resolves a human-friendly display name from a Windows notification handler ID & asset.
pub fn resolve_app_name(primary_id: &str, display_name_asset: &str) -> String {
    let asset = display_name_asset.trim();
    if !asset.is_empty() && !asset.starts_with("ms-resource:") && !asset.starts_with('@') {
        return asset.to_string();
    }

    let low = primary_id.to_ascii_lowercase();

    // Windows Phone Link notifications (`YourPhoneNotifications_<android.pkg>`)
    if let Some(pos) = low.find("yourphonenotifications_") {
        let pkg = &low[pos + "yourphonenotifications_".len()..];
        let phone_known = [
            ("whatsapp", "WhatsApp"),
            ("instagram", "Instagram"),
            ("shopee", "Shopee"),
            ("tngdigital", "Touch 'n Go"),
            ("grabtaxi", "Grab"),
            ("moomoo", "Moomoo"),
            ("lalamove", "Lalamove"),
            ("telegram", "Telegram"),
            ("wechat", "WeChat"),
            ("tencent.mm", "WeChat"),
            ("tiktok", "TikTok"),
            ("musically", "TikTok"),
            ("discord", "Discord"),
            ("facebook", "Facebook"),
            ("messenger", "Messenger"),
            ("gmail", "Gmail"),
            ("youtube", "YouTube"),
            ("appmanager", "Phone Link"),
        ];
        for (needle, friendly) in phone_known {
            if pkg.contains(needle) {
                return friendly.to_string();
            }
        }
        let seg = pkg
            .split('.')
            .filter(|s| !matches!(*s, "com" | "org" | "net" | "app" | "android" | "my" | "cn" | "global" | "sea"))
            .last()
            .unwrap_or("Phone");
        let mut chars = seg.chars();
        if let Some(first) = chars.next() {
            return format!("{}{}", first.to_uppercase(), chars.as_str());
        }
        return "Phone Link".to_string();
    }

    let known = [
        ("whatsapp", "WhatsApp"),
        ("firefoxtoast", "Firefox"),
        ("firefox", "Firefox"),
        ("chrome", "Chrome"),
        ("microsoftedge", "Edge"),
        ("msedge", "Edge"),
        ("screensketch", "Snipping Tool"),
        ("skydrive", "OneDrive"),
        ("onedrive", "OneDrive"),
        ("immersivecontrolpanel", "Windows Settings"),
        ("sechealthui", "Windows Security"),
        ("discord", "Discord"),
        ("telegram", "Telegram"),
        ("wechat", "WeChat"),
        ("weixin", "WeChat"),
        ("cneventwindowclass", "AMD Software"),
    ];
    for (needle, friendly) in known {
        if low.contains(needle) {
            return friendly.to_string();
        }
    }

    let trimmed = primary_id.trim();
    if let Some(rest) = trimmed
        .strip_prefix("electron.app.")
        .or_else(|| trimmed.strip_prefix("Electron.App."))
    {
        if !rest.is_empty() {
            return rest.to_string();
        }
    }

    if trimmed.contains('/') || trimmed.contains('\\') {
        let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
        if let Some(stem) = Path::new(base).file_stem().and_then(|s| s.to_str()) {
            if !stem.is_empty() {
                return stem.to_string();
            }
        }
    }

    // Store AUMID cleanup: `Publisher.AppName_hash!App` -> `AppName`
    let no_bang = trimmed.split('!').next().unwrap_or(trimmed);
    let no_hash = no_bang.split('_').next().unwrap_or(no_bang);
    let cleaned = if let Some((prefix, rest)) = no_hash.split_once('.') {
        let is_hex_pub = prefix.len() >= 6 && prefix.chars().all(|c| c.is_ascii_hexdigit());
        if prefix.eq_ignore_ascii_case("Microsoft") || is_hex_pub {
            rest
        } else {
            no_hash
        }
    } else {
        no_hash
    };

    if cleaned.is_empty() {
        "Windows".to_string()
    } else {
        cleaned.to_string()
    }
}

fn build_notification_item(
    id: i64,
    arrival_ft: i64,
    primary_id: &str,
    display_name_asset: &str,
    xml: &str,
) -> Option<NotificationItem> {
    let (texts, launch_uri, icon_hint_path) = parse_toast_xml_full(xml);
    if texts.is_empty() {
        return None;
    }
    let app_name = resolve_app_name(primary_id, display_name_asset);
    let (title, body) = if texts.len() >= 2 && texts[0].eq_ignore_ascii_case(&app_name) {
        (texts[1].clone(), texts[2..].join(" · "))
    } else if texts.len() == 1 {
        (texts[0].clone(), String::new())
    } else {
        (texts[0].clone(), texts[1..].join(" · "))
    };
    Some(NotificationItem {
        id,
        app_id: primary_id.to_string(),
        app_name,
        title,
        body,
        arrival_ms: filetime_to_epoch_ms(arrival_ft),
        launch_uri,
        icon_hint_path,
    })
}

fn wpndb_path() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(local)
            .join("Microsoft")
            .join("Windows")
            .join("Notifications")
            .join("wpndatabase.db"),
    )
}

fn open_wpndb_readonly(db_path: &Path) -> Option<Connection> {
    if !db_path.exists() {
        return None;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(db_path, flags).ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(200));
    Some(conn)
}

fn query_max_toast_id(conn: &Connection) -> Result<i64, rusqlite::Error> {
    conn.query_row(
        "SELECT COALESCE(MAX(Id), 0) FROM Notification WHERE Type = 'toast'",
        [],
        |row| row.get(0),
    )
}

fn query_recent_toasts_conn(conn: &Connection, limit: usize) -> Vec<NotificationItem> {
    let Ok(mut stmt) = conn.prepare_cached(
        "SELECT n.Id,
                n.ArrivalTime,
                COALESCE(h.PrimaryId, ''),
                COALESCE((SELECT a.AssetValue FROM HandlerAssets a
                          WHERE a.HandlerId = h.RecordId AND a.AssetKey = 'DisplayName'
                          LIMIT 1), ''),
                CAST(n.Payload AS TEXT)
         FROM Notification n
         LEFT JOIN NotificationHandler h ON n.HandlerId = h.RecordId
         WHERE n.Type = 'toast' AND n.Payload IS NOT NULL
         ORDER BY n.Id DESC
         LIMIT ?1",
    ) else {
        return Vec::new();
    };

    let rows = match stmt.query_map([limit as i64], |row| {
        let id: i64 = row.get(0)?;
        let arrival_ft: i64 = row.get(1)?;
        let primary_id: String = row.get(2)?;
        let disp: String = row.get(3)?;
        let xml: String = row.get::<_, Option<String>>(4)?.unwrap_or_default();
        Ok((id, arrival_ft, primary_id, disp, xml))
    }) {
        Ok(r) => r,
        Err(_) => return Vec::new(),
    };

    let mut out = Vec::new();
    for row in rows.flatten() {
        if let Some(item) = build_notification_item(row.0, row.1, &row.2, &row.3, &row.4) {
            out.push(item);
        }
    }
    out
}

/// Background COM STA icon resolver (never blocks the UI thread).
/// Priority: `shell:AppsFolder\<AUMID>` → XML `appLogoOverride` → running window → Start Menu index.
fn resolve_icon_bg(
    item: &NotificationItem,
    app_index: &AppIndex,
    own_pid: u32,
) -> Option<BgraImage> {
    // 1. Official Windows shell AUMID icon (sharp 96×96 for Store/UWP/packaged apps)
    if let Some(img) = extract_shell_aumid_icon(&item.app_id) {
        return Some(img);
    }

    // 2. Notification XML local image / `appLogoOverride`
    if let Some(hint) = item.icon_hint_path.as_deref() {
        let p = Path::new(hint);
        if p.exists() {
            if let Some(img) = decode_image_file(p, Some(96)) {
                return Some(img);
            }
        }
    }

    // 3. Matching running window icon
    if let Some(img) = find_running_app_icon(&item.app_name, &item.app_id, own_pid) {
        return Some(img);
    }

    // 4. Start Menu shortcut / exe icon fallback
    let app_low = item.app_name.to_ascii_lowercase();
    if !app_low.is_empty() {
        for entry in app_index.search(&item.app_name, 5) {
            let e_low = entry.name.to_ascii_lowercase();
            if e_low == app_low || e_low.starts_with(&app_low) || app_low.starts_with(&e_low) {
                if let Some(img) = extract_file_icon(&entry.path) {
                    return Some(img);
                }
            }
        }
    }
    None
}

fn resolve_missing_icons(
    items: &[NotificationItem],
    resolved_keys: &mut HashSet<String>,
    app_index: &AppIndex,
    own_pid: u32,
) -> Vec<(String, Option<BgraImage>)> {
    let mut icons = Vec::new();
    if resolved_keys.len() > 128 {
        resolved_keys.clear();
    }
    for item in items {
        let key = item.app_name.trim().to_ascii_lowercase();
        if key.is_empty() || resolved_keys.contains(&key) {
            continue;
        }
        let img = resolve_icon_bg(item, app_index, own_pid);
        resolved_keys.insert(key.clone());
        icons.push((key, img));
    }
    icons
}

pub fn start_notification_watcher(
    bus: EventBus,
    refresh_now: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    app_index: AppIndex,
    own_pid: u32,
) {
    std::thread::spawn(move || {
        // Initialize COM STA on this worker thread for `IShellItemImageFactory`.
        let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let Some(db_path) = wpndb_path() else {
            if com_hr.is_ok() {
                unsafe { CoUninitialize() };
            }
            return;
        };

        let mut conn_opt = open_wpndb_readonly(&db_path);
        let mut resolved_keys: HashSet<String> = HashSet::new();

        let initial = conn_opt
            .as_ref()
            .map(|c| query_recent_toasts_conn(c, 40))
            .unwrap_or_default();
        let mut max_seen_id = initial.iter().map(|n| n.id).max().unwrap_or(0);
        let mut last_polled_id = conn_opt
            .as_ref()
            .and_then(|c| query_max_toast_id(c).ok())
            .unwrap_or(max_seen_id);
        let init_icons = resolve_missing_icons(&initial, &mut resolved_keys, &app_index, own_pid);
        bus.send(AppEvent::NotificationsSynced {
            items: initial,
            new_arrivals: Vec::new(),
            icons: init_icons,
        });

        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
            let forced = refresh_now.swap(false, Ordering::AcqRel);

            if conn_opt.is_none() {
                conn_opt = open_wpndb_readonly(&db_path);
            }
            let Some(conn) = conn_opt.as_ref() else {
                continue;
            };

            let current_max_id = match query_max_toast_id(conn) {
                Ok(id) => id,
                Err(_) => {
                    // Connection may be stale if Windows rotated wpndatabase.db — reopen cleanly.
                    conn_opt = open_wpndb_readonly(&db_path);
                    continue;
                }
            };

            if !forced && current_max_id == last_polled_id {
                continue;
            }
            last_polled_id = current_max_id;
            if forced {
                // Allow retry for previously unresolved icons when user clicks Refresh.
                resolved_keys.clear();
            }

            let items = query_recent_toasts_conn(conn, 40);
            let now_ms = now_epoch_ms_i64();
            let new_arrivals: Vec<NotificationItem> = items
                .iter()
                .filter(|n| {
                    n.id > max_seen_id
                        && (n.arrival_ms == 0
                            || now_ms.saturating_sub(n.arrival_ms) < FRESH_ARRIVAL_WINDOW_MS)
                })
                .cloned()
                .collect();
            if let Some(highest) = items.iter().map(|n| n.id).max() {
                if highest > max_seen_id {
                    max_seen_id = highest;
                }
            }
            let icons = resolve_missing_icons(&items, &mut resolved_keys, &app_index, own_pid);
            bus.send(AppEvent::NotificationsSynced {
                items,
                new_arrivals,
                icons,
            });
        }

        drop(conn_opt);
        if com_hr.is_ok() {
            unsafe { CoUninitialize() };
        }
    });
}

/// Attempts to focus a matching open application window or launch a safe protocol URI.
pub fn activate_notification_target(item: &NotificationItem, own_pid: u32) -> bool {
    if find_and_focus_app_window(&item.app_name, &item.app_id, own_pid) {
        return true;
    }

    if let Some(uri) = &item.launch_uri {
        if is_safe_launch_uri(uri) {
            let wide: Vec<u16> = uri.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                let _ = ShellExecuteW(
                    None,
                    w!("open"),
                    PCWSTR(wide.as_ptr()),
                    None,
                    None,
                    SW_SHOWNORMAL,
                );
            }
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chime_wav_has_valid_riff_pcm_header() {
        let wav = synthesize_chime_wav();
        assert!(wav.len() > 1000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
        let audio_fmt = u16::from_le_bytes([wav[20], wav[21]]);
        let channels = u16::from_le_bytes([wav[22], wav[23]]);
        let sample_rate = u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]);
        assert_eq!(audio_fmt, 1);
        assert_eq!(channels, 1);
        assert_eq!(sample_rate, 44_100);
        let data_len = u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]) as usize;
        assert_eq!(data_len, wav.len() - 44);
    }

    #[test]
    fn parses_real_world_toast_xml_shapes() {
        let ag = "<toast>\r\n <visual>\r\n  <binding template=\"ToastGeneric\">\r\n   <text>Antigravity</text>\r\n   <text>Agent finished: GitHub Project Analysis</text>\r\n  </binding>\r\n </visual>\r\n</toast>";
        let item = build_notification_item(1, 134431043372841150, "electron.app.Antigravity", "", ag).unwrap();
        assert_eq!(item.app_name, "Antigravity");
        assert_eq!(item.title, "Agent finished: GitHub Project Analysis");
        assert_eq!(item.body, "");

        let wa = "<?xml version=\"1.0\"?><toast activationType=\"protocol\" launch=\"https://example.com/a?b=1&amp;c=2\"><visual><binding template=\"ToastGeneric\"><text>Alex</text><group><subgroup><text hint-style=\"bodySubtle\">Download completed</text><text placement=\"attribution\">ignored</text><text>Saved &#xA;ok &amp; done</text></subgroup></group></binding></visual></toast>";
        let (texts, uri) = parse_toast_xml(wa);
        assert_eq!(texts, vec!["Alex", "Download completed", "Saved ok & done"]);
        assert_eq!(uri.as_deref(), Some("https://example.com/a?b=1&c=2"));

        let od = "<toast launch=\"C:\\bad.exe\" activationType=\"protocol\"><visual><binding template=\"ToastGeneric\"><text><![CDATA[Turn On Backup]]></text><text>Keep &quot;safe&quot;</text></binding></visual></toast>";
        let (od_texts, od_uri) = parse_toast_xml(od);
        assert_eq!(od_texts, vec!["Turn On Backup", "Keep \"safe\""]);
        assert!(od_uri.is_none(), "unsafe local exe URI must be rejected");

        let ws = "<toast><visual><binding template=\"ToastText02\"><text id=\"1\">Account</text><text id=\"2\">Sign in needed</text></binding></visual></toast>";
        let (ws_texts, _) = parse_toast_xml(ws);
        assert_eq!(ws_texts, vec!["Account", "Sign in needed"]);
    }

    #[test]
    fn resolves_friendly_app_names_and_filetime() {
        assert_eq!(resolve_app_name("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App", ""), "WhatsApp");
        assert_eq!(resolve_app_name("electron.app.Antigravity", "ms-resource:app"), "Antigravity");
        assert_eq!(resolve_app_name("FirefoxToast-308046B0AF4A39CB", ""), "Firefox");
        assert_eq!(resolve_app_name("Microsoft.ScreenSketch_8wekyb3d8bbwe!App", ""), "Snipping Tool");
        assert_eq!(resolve_app_name("Microsoft.SkyDrive.Desktop", ""), "OneDrive");
        assert_eq!(
            resolve_app_name("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}/FanControl/FanControl.exe", ""),
            "FanControl"
        );
        assert_eq!(resolve_app_name("custom.id", "My Custom App"), "My Custom App");
        assert_eq!(filetime_to_epoch_ms(134431043372841150), 1_798_630_737_284);
        assert_eq!(filetime_to_epoch_ms(0), 0);
    }

    #[test]
    fn notifications_state_persists_dismiss_and_clear() {
        let dir = std::env::temp_dir().join(format!("buddy_notif_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut st = NotificationsState::load(&dir);
        assert!(!st.is_hidden(10));
        st.dismiss(10);
        assert!(st.is_hidden(10));
        st.clear_up_to(25);
        assert!(st.is_hidden(25));
        assert!(!st.is_hidden(26));

        let reloaded = NotificationsState::load(&dir);
        assert_eq!(reloaded.cleared_before_id, 25);
        assert!(reloaded.dismissed_ids.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolves_phone_link_names_and_logo_paths() {
        assert_eq!(
            resolve_app_name("Microsoft.YourPhone_8wekyb3d8bbwe!YourPhoneNotifications_com.whatsapp", ""),
            "WhatsApp"
        );
        assert_eq!(
            resolve_app_name("Microsoft.YourPhone_8wekyb3d8bbwe!YourPhoneNotifications_com.instagram.android", ""),
            "Instagram"
        );
        assert_eq!(
            resolve_app_name("Microsoft.YourPhone_8wekyb3d8bbwe!YourPhoneNotifications_com.shopee.my", ""),
            "Shopee"
        );
        let xml = r#"<toast><visual><binding template="ToastGeneric"><image src="C:\Program Files\Microsoft OneDrive\AppWhite.png" placement="appLogoOverride"/><text>OneDrive</text><text>Synced</text></binding></visual></toast>"#;
        let (_, _, icon) = parse_toast_xml_full(xml);
        assert_eq!(icon.as_deref(), Some(r"C:\Program Files\Microsoft OneDrive\AppWhite.png"));
    }
}
