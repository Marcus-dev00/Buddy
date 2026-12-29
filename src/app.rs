//! Single UI-thread application controller coordinating state, timers, sensors, and rendering.

use chrono::{Local, Timelike};
use std::path::PathBuf;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_BACK, VK_CONTROL, VK_DELETE, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RIGHT,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, KillTimer, PostQuitMessage, SetForegroundWindow, SetTimer,
    SW_SHOWNORMAL, WM_LBUTTONDBLCLK, WM_RBUTTONUP,
};
use windows_core::{w, PCWSTR};

use crate::config::{self, AccentMode, Config, IdleFace, OpenTrigger, Theme};
use crate::events::{AppCommand, AppEvent, EventBus};
use crate::panels::{draw_island, IslandUiState};
use crate::presence::{
    self, decide_idle_mode, detect_active_game, is_foreground_maximized, primary_monitor_metrics,
    system_idle_ms, target_shape, IslandMode, MonitorMetrics, RectF, CANVAS_H, CANVAS_W,
};
use crate::render::{IslandVisual, RenderDevice};
use crate::ui::{Action, HitRegion, Painter};
use crate::window::overlay::{
    ensure_topmost, position_overlay_hwnd, set_activatable, set_click_through,
};
use crate::window::settings::SettingsWindow;
use crate::window::tray::TrayIcon;
use crate::window::update_ime_position;
use crate::winver;

const TIMER_CURSOR: usize = 1;
const TIMER_PRESENCE: usize = 2;
const TIMER_CLOCK: usize = 3;
const TIMER_REST: usize = 4;
const TIMER_BLINK: usize = 5;
const TIMER_CARET: usize = 6;

const SLEEP_AFTER_MS: u32 = 10 * 60 * 1000;

pub struct App {
    pub hwnd: HWND,
    pub bus: EventBus,
    data_dir: PathBuf,
    cfg: Config,
    accent_rgb: (u8, u8, u8),
    theme: Theme,
    metrics: MonitorMetrics,
    device: RenderDevice,
    visual: IslandVisual,
    _tray: TrayIcon,
    settings_win: Option<SettingsWindow>,

    mode: IslandMode,
    ui: IslandUiState,
    hits: Vec<HitRegion>,
    caret_rect: Option<RectF>,
    pending_surrogate: Option<u16>,

    own_pid: u32,
    in_game: bool,
    maximized_fg: bool,
    cursor_near_top: bool,
    last_minute: u32,
    hover_open_ticks: u8,
    hover_leave_ticks: u8,
}

impl App {
    pub fn new(hwnd: HWND, bus: EventBus) -> windows_core::Result<Self> {
        let data_dir = config::data_dir();
        let cfg = Config::load_from(&data_dir);
        let accent_rgb = resolve_accent(&cfg);
        let theme = Theme::resolve(&cfg, winver::blur_behind(), accent_rgb);
        let metrics = primary_monitor_metrics();
        let device = RenderDevice::new()?;
        let mode = IslandMode::Collapsed;
        let shape = target_shape(mode, cfg.idle_face, cfg.clock_show_date, CANVAS_W);
        let visual = IslandVisual::attach(
            &device,
            hwnd,
            CANVAS_W,
            CANVAS_H,
            metrics.scale(),
            shape,
            &theme,
        )?;
        let tray = TrayIcon::add(hwnd);
        let now = Local::now();

        let mut app = Self {
            hwnd,
            bus,
            data_dir,
            cfg,
            accent_rgb,
            theme,
            metrics,
            device,
            visual,
            _tray: tray,
            settings_win: None,
            mode,
            ui: IslandUiState::default(),
            hits: Vec::new(),
            caret_rect: None,
            pending_surrogate: None,
            own_pid: std::process::id(),
            in_game: false,
            maximized_fg: false,
            cursor_near_top: false,
            last_minute: now.minute(),
            hover_open_ticks: 0,
            hover_leave_ticks: 0,
        };

        app.redraw();
        unsafe {
            let _ = SetTimer(Some(hwnd), TIMER_CURSOR, 50, None);
            let _ = SetTimer(Some(hwnd), TIMER_PRESENCE, 1000, None);
            let _ = SetTimer(Some(hwnd), TIMER_CLOCK, 1000, None);
            let _ = SetTimer(Some(hwnd), TIMER_BLINK, 3800, None);
        }
        Ok(app)
    }

    pub fn on_timer(&mut self, id: usize) {
        match id {
            TIMER_CURSOR => self.poll_cursor(),
            TIMER_PRESENCE => self.poll_presence(),
            TIMER_CLOCK => self.poll_clock(),
            TIMER_REST => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_REST);
                }
                if self.mode != IslandMode::Expanded {
                    self.device.rest();
                }
            }
            TIMER_BLINK => self.step_blink(),
            TIMER_CARET => {
                if self.mode == IslandMode::Expanded && self.ui.ai_input.focused {
                    self.ui.caret_visible = !self.ui.caret_visible;
                    self.redraw();
                }
            }
            _ => {}
        }
    }

    fn poll_cursor(&mut self) {
        let mut pt = POINT::default();
        let mut wr = RECT::default();
        unsafe {
            if GetCursorPos(&mut pt).is_err() || GetWindowRect(self.hwnd, &mut wr).is_err() {
                return;
            }
        }
        let scale = self.metrics.scale();
        let lx = (pt.x - wr.left) as f32 / scale;
        let ly = (pt.y - wr.top) as f32 / scale;
        let near_top = pt.y <= self.metrics.origin_y + (10.0 * scale) as i32
            && lx >= (CANVAS_W * 0.5 - 120.0)
            && lx <= (CANVAS_W * 0.5 + 120.0);

        let shape = target_shape(self.mode, self.cfg.idle_face, self.cfg.clock_show_date, CANVAS_W);
        let hit_rect = match self.mode {
            IslandMode::Slim => RectF::new(shape.rect.x - 16.0, 0.0, shape.rect.w + 32.0, 22.0),
            IslandMode::Hidden => RectF::new(shape.rect.x - 16.0, 0.0, shape.rect.w + 32.0, 10.0),
            _ => shape.rect,
        };
        let inside = hit_rect.contains(lx, ly) && !self.in_game;
        set_click_through(self.hwnd, !inside);

        if near_top != self.cursor_near_top {
            self.cursor_near_top = near_top;
            if self.mode != IslandMode::Expanded {
                self.sync_idle_mode(true);
            }
        }

        // Hover tracking & gaze for Buddy Eyes face
        let prev_hover = self.ui.is_hovered;
        let prev_dx = self.ui.hover_dx;
        let prev_dy = self.ui.hover_dy;
        self.ui.is_hovered = inside;

        if self.mode == IslandMode::Collapsed && self.cfg.idle_face == IdleFace::Eyes && !self.ui.is_sleeping {
            let cx = shape.rect.x + shape.rect.w * 0.5;
            let cy = shape.rect.y + shape.rect.h * 0.5;
            let dx = ((lx - cx) / 220.0).clamp(-1.0, 1.0);
            let dy = ((ly - cy) / 140.0).clamp(-1.0, 1.0);
            if (dx - prev_dx).abs() > 0.06 || (dy - prev_dy).abs() > 0.06 || prev_hover != inside {
                self.ui.hover_dx = dx;
                self.ui.hover_dy = dy;
                self.redraw();
            }
        }

        // Hover-to-open & gentle leave-to-close
        if self.cfg.open_trigger == OpenTrigger::Hover {
            if self.mode == IslandMode::Collapsed || self.mode == IslandMode::Slim {
                if inside {
                    self.hover_open_ticks = self.hover_open_ticks.saturating_add(1);
                    if self.hover_open_ticks >= 4 {
                        self.hover_open_ticks = 0;
                        self.set_mode(IslandMode::Expanded, true);
                    }
                } else {
                    self.hover_open_ticks = 0;
                }
            } else if self.mode == IslandMode::Expanded {
                if !inside && !self.ui.ai_input.focused {
                    self.hover_leave_ticks = self.hover_leave_ticks.saturating_add(1);
                    if self.hover_leave_ticks >= 10 {
                        self.hover_leave_ticks = 0;
                        self.set_mode(IslandMode::Collapsed, true);
                    }
                } else {
                    self.hover_leave_ticks = 0;
                }
            }
        }
    }

    fn poll_presence(&mut self) {
        self.in_game = detect_active_game(self.own_pid);
        self.maximized_fg = is_foreground_maximized(self.own_pid);

        if !self.in_game {
            ensure_topmost(self.hwnd);
        }

        let sleeping = system_idle_ms() >= SLEEP_AFTER_MS;
        if sleeping != self.ui.is_sleeping {
            self.ui.is_sleeping = sleeping;
            if self.mode == IslandMode::Collapsed && self.cfg.idle_face == IdleFace::Eyes {
                self.redraw();
            }
        }

        if self.mode != IslandMode::Expanded {
            self.sync_idle_mode(true);
        } else if self.in_game && self.cfg.hide_in_games {
            self.set_mode(IslandMode::Hidden, true);
        }
    }

    fn poll_clock(&mut self) {
        let min = Local::now().minute();
        if min != self.last_minute {
            self.last_minute = min;
            if self.mode == IslandMode::Collapsed && self.cfg.idle_face == IdleFace::Tool {
                self.redraw();
            }
        }
    }

    fn step_blink(&mut self) {
        if self.mode != IslandMode::Collapsed
            || self.cfg.idle_face != IdleFace::Eyes
            || self.ui.is_sleeping
        {
            return;
        }
        self.ui.is_blinking = !self.ui.is_blinking;
        self.redraw();
        unsafe {
            let next_ms = if self.ui.is_blinking { 130 } else { 4200 };
            let _ = SetTimer(Some(self.hwnd), TIMER_BLINK, next_ms, None);
        }
    }

    fn sync_idle_mode(&mut self, animate: bool) {
        let next = decide_idle_mode(
            self.in_game,
            self.cfg.hide_in_games,
            self.maximized_fg,
            self.cfg.slim_on_maximize,
            self.cfg.oled_hide,
            self.cursor_near_top,
        );
        if next != self.mode {
            self.set_mode(next, animate);
        }
    }

    pub fn set_mode(&mut self, next: IslandMode, animate: bool) {
        self.mode = next;
        self.hover_open_ticks = 0;
        self.hover_leave_ticks = 0;
        if next == IslandMode::Expanded {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_REST);
                let _ = SetTimer(Some(self.hwnd), TIMER_CARET, 530, None);
            }
            set_activatable(self.hwnd, true);
        } else {
            self.ui.ai_input.focused = false;
            set_activatable(self.hwnd, false);
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_CARET);
                let _ = SetTimer(Some(self.hwnd), TIMER_REST, 15_000, None);
            }
        }
        let shape = target_shape(next, self.cfg.idle_face, self.cfg.clock_show_date, CANVAS_W);
        let _ = self
            .visual
            .set_shape(&self.device, shape, self.metrics.scale(), animate);
        self.redraw();
    }

    pub fn on_click(&mut self, x_px: f32, y_px: f32) {
        let scale = self.metrics.scale();
        let x = x_px / scale;
        let y = y_px / scale;
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(x, y))
            .map(|h| h.action);

        let Some(action) = hit else {
            if self.ui.ai_input.focused {
                self.ui.ai_input.focused = false;
                self.redraw();
            }
            return;
        };

        if action != Action::FocusAiInput && self.ui.ai_input.focused {
            self.ui.ai_input.focused = false;
        }
        self.handle_action(action);
    }

    fn handle_action(&mut self, action: Action) {
        match action {
            Action::OpenIsland => self.set_mode(IslandMode::Expanded, true),
            Action::CollapseIsland => self.set_mode(IslandMode::Collapsed, true),
            Action::SwitchTab(tab) => {
                self.ui.active_tab = tab;
                self.redraw();
            }
            Action::FocusAiInput => {
                self.ui.ai_input.focused = true;
                self.ui.caret_visible = true;
                unsafe {
                    let _ = SetForegroundWindow(self.hwnd);
                }
                self.redraw();
                update_ime_position(self.hwnd, self.caret_rect, self.metrics.scale());
            }
            Action::ToggleIdleFace => {
                let mut next = self.cfg.clone();
                next.idle_face = match next.idle_face {
                    IdleFace::Tool => IdleFace::Eyes,
                    IdleFace::Eyes => IdleFace::Tool,
                };
                self.apply_config(next);
            }
            Action::SetBackdrop(b) => {
                let mut next = self.cfg.clone();
                next.backdrop = b;
                self.apply_config(next);
            }
            Action::ToggleOledHide => {
                let mut next = self.cfg.clone();
                next.oled_hide = !next.oled_hide;
                self.apply_config(next);
            }
            Action::ToggleSlimOnMax => {
                let mut next = self.cfg.clone();
                next.slim_on_maximize = !next.slim_on_maximize;
                self.apply_config(next);
            }
            Action::OpenSettings => self.open_settings(),
            Action::ExportBackup => self.export_backup(),
            Action::OpenDataFolder => self.open_data_folder(),
            _ => {}
        }
    }

    pub fn on_wheel(&mut self, _delta: f32) {
        // Hooked up for scrollable lists in M2–M4.
    }

    pub fn on_key(&mut self, vk: u32) {
        if vk == VK_ESCAPE.0 as u32 {
            if self.ui.ai_input.focused {
                self.ui.ai_input.focused = false;
                self.redraw();
            } else if self.mode == IslandMode::Expanded {
                self.set_mode(IslandMode::Collapsed, true);
            }
            return;
        }
        if !self.ui.ai_input.focused {
            return;
        }
        let _ctrl = unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
        match vk {
            x if x == VK_BACK.0 as u32 => self.ui.ai_input.backspace(),
            x if x == VK_DELETE.0 as u32 => self.ui.ai_input.delete(),
            x if x == VK_LEFT.0 as u32 => self.ui.ai_input.move_left(),
            x if x == VK_RIGHT.0 as u32 => self.ui.ai_input.move_right(),
            x if x == VK_HOME.0 as u32 => self.ui.ai_input.home(),
            x if x == VK_END.0 as u32 => self.ui.ai_input.end(),
            _ => return,
        }
        self.ui.caret_visible = true;
        self.redraw();
    }

    pub fn on_char(&mut self, unit: u16) {
        if !self.ui.ai_input.focused {
            return;
        }
        // Join UTF-16 surrogate pairs for emoji input.
        if (0xD800..=0xDBFF).contains(&unit) {
            self.pending_surrogate = Some(unit);
            return;
        }
        let ch = if (0xDC00..=0xDFFF).contains(&unit) {
            if let Some(hi) = self.pending_surrogate.take() {
                char::decode_utf16([hi, unit]).next().and_then(|r| r.ok())
            } else {
                None
            }
        } else {
            self.pending_surrogate = None;
            char::from_u32(unit as u32)
        };
        if let Some(c) = ch {
            if c == '\r' || c == '\n' {
                self.ui.ai_input.clear();
            } else if !c.is_control() {
                self.ui.ai_input.insert_char(c);
            }
            self.ui.caret_visible = true;
            self.redraw();
            update_ime_position(self.hwnd, self.caret_rect, self.metrics.scale());
        }
    }

    pub fn on_ime_position(&self) {
        update_ime_position(self.hwnd, self.caret_rect, self.metrics.scale());
    }

    pub fn on_tray(&mut self, mouse_msg: u32) {
        match mouse_msg {
            WM_RBUTTONUP => {
                self._tray
                    .show_menu(&self.bus, self.cfg.language, self.mode == IslandMode::Expanded);
            }
            WM_LBUTTONDBLCLK => {
                let next = if self.mode == IslandMode::Expanded {
                    IslandMode::Collapsed
                } else {
                    IslandMode::Expanded
                };
                self.set_mode(next, true);
            }
            _ => {}
        }
    }

    pub fn on_display_change(&mut self) {
        self.metrics = primary_monitor_metrics();
        position_overlay_hwnd(self.hwnd, self.metrics);
        let _ = self
            .visual
            .recreate_surface(&self.device, self.metrics.scale());
        self.redraw();
    }

    pub fn drain_events(&mut self) {
        for ev in self.bus.drain() {
            match ev {
                AppEvent::Command(cmd) => self.handle_command(cmd),
                AppEvent::ThemeAccentUpdated { wallpaper, windows } => {
                    let next = match self.cfg.accent_mode {
                        AccentMode::Wallpaper => wallpaper.unwrap_or(windows),
                        AccentMode::Windows => windows,
                        AccentMode::Cyan => (56, 189, 248),
                    };
                    self.accent_rgb = next;
                    self.refresh_theme();
                }
                AppEvent::SettingsClosed => {
                    self.settings_win = None;
                }
            }
        }
    }

    fn handle_command(&mut self, cmd: AppCommand) {
        match cmd {
            AppCommand::OpenIsland(tab) => {
                if let Some(t) = tab {
                    self.ui.active_tab = t;
                }
                self.set_mode(IslandMode::Expanded, true);
            }
            AppCommand::CloseIsland => self.set_mode(IslandMode::Collapsed, true),
            AppCommand::ToggleIsland => {
                let next = if self.mode == IslandMode::Expanded {
                    IslandMode::Collapsed
                } else {
                    IslandMode::Expanded
                };
                self.set_mode(next, true);
            }
            AppCommand::SwitchTab(tab) => {
                self.ui.active_tab = tab;
                self.redraw();
            }
            AppCommand::ToggleIdleFace => self.handle_action(Action::ToggleIdleFace),
            AppCommand::OpenSettings => self.open_settings(),
            AppCommand::ApplyConfig(next) => self.apply_config(next),
            AppCommand::ExportBackup => self.export_backup(),
            AppCommand::OpenDataFolder => self.open_data_folder(),
            AppCommand::Quit => unsafe { PostQuitMessage(0) },
        }
    }

    fn apply_config(&mut self, next: Config) {
        let next = next.clamped();
        let autostart_changed = next.autostart != self.cfg.autostart;
        let accent_changed = next.accent_mode != self.cfg.accent_mode;
        self.cfg = next;
        let _ = self.cfg.save_to(&self.data_dir);
        if autostart_changed {
            config::sync_autostart(self.cfg.autostart);
        }
        if accent_changed {
            self.accent_rgb = resolve_accent(&self.cfg);
        }
        self.refresh_theme();
        let shape = target_shape(
            self.mode,
            self.cfg.idle_face,
            self.cfg.clock_show_date,
            CANVAS_W,
        );
        let _ = self
            .visual
            .set_shape(&self.device, shape, self.metrics.scale(), true);
        self.redraw();
        if let Some(sw) = &mut self.settings_win {
            sw.sync_config(&self.device, &self.cfg, &self.theme);
        }
    }

    fn refresh_theme(&mut self) {
        self.theme = Theme::resolve(&self.cfg, winver::blur_behind(), self.accent_rgb);
        let _ = self.visual.apply_theme(&self.device, &self.theme);
    }

    fn open_settings(&mut self) {
        if let Some(sw) = &self.settings_win {
            sw.bring_to_front();
            return;
        }
        if let Ok(sw) =
            SettingsWindow::open(&self.device, self.bus.clone(), self.cfg.clone(), &self.theme)
        {
            self.settings_win = Some(sw);
        }
    }

    fn export_backup(&mut self) {
        let out = self.data_dir.join("backup.json");
        if config::export_backup(&self.cfg, &out).is_ok() {
            if let Some(sw) = &mut self.settings_win {
                sw.mark_backup_ok(&self.device, &self.theme);
            }
        }
    }

    fn open_data_folder(&self) {
        let mut wide: Vec<u16> = self.data_dir.to_string_lossy().encode_utf16().collect();
        wide.push(0);
        unsafe {
            let _ = ShellExecuteW(
                Some(self.hwnd),
                w!("open"),
                PCWSTR(wide.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            );
        }
    }

    fn redraw(&mut self) {
        let shape = target_shape(
            self.mode,
            self.cfg.idle_face,
            self.cfg.clock_show_date,
            CANVAS_W,
        );
        let scale = self.metrics.scale();
        let dpi = scale * 96.0;
        let mut recorded_hits = Vec::new();
        let mut recorded_caret = None;

        let draw_res = self.device.draw_surface(&self.visual.surface, dpi, |dc, dw| {
            let mut p = Painter::new(dc, dw, scale);
            draw_island(&mut p, self.mode, shape, &self.cfg, &self.theme, &self.ui);
            let (h, c) = p.take_hits();
            recorded_hits = h;
            recorded_caret = c;
        });
        if let Err(err) = draw_res {
            if RenderDevice::is_device_lost(&err) {
                let _ = self.visual.recreate_surface(&self.device, scale);
            }
        }
        self.hits = recorded_hits;
        self.caret_rect = recorded_caret;
    }
}

fn resolve_accent(cfg: &Config) -> (u8, u8, u8) {
    match cfg.accent_mode {
        AccentMode::Cyan => (56, 189, 248),
        AccentMode::Windows => winver::windows_accent_rgb(),
        AccentMode::Wallpaper => {
            winver::wallpaper_accent_rgb().unwrap_or_else(winver::windows_accent_rgb)
        }
    }
}

// Keep `presence` module referenced cleanly on unit builds.
#[allow(dead_code)]
fn _check_rect() -> RectF {
    presence::RectF::new(0.0, 0.0, 0.0, 0.0)
}
