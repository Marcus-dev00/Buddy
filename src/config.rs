//! Configuration persistence (TOML), visual theme resolution, portable data dir,
//! backup export/restore (JSON), and Windows startup registration.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::core::w;

use crate::winver;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lang {
    #[default]
    Zh,
    En,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdleFace {
    #[default]
    Tool,
    Eyes,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IslandSize {
    Compact,
    #[default]
    Normal,
    Large,
}

impl IslandSize {
    pub fn code(self) -> u8 {
        match self {
            Self::Compact => 0,
            Self::Normal => 1,
            Self::Large => 2,
        }
    }

    /// Returns `(eye_w, eye_h, eye_gap, notch_h, border_fade_end)` in DIPs.
    pub fn eye_metrics(self) -> (f32, f32, f32, f32, f32) {
        match self {
            Self::Compact => (16.4, 25.6, 26.0, 48.0, 22.0),
            Self::Normal => (19.2, 30.0, 30.0, 56.0, 26.0),
            Self::Large => (22.0, 34.4, 34.0, 64.0, 30.0),
        }
    }

    pub fn collapsed_scale(self) -> f32 {
        match self {
            Self::Compact => 0.86,
            Self::Normal => 1.0,
            Self::Large => 1.14,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    #[default]
    Glass,
    Solid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentMode {
    #[default]
    Cyan,
    Wallpaper,
    Windows,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenTrigger {
    #[default]
    Hover,
    Click,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockFont {
    #[default]
    Modern,
    Geometric,
    Mono,
    Serif,
}

impl ClockFont {
    pub fn code(self) -> u8 {
        match self {
            Self::Modern => 0,
            Self::Geometric => 1,
            Self::Mono => 2,
            Self::Serif => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PillWidget {
    #[default]
    None,
    Weather,
    System,
    Network,
    Battery,
}

impl PillWidget {
    pub const ALL: [PillWidget; 5] = [
        Self::None,
        Self::Weather,
        Self::System,
        Self::Network,
        Self::Battery,
    ];

    pub fn code(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Weather => 1,
            Self::System => 2,
            Self::Network => 3,
            Self::Battery => 4,
        }
    }

    pub fn cycle(self, dir: i32, has_battery: bool) -> Self {
        let len = Self::ALL.len() as i32;
        let step = if dir >= 0 { 1 } else { -1 };
        let mut idx = self.code() as i32;
        for _ in 0..len {
            idx = (idx + step).rem_euclid(len);
            let candidate = Self::ALL[idx as usize];
            if candidate == Self::Battery && !has_battery {
                continue;
            }
            return candidate;
        }
        Self::None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionProfile {
    /// Disney 12-Principles bouncy springs, anticipation, squash & stretch, parallax.
    #[default]
    Bouncy,
    /// Critically damped silky glide, minimal overshoot.
    Smooth,
    /// Near-instant reduced motion for accessibility or battery saving.
    Reduced,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProvider {
    #[default]
    OpenAi,
    Anthropic,
    Gemini,
    Ollama,
}

impl AiProvider {
    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com",
            Self::Gemini => "https://generativelanguage.googleapis.com",
            Self::Ollama => "http://127.0.0.1:11434/v1",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::OpenAi => "gpt-4o-mini",
            Self::Anthropic => "claude-sonnet-4-20250514",
            Self::Gemini => "gemini-3.8-flash",
            Self::Ollama => "qwen2.5:7b",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    pub provider: AiProvider,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub web_search: bool,
    pub thinking_enabled: bool,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: AiProvider::OpenAi,
            base_url: AiProvider::OpenAi.default_base_url().to_string(),
            api_key: String::new(),
            model: AiProvider::OpenAi.default_model().to_string(),
            web_search: false,
            thinking_enabled: true,
        }
    }
}

impl AiConfig {
    pub fn is_local(&self) -> bool {
        let lower = self.base_url.to_ascii_lowercase();
        self.provider == AiProvider::Ollama
            || lower.contains("localhost")
            || lower.contains("127.0.0.1")
    }

    pub fn is_ready(&self) -> bool {
        !self.base_url.trim().is_empty()
            && !self.model.trim().is_empty()
            && (self.is_local() || !self.api_key.trim().is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub language: Lang,
    pub idle_face: IdleFace,
    pub island_size: IslandSize,
    pub backdrop: Backdrop,
    pub accent_mode: AccentMode,
    pub opacity: u8,
    pub open_trigger: OpenTrigger,
    pub oled_hide: bool,
    pub slim_on_maximize: bool,
    pub hide_in_games: bool,
    pub clock_show_date: bool,
    pub clock_font: ClockFont,
    pub clock_show_seconds: bool,
    pub pill_widget: PillWidget,
    pub weather_city: String,
    pub autostart: bool,
    pub synced_lyrics: bool,
    pub closed_lyrics: bool,
    pub music_rhythm: bool,
    pub osd_popups: bool,
    pub notif_takeover: bool,
    pub notif_sound: bool,
    pub shelf_move_mode: bool,
    pub quick_search_enabled: bool,
    pub quicklook_enabled: bool,
    pub motion: MotionProfile,
    pub ai: AiConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: if winver::system_prefers_zh() {
                Lang::Zh
            } else {
                Lang::En
            },
            idle_face: IdleFace::Tool,
            island_size: IslandSize::Normal,
            backdrop: Backdrop::Glass,
            accent_mode: AccentMode::Cyan,
            opacity: 78,
            open_trigger: OpenTrigger::Hover,
            oled_hide: false,
            slim_on_maximize: true,
            hide_in_games: true,
            clock_show_date: false,
            clock_font: ClockFont::Modern,
            clock_show_seconds: false,
            pill_widget: PillWidget::None,
            weather_city: String::new(),
            autostart: false,
            synced_lyrics: true,
            closed_lyrics: true,
            music_rhythm: true,
            osd_popups: true,
            notif_takeover: true,
            notif_sound: true,
            shelf_move_mode: false,
            quick_search_enabled: true,
            quicklook_enabled: true,
            motion: if winver::animations_enabled() {
                MotionProfile::Bouncy
            } else {
                MotionProfile::Reduced
            },
            ai: AiConfig::default(),
        }
    }
}

impl Config {
    pub fn clamped(mut self) -> Self {
        self.opacity = self.opacity.clamp(0, 100);
        self
    }

    pub fn load_from(dir: &Path) -> Self {
        let path = dir.join("config.toml");
        if let Ok(text) = fs::read_to_string(&path) {
            match toml::from_str::<Config>(&text) {
                Ok(cfg) => return cfg.clamped(),
                Err(_) => {
                    let bad = dir.join("config.toml.bad");
                    let _ = fs::rename(&path, bad);
                }
            }
        }
        let def = Config::default();
        let _ = def.save_to(dir);
        def
    }

    pub fn save_to(&self, dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| format!("create data dir failed: {e}"))?;
        let path = dir.join("config.toml");
        let tmp = dir.join("config.toml.tmp");
        let body = toml::to_string_pretty(&self.clone().clamped())
            .map_err(|e| format!("serialize config failed: {e}"))?;
        fs::write(&tmp, body).map_err(|e| format!("write temp config failed: {e}"))?;
        if path.exists() {
            let _ = fs::remove_file(&path);
        }
        fs::rename(&tmp, &path).map_err(|e| format!("commit config failed: {e}"))?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn rgba8(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a,
        }
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub use_host_blur: bool,
    pub tint: Rgba,
    #[allow(dead_code)]
    pub collapsed_tint: Rgba,
    pub slim_tint: Rgba,
    pub border: Rgba,
    #[allow(dead_code)]
    pub border_top: Rgba,
    pub border_bottom: Rgba,
    pub card: Rgba,
    #[allow(dead_code)]
    pub card_hover: Rgba,
    #[allow(dead_code)]
    pub surface_elevated: Rgba,
    pub pill_active: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    pub accent_soft: Rgba,
}

impl Theme {
    pub fn resolve(cfg: &Config, blur_available: bool, accent_rgb: (u8, u8, u8)) -> Self {
        let t = (cfg.opacity.clamp(0, 100) as f32) / 100.0;
        let low = (1.0 - t).clamp(0.0, 1.0);
        let use_host_blur = cfg.backdrop == Backdrop::Glass && blur_available;
        let tint_alpha = match cfg.backdrop {
            Backdrop::Glass if use_host_blur => 0.12 + t * 0.88,
            Backdrop::Solid => 0.15 + t * 0.85,
            // Graceful fallback when transparency effects are disabled:
            Backdrop::Glass => 0.15 + t * 0.85,
        };
        let (ar, ag, ab) = accent_rgb;
        let accent = Rgba::rgba8(ar, ag, ab, 1.0);
        let card = if t < 0.35 {
            Rgba::rgba8(10, 11, 15, 0.34)
        } else {
            Rgba::rgba8(255, 255, 255, 0.055)
        };
        let card_hover = if t < 0.35 {
            Rgba::rgba8(18, 20, 26, 0.44)
        } else {
            Rgba::rgba8(255, 255, 255, 0.105)
        };
        let surface_elevated = if use_host_blur && t < 0.45 {
            Rgba::rgba8(8, 10, 14, 0.34)
        } else {
            Rgba::rgba8(255, 255, 255, 0.075)
        };

        let tint = Rgba::rgba8(8, 9, 12, tint_alpha);
        Self {
            use_host_blur,
            tint,
            collapsed_tint: tint,
            slim_tint: Rgba::rgba8(8, 9, 12, 0.55 + t * 0.45),
            border: Rgba::rgba8(255, 255, 255, 0.10 + low * 0.08),
            border_top: Rgba::rgba8(255, 255, 255, 0.06 + low * 0.06),
            border_bottom: Rgba::rgba8(255, 255, 255, 0.12 + low * 0.08),
            card,
            card_hover,
            surface_elevated,
            pill_active: Rgba::rgba8(255, 255, 255, 0.13),
            text_primary: Rgba::rgba8(248, 248, 250, 0.98),
            text_secondary: Rgba::rgba8(242, 244, 250, 0.66 + low * 0.18),
            text_muted: Rgba::rgba8(238, 240, 248, 0.44 + low * 0.22),
            accent,
            accent_soft: accent.with_alpha(0.14),
        }
    }
}

/// Resolves the data directory (portable-aware):
/// Uses `<exe_dir>/data` when `--portable` is passed or `data/` already exists next to the exe;
/// otherwise uses `%LOCALAPPDATA%\Buddy`.
pub fn is_portable_mode() -> bool {
    if std::env::args().any(|a| a == "--portable") {
        return true;
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("data").is_dir()))
        .unwrap_or(false)
}

pub fn data_dir() -> PathBuf {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from));
    let force_portable = std::env::args().any(|a| a == "--portable");
    if let Some(dir) = &exe_dir {
        let local_data = dir.join("data");
        if force_portable || local_data.is_dir() {
            let _ = fs::create_dir_all(&local_data);
            return local_data;
        }
    }
    let app_local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = app_local.join("Buddy");
    let _ = fs::create_dir_all(&dir);
    dir
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupBundle {
    pub version: u32,
    pub exported_at: String,
    pub config: Config,
}

pub fn export_backup(cfg: &Config, target: &Path) -> Result<(), String> {
    let bundle = BackupBundle {
        version: 1,
        exported_at: chrono::Local::now().to_rfc3339(),
        config: cfg.clone().clamped(),
    };
    let json = serde_json::to_string_pretty(&bundle)
        .map_err(|e| format!("serialize backup failed: {e}"))?;
    let tmp = target.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| format!("write backup failed: {e}"))?;
    if target.exists() {
        let _ = fs::remove_file(target);
    }
    fs::rename(&tmp, target).map_err(|e| format!("commit backup failed: {e}"))?;
    Ok(())
}

#[allow(dead_code)]
pub fn restore_backup(source: &Path) -> Result<Config, String> {
    let text = fs::read_to_string(source).map_err(|e| format!("read backup failed: {e}"))?;
    let bundle: BackupBundle =
        serde_json::from_str(&text).map_err(|e| format!("invalid backup file: {e}"))?;
    Ok(bundle.config.clamped())
}

/// Registers or removes Buddy from `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn sync_autostart(enabled: bool) {
    let run_key = w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run");
    let value_name = w!("Buddy");
    unsafe {
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            run_key,
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .is_err()
        {
            return;
        }
        if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.display());
                let mut wide: Vec<u16> = cmd.encode_utf16().collect();
                wide.push(0);
                let bytes =
                    std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
                let _ = RegSetValueExW(hkey, value_name, Some(0), REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(hkey, value_name);
        }
        let _ = RegCloseKey(hkey);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("buddy_v2_cfg_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn config_roundtrip_and_partial_toml() {
        let dir = temp_dir("roundtrip");
        let cfg = Config {
            language: Lang::En,
            idle_face: IdleFace::Eyes,
            backdrop: Backdrop::Solid,
            accent_mode: AccentMode::Windows,
            opacity: 150, // clamped to 100
            open_trigger: OpenTrigger::Click,
            oled_hide: true,
            slim_on_maximize: false,
            hide_in_games: true,
            clock_show_date: true,
            autostart: false,
            ..Config::default()
        };
        cfg.save_to(&dir).unwrap();
        let loaded = Config::load_from(&dir);
        assert_eq!(loaded.opacity, 100);
        assert_eq!(loaded.idle_face, IdleFace::Eyes);
        assert_eq!(loaded.open_trigger, OpenTrigger::Click);

        // Partial TOML tolerates missing fields cleanly and preserves 0..=100 opacity
        fs::write(dir.join("config.toml"), "opacity = 12\nidle_face = \"tool\"\n").unwrap();
        let partial = Config::load_from(&dir);
        assert_eq!(partial.opacity, 12);
        assert_eq!(partial.idle_face, IdleFace::Tool);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn theme_falls_back_cleanly_without_blur() {
        let cfg_low = Config {
            backdrop: Backdrop::Glass,
            opacity: 0,
            ..Config::default()
        };
        let cfg_high = Config {
            backdrop: Backdrop::Glass,
            opacity: 100,
            ..Config::default()
        };
        let glass_low = Theme::resolve(&cfg_low, true, (56, 189, 248));
        let glass_high = Theme::resolve(&cfg_high, true, (56, 189, 248));
        assert!(glass_low.use_host_blur);
        assert!(glass_high.tint.a - glass_low.tint.a > 0.80);
        assert_eq!(glass_low.collapsed_tint, glass_low.tint);
        assert_eq!(glass_high.collapsed_tint, glass_high.tint);
        assert!(glass_low.slim_tint.a >= 0.50);
        assert_eq!(glass_high.slim_tint.a, 1.0);
        assert_eq!(glass_high.tint.a, 1.0);
        assert!(glass_low.text_muted.a > 0.60);

        let solid_low = Theme::resolve(
            &Config {
                backdrop: Backdrop::Solid,
                opacity: 0,
                ..Config::default()
            },
            false,
            (56, 189, 248),
        );
        let solid_high = Theme::resolve(
            &Config {
                backdrop: Backdrop::Solid,
                opacity: 100,
                ..Config::default()
            },
            false,
            (56, 189, 248),
        );
        assert!(!solid_low.use_host_blur);
        assert!(solid_high.tint.a - solid_low.tint.a > 0.80);
        assert_eq!(solid_low.collapsed_tint, solid_low.tint);
        assert_eq!(solid_high.collapsed_tint, solid_high.tint);
        assert!(solid_low.border.a >= 0.08);
        assert_eq!(solid_high.text_primary.a, 0.98);

        let motion_toml = "motion = \"smooth\"\n";
        let dir = temp_dir("motion");
        fs::write(dir.join("config.toml"), motion_toml).unwrap();
        assert_eq!(Config::load_from(&dir).motion, MotionProfile::Smooth);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn backup_export_and_restore_roundtrip() {
        let dir = temp_dir("backup");
        let file = dir.join("buddy-backup.json");
        let cfg = Config {
            language: Lang::Zh,
            idle_face: IdleFace::Eyes,
            opacity: 84,
            ..Config::default()
        };
        export_backup(&cfg, &file).unwrap();
        let restored = restore_backup(&file).unwrap();
        assert_eq!(restored, cfg);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clock_font_and_pill_widget_roundtrip_and_cycle() {
        let dir = temp_dir("clock_widget");
        let cfg = Config {
            clock_font: ClockFont::Geometric,
            clock_show_seconds: true,
            pill_widget: PillWidget::System,
            weather_city: "Shanghai".into(),
            ..Config::default()
        };
        cfg.save_to(&dir).unwrap();
        let loaded = Config::load_from(&dir);
        assert_eq!(loaded.clock_font, ClockFont::Geometric);
        assert!(loaded.clock_show_seconds);
        assert_eq!(loaded.pill_widget, PillWidget::System);
        assert_eq!(loaded.weather_city, "Shanghai");

        // Old TOML without new fields loads cleanly with defaults
        fs::write(dir.join("config.toml"), "opacity = 42\n").unwrap();
        let old = Config::load_from(&dir);
        assert_eq!(old.opacity, 42);
        assert_eq!(old.clock_font, ClockFont::Modern);
        assert!(!old.clock_show_seconds);
        assert_eq!(old.pill_widget, PillWidget::None);
        assert!(old.weather_city.is_empty());

        // Cycle forward/backward with and without battery
        assert_eq!(PillWidget::None.cycle(1, true), PillWidget::Weather);
        assert_eq!(PillWidget::Network.cycle(1, true), PillWidget::Battery);
        assert_eq!(PillWidget::Battery.cycle(1, true), PillWidget::None);
        assert_eq!(PillWidget::Network.cycle(1, false), PillWidget::None);
        assert_eq!(PillWidget::None.cycle(-1, false), PillWidget::Network);
        assert_eq!(PillWidget::None.cycle(-1, true), PillWidget::Battery);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn notif_settings_default_on_legacy_toml_and_roundtrip() {
        let dir = temp_dir("notif_cfg");
        fs::write(dir.join("config.toml"), "opacity = 66\n").unwrap();
        let legacy = Config::load_from(&dir);
        assert_eq!(legacy.opacity, 66);
        assert!(legacy.notif_takeover);
        assert!(legacy.notif_sound);
        assert_eq!(legacy.island_size, IslandSize::Normal);

        let custom = Config {
            notif_takeover: false,
            notif_sound: false,
            island_size: IslandSize::Large,
            ..Config::default()
        };
        custom.save_to(&dir).unwrap();
        let loaded = Config::load_from(&dir);
        assert!(!loaded.notif_takeover);
        assert!(!loaded.notif_sound);
        assert_eq!(loaded.island_size, IslandSize::Large);
        let _ = fs::remove_dir_all(&dir);
    }
}
