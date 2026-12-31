//! Island geometry, idle-mode state machine, DPI/monitor lookup, idle nap check,
//! and accurate game-only fullscreen detection (ported from Buddy v1).

use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsZoomed, GWL_STYLE, WS_CAPTION,
};
use windows::core::PWSTR;

use crate::config::{IdleFace, IslandSize, PillWidget};
use crate::panels::SettingsTab;
use crate::ui::PanelId;

/// Fixed overlay window logical size (DIPs). Multiples of 4 so canvas width/height
/// and centered coordinates are exact integer physical pixels at 100%/125%/150%/175% DPI.
pub const CANVAS_W: f32 = 720.0;
pub const CANVAS_H: f32 = 620.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandMode {
    Hidden,
    Slim,
    Collapsed,
    Osd,
    TimerBar,
    Expanded,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IslandShape {
    pub rect: RectF,
    pub radius: f32,
    pub ear_radius: f32,
}

/// Computes the dynamic expanded height for the unified `Home` panel
/// (always multiples of 4 DIPs for crisp 125% DPI rendering).
pub fn home_expanded_height(
    has_music_strip: bool,
    has_lyrics_stage: bool,
    mixer_apps: usize,
    audio_picker_rows: usize,
) -> f32 {
    let mut h = 292.0;
    if has_music_strip {
        h += 88.0;
        if has_lyrics_stage {
            h += 112.0;
        }
    }
    if audio_picker_rows > 0 {
        let rows = audio_picker_rows.min(5);
        h += 12.0 + rows as f32 * 28.0;
    }
    let apps = mixer_apps.min(3);
    if apps > 0 {
        h += 8.0 + apps as f32 * 24.0;
    }
    h.min(CANVAS_H - 8.0)
}

/// Centered top notification banner geometry scaled to `IslandSize` (multiples of 4 DIPs).
pub fn notif_banner_shape(size: IslandSize, canvas_w: f32) -> IslandShape {
    let (w, h, r, ear) = match size {
        IslandSize::Compact => (396.0, 56.0, 24.0, 10.0),
        IslandSize::Normal => (436.0, 64.0, 26.0, 11.0),
        IslandSize::Large => (476.0, 72.0, 28.0, 12.0),
    };
    IslandShape {
        rect: RectF::new(((canvas_w - w) * 0.5).round(), 0.0, w, h),
        radius: r,
        ear_radius: ear,
    }
}

/// Computes the centered flush-top macOS notch geometry in canvas DIP coordinates.
/// `rect.w` is the inner notch body width (between the two outward concave top ears).
#[allow(clippy::too_many_arguments)]
pub fn target_shape(
    mode: IslandMode,
    face: IdleFace,
    show_date: bool,
    show_seconds: bool,
    pill_widget: PillWidget,
    has_live_media: bool,
    has_live_timer: bool,
    active_tab: PanelId,
    settings_tab: Option<SettingsTab>,
    home_has_music: bool,
    home_lyrics_stage: bool,
    home_mixer_apps: usize,
    home_audio_picker_rows: usize,
    island_size: IslandSize,
    canvas_w: f32,
) -> IslandShape {
    let (w, h, r, ear) = match mode {
        IslandMode::Hidden => (160.0, 2.0, 2.0, 0.0),
        IslandMode::Slim => match island_size {
            IslandSize::Compact => (144.0, 6.0, 3.0, 2.0),
            IslandSize::Normal => (164.0, 6.0, 3.0, 2.0),
            IslandSize::Large => (184.0, 6.0, 3.0, 2.0),
        },
        IslandMode::Osd => match island_size {
            IslandSize::Compact => (348.0, 52.0, 22.0, 9.0),
            IslandSize::Normal => (392.0, 60.0, 26.0, 11.0),
            IslandSize::Large => (436.0, 68.0, 28.0, 12.0),
        },
        IslandMode::TimerBar => match island_size {
            IslandSize::Compact => (384.0, 96.0, 24.0, 10.0),
            IslandSize::Normal => (416.0, 100.0, 26.0, 11.0),
            IslandSize::Large => (448.0, 104.0, 28.0, 12.0),
        },
        IslandMode::Collapsed => {
            if has_live_media && has_live_timer {
                match island_size {
                    IslandSize::Compact => (496.0, 56.0, 24.0, 10.0),
                    IslandSize::Normal => (552.0, 64.0, 26.0, 11.0),
                    IslandSize::Large => (604.0, 72.0, 28.0, 12.0),
                }
            } else if has_live_timer {
                match island_size {
                    IslandSize::Compact => (272.0, 48.0, 22.0, 9.0),
                    IslandSize::Normal => (324.0, 56.0, 24.0, 10.0),
                    IslandSize::Large => (372.0, 64.0, 26.0, 11.0),
                }
            } else {
                match face {
                    IdleFace::Tool if has_live_media => match island_size {
                        IslandSize::Compact => (432.0, 56.0, 24.0, 10.0),
                        IslandSize::Normal => (496.0, 64.0, 26.0, 11.0),
                        IslandSize::Large => (552.0, 72.0, 28.0, 12.0),
                    },
                    IdleFace::Tool => {
                        match (
                            island_size,
                            pill_widget != PillWidget::None,
                            show_date,
                            show_seconds,
                        ) {
                            (IslandSize::Compact, false, false, false) => (248.0, 48.0, 22.0, 9.0),
                            (IslandSize::Compact, false, false, true) => (276.0, 48.0, 22.0, 9.0),
                            (IslandSize::Compact, false, true, false) => (308.0, 48.0, 22.0, 9.0),
                            (IslandSize::Compact, false, true, true) => (336.0, 48.0, 22.0, 9.0),
                            (IslandSize::Compact, true, false, false) => (320.0, 48.0, 22.0, 9.0),
                            (IslandSize::Compact, true, false, true) => (344.0, 48.0, 22.0, 9.0),
                            (IslandSize::Compact, true, true, false) => (384.0, 48.0, 22.0, 9.0),
                            (IslandSize::Compact, true, true, true) => (408.0, 48.0, 22.0, 9.0),

                            (IslandSize::Normal, false, false, false) => (296.0, 56.0, 24.0, 10.0),
                            (IslandSize::Normal, false, false, true) => (328.0, 56.0, 24.0, 10.0),
                            (IslandSize::Normal, false, true, false) => (360.0, 56.0, 24.0, 10.0),
                            (IslandSize::Normal, false, true, true) => (392.0, 56.0, 24.0, 10.0),
                            (IslandSize::Normal, true, false, false) => (376.0, 56.0, 24.0, 10.0),
                            (IslandSize::Normal, true, false, true) => (404.0, 56.0, 24.0, 10.0),
                            (IslandSize::Normal, true, true, false) => (448.0, 56.0, 24.0, 10.0),
                            (IslandSize::Normal, true, true, true) => (476.0, 56.0, 24.0, 10.0),

                            (IslandSize::Large, false, false, false) => (344.0, 64.0, 26.0, 11.0),
                            (IslandSize::Large, false, false, true) => (380.0, 64.0, 26.0, 11.0),
                            (IslandSize::Large, false, true, false) => (412.0, 64.0, 26.0, 11.0),
                            (IslandSize::Large, false, true, true) => (448.0, 64.0, 26.0, 11.0),
                            (IslandSize::Large, true, false, false) => (432.0, 64.0, 26.0, 11.0),
                            (IslandSize::Large, true, false, true) => (464.0, 64.0, 26.0, 11.0),
                            (IslandSize::Large, true, true, false) => (508.0, 64.0, 26.0, 11.0),
                            (IslandSize::Large, true, true, true) => (540.0, 64.0, 26.0, 11.0),
                        }
                    }
                    IdleFace::Eyes => {
                        if has_live_media {
                            match island_size {
                                IslandSize::Compact => (280.0, 48.0, 22.0, 9.0),
                                IslandSize::Normal => (332.0, 56.0, 24.0, 10.0),
                                IslandSize::Large => (384.0, 64.0, 26.0, 11.0),
                            }
                        } else {
                            match island_size {
                                IslandSize::Compact => (248.0, 48.0, 22.0, 9.0),
                                IslandSize::Normal => (296.0, 56.0, 24.0, 10.0),
                                IslandSize::Large => (344.0, 64.0, 26.0, 11.0),
                            }
                        }
                    }
                }
            }
        }
        // Unified expanded width per size tier keeps header tabs anchored cleanly!
        IslandMode::Expanded => {
            let (ew, er, eear) = match island_size {
                IslandSize::Compact => (536.0, 26.0, 11.0),
                IslandSize::Normal => (568.0, 28.0, 12.0),
                IslandSize::Large => (600.0, 28.0, 12.0),
            };
            match settings_tab {
                Some(SettingsTab::General) => (ew, 424.0, er, eear),
                Some(SettingsTab::Ai) => (ew, 400.0, er, eear),
                None => match active_tab {
                    PanelId::Home => (
                        ew,
                        home_expanded_height(
                            home_has_music,
                            home_lyrics_stage,
                            home_mixer_apps,
                            home_audio_picker_rows,
                        ),
                        er,
                        eear,
                    ),
                    PanelId::Shelf => (ew, 224.0, er, eear),
                    PanelId::Memory => (ew, 400.0, er, eear),
                    PanelId::Ai => (ew, 404.0, er, eear),
                    PanelId::Notifications => (ew, 400.0, er, eear),
                },
            }
        }
    };
    let x = ((canvas_w - w) * 0.5).round();
    IslandShape {
        rect: RectF::new(x, 0.0, w, h),
        radius: r,
        ear_radius: ear,
    }
}

/// Pure policy determining which idle mode the island should adopt when not expanded.
pub fn decide_idle_mode(
    in_game: bool,
    hide_in_games: bool,
    maximized_fg: bool,
    slim_on_max: bool,
    oled_hide: bool,
    cursor_near_top: bool,
) -> IslandMode {
    if in_game && hide_in_games {
        return IslandMode::Hidden;
    }
    if oled_hide && !cursor_near_top {
        return IslandMode::Hidden;
    }
    if maximized_fg && slim_on_max && !cursor_near_top {
        return IslandMode::Slim;
    }
    IslandMode::Collapsed
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorMetrics {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width_px: i32,
    pub height_px: i32,
    pub work_x: i32,
    pub work_y: i32,
    pub work_w: i32,
    pub work_h: i32,
    pub dpi: u32,
    pub hmon_raw: isize,
}

impl MonitorMetrics {
    pub fn scale(&self) -> f32 {
        (self.dpi as f32 / 96.0).max(1.0)
    }
}

fn monitor_metrics_from_hmonitor(hmon: HMONITOR) -> MonitorMetrics {
    unsafe {
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(hmon, &mut mi);
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        MonitorMetrics {
            origin_x: mi.rcMonitor.left,
            origin_y: mi.rcMonitor.top,
            width_px: mi.rcMonitor.right - mi.rcMonitor.left,
            height_px: mi.rcMonitor.bottom - mi.rcMonitor.top,
            work_x: mi.rcWork.left,
            work_y: mi.rcWork.top,
            work_w: mi.rcWork.right - mi.rcWork.left,
            work_h: mi.rcWork.bottom - mi.rcWork.top,
            dpi: dpi_x.max(96),
            hmon_raw: hmon.0 as isize,
        }
    }
}

pub fn primary_monitor_metrics() -> MonitorMetrics {
    let pt = POINT { x: 0, y: 0 };
    let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY) };
    monitor_metrics_from_hmonitor(hmon)
}

#[allow(dead_code)]
pub fn monitor_metrics_at_point(x: i32, y: i32) -> MonitorMetrics {
    let pt = POINT { x, y };
    let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    monitor_metrics_from_hmonitor(hmon)
}

/// Returns milliseconds elapsed since the last keyboard or mouse input.
pub fn system_idle_ms() -> u32 {
    unsafe {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut info).as_bool() {
            GetTickCount().wrapping_sub(info.dwTime)
        } else {
            0
        }
    }
}

/// Returns true if the foreground window is a maximized normal application.
pub fn is_foreground_maximized(own_pid: u32) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == own_pid {
            return false;
        }
        let cls = get_window_class(fg);
        if is_shell_or_desktop_class(&cls) {
            return false;
        }
        IsZoomed(fg).as_bool()
    }
}

fn get_window_class(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut buf);
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }
}

fn get_window_title_lower(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 128];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase()
        } else {
            String::new()
        }
    }
}

fn query_process_image_path_lower(pid: u32) -> Option<String> {
    unsafe {
        let proc_handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path_buf = [0u16; 512];
        let mut len = path_buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            proc_handle,
            PROCESS_NAME_WIN32,
            PWSTR(path_buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(proc_handle);
        if ok && len > 0 {
            return Some(String::from_utf16_lossy(&path_buf[..len as usize]).to_ascii_lowercase());
        }
    }
    None
}

pub(crate) fn is_shell_or_desktop_class(cls: &str) -> bool {
    matches!(
        cls,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "Windows.UI.Core.CoreWindow"
            | "MultitaskingViewFrame"
            | "ForegroundStaging"
    )
}

fn is_non_game_window_class(win_class: &str) -> bool {
    matches!(
        win_class,
        "Chrome_WidgetWin_0"
            | "Chrome_WidgetWin_1"
            | "Chrome_RenderWidgetHostHWND"
            | "MozillaWindowClass"
            | "MozillaDialogClass"
            | "ApplicationFrameWindow"
            | "CASCADIA_HOSTING_WINDOW_CLASS"
            | "ConsoleWindowClass"
            | "VirtualConsoleClass"
            | "CabinetWClass"
            | "ExploreWClass"
            | "Electron"
    ) || (win_class.starts_with("Qt") && win_class.ends_with("QWindowIcon"))
        || win_class.starts_with("HwndWrapper[")
}

fn is_known_game_class(cls: &str) -> bool {
    matches!(
        cls,
        "UnityWndClass"
            | "UnrealWindow"
            | "RiotWindowClass"
            | "Valve001"
            | "TslGame"
            | "Respawn001"
            | "CryENGINE"
            | "Frostbite"
            | "LaunchUnrealUWindowsClient"
            | "grcWindow"
            | "sgaWinClass"
            | "LWJGL"
    )
}

fn is_non_game_exe(exe_name: &str) -> bool {
    const NON_GAME_EXES: &[&str] = &[
        "chrome.exe", "msedge.exe", "msedgewebview2.exe", "firefox.exe", "brave.exe",
        "opera.exe", "vivaldi.exe", "arc.exe", "zen.exe", "code.exe", "devenv.exe",
        "cursor.exe", "windsurf.exe", "antigravity.exe", "trae.exe", "zed.exe",
        "explorer.exe", "applicationframehost.exe", "notepad.exe", "obsidian.exe",
        "notion.exe", "winword.exe", "excel.exe", "powerpnt.exe", "vlc.exe",
        "potplayermini64.exe", "mpv.exe", "bilibili.exe", "qq.exe", "wechat.exe",
        "weixin.exe", "feishu.exe", "dingtalk.exe", "wemeetapp.exe", "zoom.exe",
        "teams.exe", "discord.exe", "spotify.exe", "cloudmusic.exe", "qqmusic.exe",
        "windowsterminal.exe", "powershell.exe", "pwsh.exe", "cmd.exe", "taskmgr.exe",
        "buddy.exe", "steam.exe", "steamwebhelper.exe", "epicgameslauncher.exe",
        "riotclientservices.exe", "wegame.exe", "hoyoplay.exe", "launcher.exe",
        "wallpaper32.exe", "wallpaper64.exe", "wallpaperui.exe", "ui32.exe",
        "webwallpaper32.exe", "obs64.exe", "gamebar.exe",
    ];
    NON_GAME_EXES.contains(&exe_name)
}

fn is_known_game_signature(exe_path_lower: &str, exe_name: &str, cls: &str, title_lower: &str) -> bool {
    if is_known_game_class(cls) {
        return true;
    }
    if exe_name.starts_with("unins") || exe_name.contains("crashhandler") || exe_name.contains("crashpad") {
        return false;
    }
    const PATH_FRAGMENTS: &[&str] = &[
        "\\steamapps\\common\\", "\\steamlibrary\\", "\\epic games\\", "\\riot games\\",
        "\\wegameapps\\", "\\xboxgames\\", "\\ubisoft game launcher\\games\\",
        "\\ea games\\", "\\battle.net\\", "\\hoyoverse\\", "\\hoyoplay\\games\\",
        "\\mihoyo\\", "\\genshin impact\\", "\\kuro games\\", "\\rockstar games\\",
    ];
    if PATH_FRAGMENTS.iter().any(|f| exe_path_lower.contains(f)) {
        return true;
    }
    if exe_name.ends_with("-win64-shipping.exe") || exe_name.ends_with("-win32-shipping.exe") {
        return true;
    }
    if (exe_name == "javaw.exe" || exe_name == "java.exe") && title_lower.contains("minecraft") {
        return true;
    }
    const GAME_EXES: &[&str] = &[
        "valorant-win64-shipping.exe", "league of legends.exe", "yuanshen.exe",
        "genshinimpact.exe", "starrail.exe", "zenlesszonezero.exe", "cs2.exe",
        "dota2.exe", "overwatch.exe", "r5apex.exe", "eldenring.exe", "sekiro.exe",
        "cyberpunk2077.exe", "gtav.exe", "gta5.exe", "rdr2.exe", "helldivers2.exe",
        "palworld-win64-shipping.exe", "b1-win64-shipping.exe", "wow.exe", "bg3.exe",
        "witcher3.exe", "monsterhunterwilds.exe",
    ];
    GAME_EXES.contains(&exe_name)
}

pub fn classify_foreground_game(
    exe_path_opt: Option<&str>,
    win_class: &str,
    title_lower: &str,
    covers_screen: bool,
    is_d3d_exclusive: bool,
    has_caption: bool,
    large_window: bool,
) -> bool {
    if is_shell_or_desktop_class(win_class) || is_non_game_window_class(win_class) {
        return false;
    }
    let Some(raw_path) = exe_path_opt else {
        if is_known_game_class(win_class) {
            return large_window || covers_screen || is_d3d_exclusive;
        }
        return is_d3d_exclusive && covers_screen && !has_caption;
    };
    let path_lower = raw_path.to_ascii_lowercase();
    let exe_name = Path::new(&path_lower)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if is_non_game_exe(exe_name) {
        return false;
    }
    if is_known_game_signature(&path_lower, exe_name, win_class, title_lower) {
        return large_window || covers_screen || is_d3d_exclusive;
    }
    is_d3d_exclusive && covers_screen && !has_caption
}

pub fn detect_active_game(own_pid: u32) -> bool {
    unsafe {
        let d3d_exclusive = SHQueryUserNotificationState()
            .map(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
            .unwrap_or(false);
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        let mut fg_pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        if fg_pid == own_pid || fg_pid == 0 {
            return false;
        }
        let cls = get_window_class(fg);
        if is_shell_or_desktop_class(&cls) || is_non_game_window_class(&cls) {
            return false;
        }
        let mut fg_rect = RECT::default();
        if GetWindowRect(fg, &mut fg_rect).is_err() {
            return false;
        }
        let large_window = (fg_rect.right - fg_rect.left) >= 640 && (fg_rect.bottom - fg_rect.top) >= 480;
        let mut covers_screen = false;
        let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let m = mi.rcMonitor;
            covers_screen = fg_rect.left <= m.left + 3
                && fg_rect.top <= m.top + 3
                && fg_rect.right >= m.right - 3
                && fg_rect.bottom >= m.bottom - 3;
        }
        let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
        let has_caption = (style & WS_CAPTION.0) == WS_CAPTION.0;
        let exe_path = query_process_image_path_lower(fg_pid);
        let title_lower = get_window_title_lower(fg);
        classify_foreground_game(
            exe_path.as_deref(),
            &cls,
            &title_lower,
            covers_screen,
            d3d_exclusive,
            has_caption,
            large_window,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_shape_centers_horizontally() {
        let s = target_shape(IslandMode::Collapsed, IdleFace::Tool, false, false, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(s.rect.x, (CANVAS_W - s.rect.w) * 0.5);
        assert_eq!(s.rect.y, 0.0);
        assert_eq!(s.rect.w, 296.0);
        assert_eq!(s.rect.h, 56.0);
        assert_eq!(s.ear_radius, 10.0);
        let date = target_shape(IslandMode::Collapsed, IdleFace::Tool, true, false, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(date.rect.w, 360.0);
        assert_eq!(date.rect.h, 56.0);
        let date_sec = target_shape(IslandMode::Collapsed, IdleFace::Tool, true, true, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(date_sec.rect.w, 392.0);
        let w_only = target_shape(IslandMode::Collapsed, IdleFace::Tool, false, false, PillWidget::System, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(w_only.rect.w, 376.0);
        let w_date_sec = target_shape(IslandMode::Collapsed, IdleFace::Tool, true, true, PillWidget::Weather, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(w_date_sec.rect.w, 476.0);
        let eyes = target_shape(IslandMode::Collapsed, IdleFace::Eyes, false, false, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(eyes.rect.w, 296.0);
        assert_eq!(eyes.rect.h, 56.0);
        let eyes_music = target_shape(IslandMode::Collapsed, IdleFace::Eyes, false, false, PillWidget::None, true, false, PanelId::Home, None, true, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(eyes_music.rect.w, 332.0);
        assert_eq!(eyes_music.rect.h, 56.0);
        for sz in [IslandSize::Compact, IslandSize::Normal, IslandSize::Large] {
            let em = target_shape(IslandMode::Collapsed, IdleFace::Eyes, false, false, PillWidget::None, true, false, PanelId::Home, None, true, false, 0, 0, sz, CANVAS_W);
            assert_eq!((em.rect.w as i32) % 4, 0);
        }
        let live = target_shape(IslandMode::Collapsed, IdleFace::Tool, false, false, PillWidget::None, true, false, PanelId::Home, None, true, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(live.rect.w, 496.0);
        assert_eq!(live.rect.h, 64.0);
        assert!(live.rect.w > date.rect.w);

        let timer_only = target_shape(IslandMode::Collapsed, IdleFace::Eyes, false, false, PillWidget::None, false, true, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(timer_only.rect.w, 324.0);
        assert_eq!(timer_only.rect.h, 56.0);
        let timer_media = target_shape(IslandMode::Collapsed, IdleFace::Tool, false, false, PillWidget::None, true, true, PanelId::Home, None, true, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(timer_media.rect.w, 552.0);
        assert_eq!(timer_media.rect.h, 64.0);
        let timer_bar = target_shape(IslandMode::TimerBar, IdleFace::Tool, false, false, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(timer_bar.rect.w, 416.0);
        assert_eq!(timer_bar.rect.h, 100.0);

        // Verify all collapsed widths across all 3 sizes are whole multiples of 4 DIPs for crisp 125% DPI.
        for size in [IslandSize::Compact, IslandSize::Normal, IslandSize::Large] {
            for show_date in [false, true] {
                for show_sec in [false, true] {
                    for w in PillWidget::ALL {
                        let sh = target_shape(IslandMode::Collapsed, IdleFace::Tool, show_date, show_sec, w, false, false, PanelId::Home, None, false, false, 0, 0, size, CANVAS_W);
                        assert_eq!((sh.rect.w as i32) % 4, 0);
                        assert_eq!((sh.rect.h as i32) % 4, 0);
                    }
                }
            }
        }

        assert_eq!(home_expanded_height(false, false, 0, 0), 292.0);
        assert_eq!(home_expanded_height(true, false, 0, 0), 380.0);
        assert_eq!(home_expanded_height(true, true, 0, 0), 492.0);
        assert_eq!(home_expanded_height(false, false, 2, 0), 348.0);
        assert_eq!(home_expanded_height(true, false, 3, 0), 460.0);
        assert_eq!(home_expanded_height(true, true, 3, 0), 572.0);
        assert_eq!(home_expanded_height(true, false, 8, 0), 460.0);
        assert_eq!(home_expanded_height(true, false, 3, 5), 612.0);
        assert!(home_expanded_height(true, true, 3, 8) <= CANVAS_H);

        let exp_h0 = target_shape(IslandMode::Expanded, IdleFace::Eyes, false, false, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        let exp_h1 = target_shape(IslandMode::Expanded, IdleFace::Eyes, false, false, PillWidget::None, false, false, PanelId::Home, None, true, false, 3, 0, IslandSize::Normal, CANVAS_W);
        let exp_ai = target_shape(IslandMode::Expanded, IdleFace::Eyes, false, false, PillWidget::None, false, false, PanelId::Ai, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        let exp_set_g = target_shape(IslandMode::Expanded, IdleFace::Eyes, false, false, PillWidget::None, false, false, PanelId::Home, Some(SettingsTab::General), false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        let exp_set_ai = target_shape(IslandMode::Expanded, IdleFace::Eyes, false, false, PillWidget::None, false, false, PanelId::Home, Some(SettingsTab::Ai), false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(exp_h0.rect.w, 568.0);
        assert_eq!(exp_h0.rect.h, 292.0);
        assert_eq!(exp_h1.rect.h, 460.0);
        assert_eq!(exp_ai.rect.h, 404.0);
        assert_eq!(exp_set_g.rect.h, 424.0);
        assert_eq!(exp_set_ai.rect.h, 400.0);
        assert_eq!(exp_h0.ear_radius, 12.0);
        let exp_notif = target_shape(IslandMode::Expanded, IdleFace::Eyes, false, false, PillWidget::None, false, false, PanelId::Notifications, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W);
        assert_eq!(exp_notif.rect.w, 568.0);
        assert_eq!(exp_notif.rect.h, 400.0);
        let exp_large = target_shape(IslandMode::Expanded, IdleFace::Eyes, false, false, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Large, CANVAS_W);
        assert_eq!(exp_large.rect.w, 600.0);
        let exp_compact = target_shape(IslandMode::Expanded, IdleFace::Eyes, false, false, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Compact, CANVAS_W);
        assert_eq!(exp_compact.rect.w, 536.0);
        for sz in [IslandSize::Compact, IslandSize::Normal, IslandSize::Large] {
            let nb = notif_banner_shape(sz, CANVAS_W);
            assert_eq!((nb.rect.w as i32) % 4, 0);
            assert_eq!((nb.rect.h as i32) % 4, 0);
            assert_eq!((nb.rect.x as i32) % 2, 0);
        }
    }

    #[test]
    fn idle_mode_priority_matches_spec() {
        assert_eq!(decide_idle_mode(true, true, false, true, false, true), IslandMode::Hidden);
        assert_eq!(decide_idle_mode(true, false, false, true, false, false), IslandMode::Collapsed);
        assert_eq!(decide_idle_mode(false, true, false, true, true, false), IslandMode::Hidden);
        assert_eq!(decide_idle_mode(false, true, false, true, true, true), IslandMode::Collapsed);
        assert_eq!(decide_idle_mode(false, true, true, true, false, false), IslandMode::Slim);
        assert_eq!(decide_idle_mode(false, true, true, true, false, true), IslandMode::Collapsed);
    }

    #[test]
    fn game_detector_skips_browsers_and_launchers() {
        assert!(!classify_foreground_game(
            Some(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            "Chrome_WidgetWin_1",
            "youtube",
            true,
            false,
            false,
            true
        ));
        assert!(!classify_foreground_game(
            Some(r"C:\Program Files (x86)\Steam\steamapps\common\wallpaper_engine\wallpaper64.exe"),
            "WallpaperClass",
            "wallpaper engine",
            true,
            true,
            false,
            true
        ));
        assert!(classify_foreground_game(
            Some(r"D:\SteamLibrary\steamapps\common\EldenRing\Game\eldenring.exe"),
            "ELDEN RING",
            "elden ring",
            false,
            false,
            true,
            true
        ));
    }
}
