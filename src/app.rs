//! Single UI-thread application controller coordinating state, timers, sensors, M2 services, and rendering.

use chrono::{Local, Timelike};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN,
    VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RIGHT, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, KillTimer, PostQuitMessage, SetForegroundWindow, SetTimer,
    ShowWindow, SW_HIDE, SW_RESTORE, SW_SHOWNOACTIVATE, SW_SHOWNORMAL, WM_LBUTTONDBLCLK,
    WM_RBUTTONUP,
};
use windows_core::{w, PCWSTR};

use crate::ai::{
    append_memory_entry, clear_chat_history, compose_chat_system_prompt, detect_ollama_async,
    ensure_default_prompts, extract_code_block_by_index, key_url_for, list_skills,
    load_chat_history, parse_slash_command, preset_by_id, prompts_dir, save_chat_history,
    stream_chat_turn, test_connection, ChatMessage, SlashCommand,
};
use crate::anim::Spring;
use crate::config::{
    self, AccentMode, AiConfig, AiProvider, Config, IdleFace, MotionProfile, OpenTrigger, Rgba,
    Theme,
};
use crate::controls::{ControlsAction, ControlsService, ControlsSnapshot};
use crate::events::{AppCommand, AppEvent, EventBus};
use crate::i18n;
use crate::memory::media::{
    decode_image_file, read_clipboard_text, write_image_to_clipboard, write_text_to_clipboard,
};
use crate::memory::ocr;
use crate::memory::{
    start_clipboard_watcher, start_screenshot_folder_watcher, BgraImage, MemoryDb, MemoryFilter,
    MemoryItem, SelfCopyGuard,
};
use crate::music::smtc::now_epoch_ms;
use crate::music::{
    active_lyric_index, fetch_lrclib_async, start_rhythm_worker, LyricLine, MusicAction,
    MusicController, MusicSnapshot,
};
use crate::notifications::{
    activate_notification_target, play_notification_chime, start_notification_watcher,
    NotificationItem, NotificationsState,
};
use crate::osd::{start_osd_watcher, OsdKind};
use crate::panels::{
    draw_island, group_notifications_by_app, memory_filter_pill_canvas_rect,
    settings_sub_pill_canvas_rect, shelf_mode_pill_canvas_rect, tab_pill_canvas_rect,
    AudioPickerKind, IslandRenderData, IslandUiState, SettingsAiField, SettingsTab, SlashCandidate,
    UpdateUiState,
};
use crate::updater::{
    check_for_update_async, download_installer_async, is_trusted_installer_url, UpdateCheckOutcome,
    RELEASES_PAGE_URL,
};
use crate::pilot::capture::encode_jpeg_b64;
use crate::pilot::{active_external_window, parse_pilot_request, PilotController, PilotStatus};
use crate::presence::{
    decide_idle_mode, detect_active_game, is_foreground_maximized, notif_banner_shape,
    primary_monitor_metrics, system_idle_ms, target_shape, IslandMode, MonitorMetrics, RectF,
    CANVAS_H, CANVAS_W,
};
use crate::render::{ContentTransition, IslandVisual, RenderDevice};
use crate::shelf::dragout::start_file_drag_out;
use crate::shelf::drop::{register_drop_target, revoke_drop_target};
use crate::shelf::ShelfStore;
use crate::timer::{play_timer_chime, FocusTimer, TimerKind};
use crate::tools::hotkeys::{
    register_hotkeys, unregister_hotkeys, HK_QUICK_SEARCH, HK_REGION_SNIP, HK_TOGGLE_ISLAND,
};
use crate::tools::pin;
use crate::tools::quicklook::{self, QuickLookHook, QuickLookWindow};
use crate::tools::search::{AppIndex, QuickSearchWindow};
use crate::tools::snip;
use crate::ui::{Action, HitRegion, Painter, PanelId};
use crate::vitals::{fetch_weather_async, SystemVitals, VitalsSampler, WeatherSnapshot};
use crate::window::overlay::{
    ensure_topmost, position_overlay_hwnd, run_modal, set_activatable, set_click_through,
};
use crate::window::tray::TrayIcon;
use crate::window::update_ime_position;
use crate::winver;

const TIMER_CURSOR: usize = 1;
const TIMER_PRESENCE: usize = 2;
const TIMER_CLOCK: usize = 3;
const TIMER_REST: usize = 4;
const TIMER_BLINK: usize = 5;
const TIMER_CARET: usize = 6;
const TIMER_OSD: usize = 7;
const TIMER_LYRICS: usize = 8;
const TIMER_AMBIENT: usize = 9;
const TIMER_UI_ANIM: usize = 10;

const SLEEP_AFTER_MS: u32 = 10 * 60 * 1000;
const OSD_DURATION_MS: u32 = 1800;

#[derive(Clone, Copy, Debug)]
enum ActiveSlider {
    MusicSeek,
    MasterVol,
    Brightness,
    AppVol(u32),
    SettingsOpacity,
}

enum AiAttachment {
    Text { label: String, content: String },
    Image { label: String, path: PathBuf },
    File { label: String, path: PathBuf },
}

impl AiAttachment {
    fn label(&self) -> &str {
        match self {
            Self::Text { label, .. } | Self::Image { label, .. } | Self::File { label, .. } => label,
        }
    }
}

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

    // M2 services
    music_ctrl: MusicController,
    music: MusicSnapshot,
    album_color: Option<Rgba>,
    lyrics_key: String,
    lyrics: Vec<LyricLine>,
    lyrics_loading: bool,
    lyrics_timer_on: bool,
    rhythm_active: Arc<AtomicBool>,
    workers_stop: Arc<AtomicBool>,

    controls_svc: ControlsService,
    controls: ControlsSnapshot,
    osd_enabled: Arc<AtomicBool>,

    // Live Windows Toast Notifications
    notifications: Vec<NotificationItem>,
    notif_icons: HashMap<String, Option<BgraImage>>,
    notif_state: NotificationsState,
    notif_refresh_flag: Arc<AtomicBool>,
    notif_unread_count: usize,
    notif_last_read_id: i64,

    shelf: ShelfStore,
    pending_drag_out: Option<(Vec<PathBuf>, f32, f32)>,
    active_slider: Option<ActiveSlider>,

    // M3 services
    memory_db: Arc<MemoryDb>,
    self_copy_guard: Arc<SelfCopyGuard>,
    memory_items: Vec<MemoryItem>,
    memory_filter: MemoryFilter,
    memory_thumbs: HashMap<i64, BgraImage>,
    app_index: AppIndex,
    quick_search: Option<QuickSearchWindow>,
    quick_search_closed_at: Option<Instant>,
    quicklook_hook: QuickLookHook,
    quicklook: Option<QuickLookWindow>,

    // M4 AI & App Pilot
    ai_messages: Vec<ChatMessage>,
    ai_stream_id: u64,
    ai_streaming: bool,
    ai_cancel: Arc<AtomicBool>,
    ai_attachment: Option<AiAttachment>,
    ai_slash_dismissed: bool,
    ollama_models: Vec<String>,
    ollama_probed: bool,
    ollama_detect_manual: bool,
    pilot_ctrl: PilotController,
    pilot_status: PilotStatus,

    // Live Activities Focus Timer
    timer: FocusTimer,

    // Ambient D2D timer (60Hz rolling lyrics / 30Hz equalizer / 12Hz sleep or watch / 0 idle)
    ambient_timer_on: bool,
    ambient_interval_ms: u32,
    last_ambient_tick: Instant,
    // On-demand 16ms UI spring animation timer (only while Settings springs are moving)
    ui_anim_timer_on: bool,
    last_ui_anim_tick: Instant,
    snip_active: bool,
    blink_tick: u32,

    // Collapsed Tool Pill vitals & weather
    vitals_sampler: VitalsSampler,
    vitals: SystemVitals,
    weather: Option<WeatherSnapshot>,
    weather_loading: bool,
    last_second: u32,
    last_wheel_cycle: Instant,

    mode: IslandMode,
    ui: IslandUiState,
    hits: Vec<HitRegion>,
    caret_rect: Option<RectF>,
    pending_surrogate: Option<u16>,

    own_pid: u32,
    in_game: bool,
    maximized_fg: bool,
    cursor_near_top: bool,
    hover_open_ticks: u8,
    hover_leave_ticks: u8,
}

impl App {
    pub fn new(hwnd: HWND, bus: EventBus) -> windows_core::Result<Self> {
        let data_dir = config::data_dir();
        let cfg = Config::load_from(&data_dir);
        let motion = cfg.motion;
        let _ = motion;
        let accent_rgb = resolve_accent(&cfg);
        let theme = Theme::resolve(&cfg, winver::blur_behind(), accent_rgb);
        let metrics = primary_monitor_metrics();
        let device = RenderDevice::new()?;
        let mode = IslandMode::Collapsed;
        let shape = target_shape(
            mode,
            cfg.idle_face,
            cfg.clock_show_date,
            cfg.clock_show_seconds,
            cfg.pill_widget,
            false,
            false,
            PanelId::Home,
            None,
            false,
            false,
            0,
            0,
            cfg.island_size,
            CANVAS_W,
        );
        let mut visual = IslandVisual::attach(
            &device,
            hwnd,
            CANVAS_W,
            CANVAS_H,
            metrics.scale(),
            shape,
            &theme,
        )?;
        visual.set_island_size(cfg.island_size, metrics.scale());
        visual.set_eyes_visible(&device, cfg.idle_face == IdleFace::Eyes, MotionProfile::Reduced, false);
        let tray = TrayIcon::add(hwnd);
        let _ = register_drop_target(hwnd, bus.clone());

        // Apply reversible Windows native toast takeover (silences duplicate bottom-right popups).
        crate::controls::dnd::set_native_toast_suppression(cfg.notif_takeover);

        let workers_stop = Arc::new(AtomicBool::new(false));
        let rhythm_active = Arc::new(AtomicBool::new(false));
        let osd_enabled = Arc::new(AtomicBool::new(cfg.osd_popups));

        let music_ctrl = MusicController::start(bus.clone());
        let controls_svc = ControlsService::start(bus.clone());
        controls_svc.send(ControlsAction::Refresh);
        start_rhythm_worker(bus.clone(), rhythm_active.clone(), workers_stop.clone());
        start_osd_watcher(bus.clone(), osd_enabled.clone(), workers_stop.clone());

        let app_index = AppIndex::default();
        app_index.build_async();
        let own_pid = std::process::id();

        let notif_state = NotificationsState::load(&data_dir);
        let notif_refresh_flag = Arc::new(AtomicBool::new(false));
        start_notification_watcher(
            bus.clone(),
            notif_refresh_flag.clone(),
            workers_stop.clone(),
            app_index.clone(),
            own_pid,
        );

        let shelf = ShelfStore::load(&data_dir);
        ensure_default_prompts(&data_dir);
        let memory_db = Arc::new(
            MemoryDb::open_at(&data_dir)
                .expect("failed to initialize SQLite memory database"),
        );
        let self_copy_guard = Arc::new(SelfCopyGuard::default());
        start_clipboard_watcher(
            memory_db.clone(),
            self_copy_guard.clone(),
            bus.clone(),
            workers_stop.clone(),
        );
        start_screenshot_folder_watcher(memory_db.clone(), bus.clone(), workers_stop.clone());

        register_hotkeys(hwnd, cfg.quick_search_enabled);
        let quicklook_hook = QuickLookHook::start(bus.clone(), cfg.quicklook_enabled);
        let memory_items = memory_db
            .list_memories(None, MemoryFilter::All, 50)
            .unwrap_or_default();
        let ai_messages = load_chat_history(&data_dir);
        let mut vitals_sampler = VitalsSampler::new();
        let vitals = vitals_sampler.sample();
        let now = Local::now();

        let app = Self {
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
            music_ctrl,
            music: MusicSnapshot::default(),
            album_color: None,
            lyrics_key: String::new(),
            lyrics: Vec::new(),
            lyrics_loading: false,
            lyrics_timer_on: false,
            rhythm_active,
            workers_stop,
            controls_svc,
            controls: ControlsSnapshot::default(),
            osd_enabled,
            notifications: Vec::new(),
            notif_icons: HashMap::new(),
            notif_state,
            notif_refresh_flag,
            notif_unread_count: 0,
            notif_last_read_id: 0,
            shelf,
            pending_drag_out: None,
            active_slider: None,
            memory_db,
            self_copy_guard,
            memory_items,
            memory_filter: MemoryFilter::All,
            memory_thumbs: HashMap::new(),
            app_index,
            quick_search: None,
            quick_search_closed_at: None,
            quicklook_hook,
            quicklook: None,
            ai_messages,
            ai_stream_id: 0,
            ai_streaming: false,
            ai_cancel: Arc::new(AtomicBool::new(false)),
            ai_attachment: None,
            ai_slash_dismissed: false,
            ollama_models: Vec::new(),
            ollama_probed: false,
            ollama_detect_manual: false,
            pilot_ctrl: PilotController::default(),
            pilot_status: PilotStatus::Idle,
            timer: FocusTimer::default(),
            ambient_timer_on: false,
            ambient_interval_ms: 0,
            last_ambient_tick: Instant::now(),
            ui_anim_timer_on: false,
            last_ui_anim_tick: Instant::now(),
            snip_active: false,
            blink_tick: 0,
            vitals_sampler,
            vitals,
            weather: None,
            weather_loading: false,
            last_second: now.second(),
            last_wheel_cycle: Instant::now() - std::time::Duration::from_secs(1),
            mode,
            ui: IslandUiState::default(),
            hits: Vec::new(),
            caret_rect: None,
            pending_surrogate: None,
            own_pid,
            in_game: false,
            maximized_fg: false,
            cursor_near_top: false,
            hover_open_ticks: 0,
            hover_leave_ticks: 0,
        };

        let mut app = app;
        if app.cfg.pill_widget == config::PillWidget::Weather {
            app.ensure_weather_fresh(true);
        }
        app.refresh_memory_thumbs();
        app.redraw();
        unsafe {
            let _ = SetTimer(Some(hwnd), TIMER_CURSOR, 33, None);
            let _ = SetTimer(Some(hwnd), TIMER_PRESENCE, 1000, None);
            let _ = SetTimer(Some(hwnd), TIMER_CLOCK, 1000, None);
            let _ = SetTimer(Some(hwnd), TIMER_BLINK, 3800, None);
        }
        Ok(app)
    }

    fn has_live_media_pill(&self) -> bool {
        if !self.music.playing || !self.music.has_track() {
            return false;
        }
        match self.cfg.idle_face {
            IdleFace::Tool => self.cfg.closed_lyrics,
            IdleFace::Eyes => self.cfg.music_rhythm && !self.ui.is_sleeping,
        }
    }

    fn home_audio_picker_rows(&self) -> usize {
        match self.ui.controls_anim.audio_picker {
            Some(AudioPickerKind::Output) => self.controls.output_devices.len().clamp(1, 5),
            Some(AudioPickerKind::Input) => self.controls.input_devices.len().clamp(1, 5),
            None => 0,
        }
    }

    fn current_shape(&self) -> crate::presence::IslandShape {
        if self.mode == IslandMode::Osd
            && matches!(self.ui.active_osd, Some(OsdKind::Notification { .. }))
        {
            return notif_banner_shape(self.cfg.island_size, CANVAS_W);
        }
        target_shape(
            self.mode,
            self.cfg.idle_face,
            self.cfg.clock_show_date,
            self.cfg.clock_show_seconds,
            self.cfg.pill_widget,
            self.has_live_media_pill(),
            self.timer.is_live(),
            self.ui.active_tab,
            if self.ui.settings.open {
                Some(self.ui.settings.tab)
            } else {
                None
            },
            self.music.has_track(),
            self.ui.controls_anim.lyrics_stage_open && self.music.has_track(),
            self.controls.apps.len().min(3),
            self.home_audio_picker_rows(),
            self.cfg.island_size,
            CANVAS_W,
        )
    }

    fn any_text_field_focused(&self) -> bool {
        self.ui.ai_input.focused
            || self.ui.memory_search.focused
            || (self.ui.settings.open
                && (self.ui.settings.focused_ai.is_some()
                    || self.ui.settings.focused_weather_city))
    }

    fn ensure_weather_fresh(&mut self, force: bool) {
        if self.weather_loading {
            return;
        }
        let stale = match &self.weather {
            None => true,
            Some(w) => crate::vitals::now_epoch_ms().saturating_sub(w.fetched_at_ms) >= 30 * 60 * 1000,
        };
        if force || stale {
            self.weather_loading = true;
            fetch_weather_async(self.cfg.weather_city.clone(), self.bus.clone());
        }
    }

    fn sync_lyric_rolls(&mut self) -> bool {
        let mut changed = false;
        if self.music.has_track() {
            let pos_ms = self.music.interpolated_pos_ms(now_epoch_ms());
            let active_idx = active_lyric_index(&self.lyrics, pos_ms);
            let active = active_idx
                .and_then(|i| self.lyrics.get(i))
                .map(|l| l.text.as_str());
            let line_dur_s = active_idx
                .and_then(|idx| {
                    let cur = self.lyrics.get(idx)?;
                    let next = self.lyrics.get(idx + 1)?;
                    Some((next.time_ms.saturating_sub(cur.time_ms)) as f32 / 1000.0)
                })
                .unwrap_or(5.5)
                .clamp(2.2, 12.0);

            let pill_txt = active.unwrap_or(self.music.title.as_str());
            if self
                .ui
                .pill_lyric_roll
                .sync_with_duration(pill_txt, line_dur_s)
            {
                changed = true;
            }

            let s = i18n::strings(self.cfg.language);
            let artist = if self.music.artist.trim().is_empty() {
                s.music_unknown_artist
            } else {
                self.music.artist.trim()
            };
            let intro_buf;
            let home_txt = if self.cfg.synced_lyrics {
                if let Some(line) = active {
                    line
                } else if !self.lyrics.is_empty() {
                    intro_buf = format!("♪ {artist}");
                    intro_buf.as_str()
                } else if self.lyrics_loading {
                    s.music_lyrics_loading
                } else {
                    artist
                }
            } else {
                artist
            };
            if self
                .ui
                .home_lyric_roll
                .sync_with_duration(home_txt, line_dur_s)
            {
                changed = true;
            }
        } else {
            self.ui.pill_lyric_roll.sync("");
            self.ui.home_lyric_roll.sync("");
        }
        changed
    }

    fn sync_rhythm_flag(&self) {
        let on = self.cfg.music_rhythm
            && self.music.playing
            && !self.ui.is_sleeping
            && !self.in_game
            && (self.mode == IslandMode::Collapsed
                || (self.mode == IslandMode::Expanded
                    && !self.ui.settings.open
                    && self.ui.active_tab == PanelId::Home));
        self.rhythm_active.store(on, Ordering::Release);
    }

    fn sync_lyrics_timer(&mut self) {
        let want = self.music.playing && self.music.has_track() && (self.mode == IslandMode::Expanded || self.cfg.closed_lyrics);
        if want && !self.lyrics_timer_on {
            self.lyrics_timer_on = true;
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_LYRICS, 250, None);
            }
        } else if !want && self.lyrics_timer_on {
            self.lyrics_timer_on = false;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_LYRICS);
            }
        }
    }

    fn sync_ambient_timer(&mut self) {
        let eq_visible = self.music.playing
            && self.music.has_track()
            && ((self.mode == IslandMode::Collapsed
                && ((self.cfg.idle_face == IdleFace::Tool && self.cfg.closed_lyrics)
                    || (self.cfg.idle_face == IdleFace::Eyes
                        && self.cfg.music_rhythm
                        && !self.ui.is_sleeping)))
                || (self.mode == IslandMode::Expanded
                    && !self.ui.settings.open
                    && self.ui.active_tab == PanelId::Home));
        let sleep_visible = self.mode == IslandMode::Collapsed
            && self.cfg.idle_face == IdleFace::Eyes
            && self.ui.is_sleeping;
        let watch_visible = self.mode == IslandMode::Collapsed
            && self.cfg.idle_face == IdleFace::Tool
            && self.pilot_status.is_watching();
        let rolling = ((self.ui.pill_lyric_roll.is_animating()
            || self.ui.pill_lyric_roll.marquee_active)
            && self.mode == IslandMode::Collapsed
            && self.cfg.idle_face == IdleFace::Tool
            && self.cfg.closed_lyrics)
            || ((self.ui.home_lyric_roll.is_animating()
                || (self.ui.home_lyric_roll.marquee_active
                    && self.ui.controls_anim.lyrics_stage_open))
                && self.mode == IslandMode::Expanded
                && !self.ui.settings.open
                && self.ui.active_tab == PanelId::Home);
        let timer_alert = self.mode == IslandMode::TimerBar && self.timer.is_finished();
        let desired_ms = if rolling {
            16
        } else if eq_visible || timer_alert {
            33
        } else if sleep_visible || watch_visible {
            85
        } else {
            0
        };
        if desired_ms > 0 && (!self.ambient_timer_on || self.ambient_interval_ms != desired_ms) {
            self.ambient_timer_on = true;
            self.ambient_interval_ms = desired_ms;
            self.last_ambient_tick = Instant::now();
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_AMBIENT, desired_ms, None);
            }
        } else if desired_ms == 0 && self.ambient_timer_on {
            self.ambient_timer_on = false;
            self.ambient_interval_ms = 0;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_AMBIENT);
            }
        }
    }

    fn step_ambient(&mut self) {
        let now = Instant::now();
        let dt = now
            .duration_since(self.last_ambient_tick)
            .as_secs_f32()
            .clamp(0.008, 0.25);
        self.last_ambient_tick = now;
        self.ui.ambient_phase += dt;
        if self.ui.ambient_phase > 1000.0 {
            self.ui.ambient_phase -= 1000.0;
        }
        self.sync_lyric_rolls();
        self.ui.pill_lyric_roll.step(dt);
        self.ui.home_lyric_roll.step(dt);
        if self.mode == IslandMode::Collapsed
            && self.cfg.idle_face == IdleFace::Eyes
            && !self.ui.is_sleeping
            && self.cfg.music_rhythm
            && self.music.playing
            && self.music.has_track()
        {
            self.visual.animate_eyes_rhythm(
                &self.device,
                self.ui.rhythm_level,
                self.ui.ambient_phase,
                true,
                self.cfg.motion,
            );
        }
        self.redraw();
        self.sync_ambient_timer();
    }

    fn sync_panel_anim_targets(&mut self, snap_all: bool) {
        let reduced = self.cfg.motion == MotionProfile::Reduced;
        self.ui.controls_anim.sync_targets(
            &self.controls,
            matches!(self.active_slider, Some(ActiveSlider::MasterVol)),
            matches!(self.active_slider, Some(ActiveSlider::Brightness)),
            snap_all || reduced,
        );
        self.ui
            .ai_pilot_spring
            .set_target((self.ui.ai_pilot_mode || self.pilot_status.is_watching()) as u8 as f32);
        self.ui
            .ai_web_spring
            .set_target(self.cfg.ai.web_search as u8 as f32);
        if snap_all || !self.ui.ai_anim_initialized || reduced {
            self.ui.ai_pilot_spring.snap();
            self.ui.ai_web_spring.snap();
            self.ui.ai_anim_initialized = true;
        }
    }

    fn sync_ui_anim_timer(&mut self) {
        let want = self.mode == IslandMode::Expanded
            && self.ui.is_panel_animating(self.ui.active_tab);
        if want && !self.ui_anim_timer_on {
            self.ui_anim_timer_on = true;
            self.last_ui_anim_tick = Instant::now();
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_UI_ANIM, 10, None);
            }
        } else if !want && self.ui_anim_timer_on {
            self.ui_anim_timer_on = false;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_UI_ANIM);
            }
        }
    }

    fn sync_sub_pill(&mut self, animate: bool) {
        let shape = self.current_shape();
        let scale = self.metrics.scale();
        if self.mode == IslandMode::Expanded && self.ui.settings.open {
            let r = settings_sub_pill_canvas_rect(shape, self.ui.settings.tab);
            let _ = self
                .visual
                .set_sub_pill(&self.device, true, r, scale, self.cfg.motion, animate);
        } else if self.mode == IslandMode::Expanded && self.ui.active_tab == PanelId::Shelf {
            let r = shelf_mode_pill_canvas_rect(shape, self.cfg.shelf_move_mode);
            let _ = self
                .visual
                .set_sub_pill(&self.device, true, r, scale, self.cfg.motion, animate);
        } else if self.mode == IslandMode::Expanded && self.ui.active_tab == PanelId::Memory {
            let r = memory_filter_pill_canvas_rect(shape, self.memory_filter, self.cfg.language);
            let _ = self
                .visual
                .set_sub_pill(&self.device, true, r, scale, self.cfg.motion, animate);
        } else {
            let _ = self.visual.set_sub_pill(
                &self.device,
                false,
                RectF::default(),
                scale,
                self.cfg.motion,
                false,
            );
        }
    }

    fn step_ui_anim(&mut self) {
        let now = Instant::now();
        let dt = now
            .duration_since(self.last_ui_anim_tick)
            .as_secs_f32()
            .clamp(0.001, 0.033);
        self.last_ui_anim_tick = now;
        self.ui
            .step_panel_animations(self.ui.active_tab, dt, self.cfg.motion);
        self.redraw();
        self.sync_ui_anim_timer();
    }

    fn active_tab_index(&self) -> usize {
        PanelId::ALL
            .iter()
            .position(|t| *t == self.ui.active_tab)
            .unwrap_or(0)
    }

    fn sync_eyes_visibility(&mut self) {
        self.sync_eyes_visibility_ex(false);
    }

    fn sync_eyes_visibility_ex(&mut self, delayed_enter: bool) {
        let show = self.mode == IslandMode::Collapsed
            && self.cfg.idle_face == IdleFace::Eyes
            && !self.ui.is_sleeping
            && !self.timer.is_live();
        self.visual
            .set_eyes_visible(&self.device, show, self.cfg.motion, delayed_enter);
    }

    pub fn on_timer(&mut self, id: usize) {
        match id {
            TIMER_AMBIENT => self.step_ambient(),
            TIMER_UI_ANIM => self.step_ui_anim(),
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
                if self.mode == IslandMode::Expanded && self.any_text_field_focused() {
                    self.ui.caret_visible = !self.ui.caret_visible;
                    self.redraw();
                }
            }
            TIMER_OSD => {
                if self.ui.osd_hovered
                    && matches!(self.ui.active_osd, Some(OsdKind::Notification { .. }))
                {
                    unsafe {
                        let _ = SetTimer(Some(self.hwnd), TIMER_OSD, 600, None);
                    }
                    return;
                }
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_OSD);
                }
                self.ui.active_osd = None;
                self.ui.osd_hovered = false;
                if self.mode == IslandMode::Osd {
                    self.sync_idle_mode(true);
                }
            }
            TIMER_LYRICS => {
                let rolled = self.sync_lyric_rolls();
                if rolled {
                    self.sync_ambient_timer();
                }
                if rolled
                    || (self.mode == IslandMode::Expanded
                        && !self.ui.settings.open
                        && self.ui.active_tab == PanelId::Home)
                    || (self.mode == IslandMode::Collapsed
                        && self.cfg.idle_face == IdleFace::Tool
                        && self.has_live_media_pill())
                {
                    self.redraw();
                }
            }
            _ => {}
        }
    }

    fn overlay_blocking_island(&self) -> bool {
        self.snip_active
    }

    fn poll_cursor(&mut self) {
        if self.overlay_blocking_island() {
            return;
        }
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
            && lx >= (CANVAS_W * 0.5 - 196.0)
            && lx <= (CANVAS_W * 0.5 + 196.0);

        let shape = self.current_shape();
        let hit_rect = match self.mode {
            IslandMode::Slim => RectF::new(shape.rect.x - 16.0, 0.0, shape.rect.w + 32.0, 22.0),
            IslandMode::Hidden => RectF::new(shape.rect.x - 16.0, 0.0, shape.rect.w + 32.0, 10.0),
            _ => shape.rect,
        };
        let inside = hit_rect.contains(lx, ly) && !self.in_game;
        let click_through = !inside && self.active_slider.is_none();
        set_click_through(self.hwnd, click_through);

        if near_top != self.cursor_near_top {
            self.cursor_near_top = near_top;
            if !matches!(
                self.mode,
                IslandMode::Expanded | IslandMode::Osd | IslandMode::TimerBar
            ) {
                self.sync_idle_mode(true);
            }
        }

        let prev_hover = self.ui.is_hovered;
        self.ui.is_hovered = inside;

        if self.mode == IslandMode::Osd {
            if self.ui.osd_hovered != inside {
                self.ui.osd_hovered = inside;
                if !inside {
                    self.ui.hovered_action = None;
                }
                self.redraw();
            }
        } else if self.ui.osd_hovered {
            self.ui.osd_hovered = false;
        }

        if self.mode == IslandMode::Collapsed
            && self.cfg.idle_face == IdleFace::Tool
            && !self.has_live_media_pill()
        {
            let moved = inside && (lx - self.ui.hover_x).abs() > 6.0;
            if inside {
                self.ui.hover_x = lx;
            }
            if prev_hover != inside || moved {
                self.redraw();
            }
        }

        if self.mode == IslandMode::Expanded
            && !inside
            && (self.ui.hovered_action.is_some()
                || self.ui.hovered_memory_id.is_some()
                || self.ui.hovered_shelf_idx.is_some())
        {
            self.ui.hovered_action = None;
            self.ui.hovered_memory_id = None;
            self.ui.hovered_shelf_idx = None;
            self.redraw();
        }

        if self.mode == IslandMode::Collapsed
            && self.cfg.idle_face == IdleFace::Eyes
            && !self.ui.is_sleeping
        {
            let cx = shape.rect.x + shape.rect.w * 0.5;
            let cy = shape.rect.y + shape.rect.h * 0.5;
            let dx = ((lx - cx) / 220.0).clamp(-1.0, 1.0);
            let dy = ((ly - cy) / 140.0).clamp(-1.0, 1.0);
            if (dx - self.ui.hover_dx).abs() > 0.035
                || (dy - self.ui.hover_dy).abs() > 0.035
                || prev_hover != inside
            {
                self.ui.hover_dx = dx;
                self.ui.hover_dy = dy;
                self.visual
                    .animate_eyes_look(&self.device, dx, dy, inside, scale, self.cfg.motion);
            }
        }

        if self.cfg.open_trigger == OpenTrigger::Hover && self.active_slider.is_none() {
            let allow_hover_open = matches!(self.mode, IslandMode::Collapsed | IslandMode::Slim)
                || (self.mode == IslandMode::Osd
                    && !matches!(self.ui.active_osd, Some(OsdKind::Notification { .. })));
            if allow_hover_open {
                if inside {
                    self.hover_open_ticks = self.hover_open_ticks.saturating_add(1);
                    if self.hover_open_ticks >= 5 {
                        self.hover_open_ticks = 0;
                        self.set_mode(IslandMode::Expanded, true);
                    }
                } else {
                    self.hover_open_ticks = 0;
                }
            } else if self.mode == IslandMode::Expanded {
                if !inside && !self.any_text_field_focused() {
                    self.hover_leave_ticks = self.hover_leave_ticks.saturating_add(1);
                    if self.hover_leave_ticks >= 14 {
                        self.hover_leave_ticks = 0;
                        self.collapse_to_idle(true);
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
        if self.snip_active {
            if !snip::is_snip_active() {
                self.on_snip_finished();
            } else {
                return;
            }
        }

        if !self.in_game {
            ensure_topmost(self.hwnd);
        }

        let sleeping = system_idle_ms() >= SLEEP_AFTER_MS;
        if sleeping != self.ui.is_sleeping {
            self.ui.is_sleeping = sleeping;
            self.sync_rhythm_flag();
            self.sync_eyes_visibility();
            self.sync_ambient_timer();
            if self.mode == IslandMode::Collapsed && self.cfg.idle_face == IdleFace::Eyes {
                self.redraw();
            }
        }

        if self.mode != IslandMode::Expanded
            && self.mode != IslandMode::Osd
            && self.mode != IslandMode::TimerBar
        {
            self.sync_idle_mode(true);
        } else if self.in_game && self.cfg.hide_in_games {
            self.set_mode(IslandMode::Hidden, true);
        }
    }

    fn poll_clock(&mut self) {
        let (timer_sec, timer_done) = self.timer.tick(Instant::now());
        if timer_done {
            play_timer_chime();
            self.set_mode(IslandMode::TimerBar, true);
            self.sync_ambient_timer();
            return;
        }
        let sec = Local::now().second();
        let clock_sec = sec != self.last_second;
        if clock_sec {
            self.last_second = sec;
        }
        if timer_sec && matches!(self.mode, IslandMode::Collapsed | IslandMode::TimerBar) {
            self.redraw();
        } else if clock_sec
            && self.mode == IslandMode::Collapsed
            && self.cfg.idle_face == IdleFace::Tool
            && !self.has_live_media_pill()
            && !self.timer.is_live()
        {
            if sec % 2 == 0
                && matches!(
                    self.cfg.pill_widget,
                    config::PillWidget::System
                        | config::PillWidget::Network
                        | config::PillWidget::Battery
                )
            {
                self.vitals = self.vitals_sampler.sample();
            }
            if self.cfg.pill_widget == config::PillWidget::Weather {
                self.ensure_weather_fresh(false);
            }
            self.redraw();
        }
    }

    fn step_blink(&mut self) {
        if self.mode != IslandMode::Collapsed
            || self.cfg.idle_face != IdleFace::Eyes
            || self.ui.is_sleeping
        {
            return;
        }
        self.visual.animate_eyes_blink(&self.device, self.cfg.motion);
        self.blink_tick = self.blink_tick.wrapping_add(731);
        let next_ms = 3200 + (self.blink_tick % 2400);
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_BLINK, next_ms, None);
        }
    }

    fn idle_mode_target(&mut self) -> IslandMode {
        self.maximized_fg = is_foreground_maximized(self.own_pid);
        decide_idle_mode(
            self.in_game,
            self.cfg.hide_in_games,
            self.maximized_fg && !self.timer.is_live(),
            self.cfg.slim_on_maximize,
            self.cfg.oled_hide,
            self.cursor_near_top,
        )
    }

    fn collapse_to_idle(&mut self, animate: bool) {
        let next = self.idle_mode_target();
        self.set_mode(next, animate);
    }

    fn sync_idle_mode(&mut self, animate: bool) {
        let next = decide_idle_mode(
            self.in_game,
            self.cfg.hide_in_games,
            self.maximized_fg && !self.timer.is_live(),
            self.cfg.slim_on_maximize,
            self.cfg.oled_hide,
            self.cursor_near_top,
        );
        if next != self.mode {
            self.set_mode(next, animate);
        }
    }

    pub fn set_mode(&mut self, next: IslandMode, animate: bool) {
        let prev_mode = self.mode;
        self.mode = next;
        self.ui.hovered_action = None;
        self.hover_open_ticks = 0;
        self.hover_leave_ticks = 0;
        if self.active_slider.is_some() {
            let _ = unsafe { ReleaseCapture() };
        }
        self.active_slider = None;
        self.pending_drag_out = None;
        if next == IslandMode::Expanded {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_REST);
                let _ = KillTimer(Some(self.hwnd), TIMER_OSD);
                let _ = SetTimer(Some(self.hwnd), TIMER_CARET, 530, None);
            }
            self.ui.active_osd = None;
            set_activatable(self.hwnd, true);
            if !self.ui.settings.open && self.ui.active_tab == PanelId::Home {
                self.controls_svc.send(ControlsAction::Refresh);
            } else if !self.ui.settings.open
                && self.ui.active_tab == PanelId::Ai
                && !self.cfg.ai.is_ready()
            {
                self.maybe_probe_ollama(false);
            }
        } else {
            self.ui.ai_input.focused = false;
            self.ui.memory_search.focused = false;
            self.ui.settings.open = false;
            self.ui.settings.focused_ai = None;
            self.ui.controls_anim.set_audio_picker(None, true);
            self.ui.controls_anim.set_lyrics_stage(false, true);
            set_activatable(self.hwnd, false);
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_CARET);
                let _ = SetTimer(Some(self.hwnd), TIMER_REST, 15_000, None);
            }
        }
        self.sync_rhythm_flag();
        if !self.music.playing || !self.cfg.music_rhythm {
            self.ui.rhythm_level = 0.0;
            self.visual
                .animate_eyes_rhythm(&self.device, 0.0, 0.0, false, self.cfg.motion);
        }
        self.sync_lyrics_timer();
        self.sync_eyes_visibility_ex(prev_mode == IslandMode::Expanded);
        if next == IslandMode::Expanded {
            self.sync_panel_anim_targets(false);
        }
        self.sync_ui_anim_timer();
        let shape = self.current_shape();
        let scale = self.metrics.scale();
        let pill_r = tab_pill_canvas_rect(shape, self.active_tab_index());
        let _ = self.visual.set_tab_pill(
            &self.device,
            next == IslandMode::Expanded && !self.ui.settings.open,
            pill_r,
            scale,
            self.cfg.motion,
            false,
        );
        self.sync_sub_pill(false);
        self.redraw();
        let transition = if next == IslandMode::Expanded && prev_mode != IslandMode::Expanded {
            ContentTransition::EnterExpanded
        } else if prev_mode == IslandMode::Expanded && matches!(next, IslandMode::Slim | IslandMode::Hidden) {
            ContentTransition::CollapseToThin
        } else if prev_mode == IslandMode::Expanded {
            ContentTransition::CollapseToPill
        } else if matches!(prev_mode, IslandMode::Slim | IslandMode::Hidden) && next == IslandMode::Collapsed {
            ContentTransition::WakeFromThin
        } else if matches!(next, IslandMode::Osd | IslandMode::TimerBar) {
            ContentTransition::PopOverlay
        } else if matches!(next, IslandMode::Slim | IslandMode::Hidden) {
            ContentTransition::CollapseToThin
        } else {
            ContentTransition::None
        };
        let _ = self.visual.animate_to_shape(
            &self.device,
            shape,
            next,
            &self.theme,
            scale,
            self.cfg.motion,
            animate,
            next == IslandMode::Osd,
            transition,
        );
        self.sync_ambient_timer();
    }

    fn show_osd(&mut self, kind: OsdKind) {
        let is_notif = matches!(&kind, OsdKind::Notification { .. });
        if !self.cfg.osd_popups
            || self.in_game
            || self.mode == IslandMode::Expanded
            || (is_notif && self.controls.dnd == Some(true))
        {
            return;
        }
        let duration_ms = if is_notif { 4200 } else { OSD_DURATION_MS };
        if is_notif
            && self.mode == IslandMode::Osd
            && matches!(self.ui.active_osd, Some(OsdKind::Notification { .. }))
        {
            self.ui.active_osd = Some(kind);
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_OSD, duration_ms, None);
            }
            self.redraw();
            return;
        }
        let should_shake = matches!(
            &kind,
            OsdKind::Volume { muted: true, .. } | OsdKind::Mic { muted: true }
        ) || matches!(&kind, OsdKind::Toast { title, .. } if title.contains("失败") || title.to_lowercase().contains("fail") || title.contains("警告"));
        self.ui.active_osd = Some(kind);
        self.set_mode(IslandMode::Osd, true);
        if should_shake {
            self.visual
                .trigger_shake(&self.device, self.metrics.scale(), self.cfg.motion);
        }
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_OSD, duration_ms, None);
        }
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
            if self.any_text_field_focused() {
                self.ui.ai_input.focused = false;
                self.ui.memory_search.focused = false;
                self.ui.settings.focused_ai = None;
                self.ui.settings.focused_weather_city = false;
                self.redraw();
            }
            return;
        };

        if action != Action::FocusAiInput && self.ui.ai_input.focused {
            self.ui.ai_input.focused = false;
            self.refresh_ai_slash_candidates();
        }
        if action != Action::FocusMemorySearch && self.ui.memory_search.focused {
            self.ui.memory_search.focused = false;
        }
        if !matches!(action, Action::SettingsAiFocus(_) | Action::SettingsAiPaste(_))
            && self.ui.settings.focused_ai.is_some()
        {
            self.ui.settings.focused_ai = None;
        }
        if action != Action::SettingsWeatherCityFocus
            && action != Action::SettingsWeatherCityApply
            && self.ui.settings.focused_weather_city
        {
            self.ui.settings.focused_weather_city = false;
        }
        self.handle_action(action, x, y);
    }

    pub fn on_mouse_move(&mut self, x_px: f32, y_px: f32) {
        let scale = self.metrics.scale();
        let x = x_px / scale;
        let y = y_px / scale;

        if let Some(slider) = self.active_slider {
            self.apply_slider_at(slider, x);
            return;
        }

        if let Some((paths, sx, sy)) = &self.pending_drag_out {
            if (x - sx).hypot(y - sy) >= 6.0 {
                let drag_paths = paths.clone();
                let move_mode = self.cfg.shelf_move_mode;
                self.pending_drag_out = None;
                let dropped = run_modal(|| start_file_drag_out(&drag_paths, move_mode));
                if dropped && move_mode {
                    self.shelf.prune_missing();
                    self.redraw();
                }
            }
            return;
        }

        if self.mode == IslandMode::Osd {
            let new_hover = self
                .hits
                .iter()
                .rev()
                .find(|h| h.rect.contains(x, y))
                .map(|h| h.action);
            if new_hover != self.ui.hovered_action {
                self.ui.hovered_action = new_hover;
                self.redraw();
            }
            return;
        }

        if self.mode == IslandMode::Expanded {
            let new_hover = self
                .hits
                .iter()
                .rev()
                .find(|h| h.rect.contains(x, y))
                .map(|h| h.action);
            let new_mem_hov = if self.ui.active_tab == PanelId::Memory {
                self.ui
                    .memory_row_rects
                    .iter()
                    .find(|(_, r)| r.contains(x, y))
                    .map(|(id, _)| *id)
            } else {
                None
            };
            let new_notif_hov = if self.ui.active_tab == PanelId::Notifications {
                self.ui
                    .notif_row_rects
                    .iter()
                    .find(|(_, r)| r.contains(x, y))
                    .map(|(id, _)| *id)
            } else {
                None
            };
            let new_shelf_hov = if self.ui.active_tab == PanelId::Shelf {
                self.ui
                    .shelf_tile_rects
                    .iter()
                    .find(|(_, r)| r.contains(x, y))
                    .map(|(idx, _)| *idx)
            } else {
                None
            };
            if new_hover != self.ui.hovered_action
                || new_mem_hov != self.ui.hovered_memory_id
                || new_notif_hov != self.ui.hovered_notif_id
                || new_shelf_hov != self.ui.hovered_shelf_idx
            {
                self.ui.hovered_action = new_hover;
                self.ui.hovered_memory_id = new_mem_hov;
                self.ui.hovered_notif_id = new_notif_hov;
                self.ui.hovered_shelf_idx = new_shelf_hov;
                self.redraw();
            }
        }
    }

    pub fn on_right_click(&mut self, x_px: f32, y_px: f32) {
        let scale = self.metrics.scale();
        let x = x_px / scale;
        let y = y_px / scale;
        let shape = self.current_shape();
        if matches!(self.mode, IslandMode::Collapsed | IslandMode::Slim)
            && shape.rect.contains(x, y)
        {
            self.set_mode(IslandMode::TimerBar, true);
        } else if self.mode == IslandMode::TimerBar && !self.timer.is_finished() {
            self.collapse_to_idle(true);
        }
    }

    fn refresh_ai_slash_candidates(&mut self) {
        let text = self.ui.ai_input.text.as_str();
        let show = self.ui.ai_input.focused
            && !self.ai_slash_dismissed
            && text.starts_with('/')
            && !text.contains(' ');
        if show {
            let query = text[1..].to_lowercase();
            let s = i18n::strings(self.cfg.language);
            let mut all = Vec::new();
            for (slug, summary) in list_skills(&self.data_dir) {
                all.push(SlashCandidate {
                    command: format!("/{slug}"),
                    desc: summary,
                    insert_text: format!("/{slug} "),
                });
            }
            all.push(SlashCandidate {
                command: "/remember".into(),
                desc: s.slash_remember_desc.into(),
                insert_text: "/remember ".into(),
            });
            all.push(SlashCandidate {
                command: "/skills".into(),
                desc: s.slash_skills_desc.into(),
                insert_text: "/skills".into(),
            });
            all.push(SlashCandidate {
                command: "/pilot".into(),
                desc: s.slash_pilot_desc.into(),
                insert_text: "/pilot ".into(),
            });
            let filtered: Vec<SlashCandidate> = all
                .into_iter()
                .filter(|c| query.is_empty() || c.command[1..].to_lowercase().contains(&query))
                .collect();
            let has_items = !filtered.is_empty();
            self.ui.ai_slash_candidates = filtered;
            if self.ui.ai_slash_selected >= self.ui.ai_slash_candidates.len() {
                self.ui.ai_slash_selected = 0;
            }
            self.ui
                .ai_slash_spring
                .set_target(if has_items { 1.0 } else { 0.0 });
        } else {
            self.ui.ai_slash_candidates.clear();
            self.ui.ai_slash_selected = 0;
            self.ui.ai_slash_spring.set_target(0.0);
        }
        if self.cfg.motion == MotionProfile::Reduced {
            self.ui.ai_slash_spring.snap();
        }
        self.sync_ui_anim_timer();
    }

    fn apply_slash_candidate(&mut self, idx: usize) {
        if let Some(c) = self.ui.ai_slash_candidates.get(idx).cloned() {
            self.ui.ai_input.set_text(&c.insert_text);
            self.ai_slash_dismissed = false;
            self.refresh_ai_slash_candidates();
            self.ui.ai_input.focused = true;
            self.ui.caret_visible = true;
            self.redraw();
        }
    }

    pub fn on_mouse_up(&mut self) {
        if let Some(slider) = self.active_slider {
            if matches!(slider, ActiveSlider::SettingsOpacity) {
                let _ = self.cfg.save_to(&self.data_dir);
            }
            let _ = unsafe { ReleaseCapture() };
        }
        self.active_slider = None;
        self.pending_drag_out = None;
    }

    pub fn on_capture_lost(&mut self) {
        self.active_slider = None;
        self.pending_drag_out = None;
    }

    fn apply_slider_at(&mut self, slider: ActiveSlider, x: f32) {
        match slider {
            ActiveSlider::MusicSeek => {
                let r = self.ui.music_rects.seek_bar;
                if r.w > 1.0 && self.music.duration_ms > 0 {
                    let frac = ((x - r.x) / r.w).clamp(0.0, 1.0);
                    let target_ms = (frac * self.music.duration_ms as f32).round() as u64;
                    if target_ms.abs_diff(self.music.position_ms) >= 200 {
                        self.music.position_ms = target_ms;
                        self.music.timeline_updated_epoch_ms = now_epoch_ms();
                        self.music_ctrl.send(MusicAction::SeekMs(target_ms));
                        self.redraw();
                    }
                }
            }
            ActiveSlider::MasterVol => {
                let r = self.ui.controls_rects.master_vol_bar;
                if r.w > 1.0 {
                    let pct = (((x - r.x) / r.w).clamp(0.0, 1.0) * 100.0).round() as u8;
                    if pct != self.controls.master_vol || (pct > 0 && self.controls.master_muted) {
                        self.controls.master_vol = pct;
                        self.controls.master_muted = pct == 0;
                        self.sync_panel_anim_targets(false);
                        self.controls_svc.send(ControlsAction::SetMasterVol(pct));
                        self.redraw();
                    }
                }
            }
            ActiveSlider::Brightness => {
                let r = self.ui.controls_rects.brightness_bar;
                if r.w > 1.0 {
                    let pct = (((x - r.x) / r.w).clamp(0.0, 1.0) * 100.0).round() as u8;
                    if self.controls.brightness != Some(pct) {
                        self.controls.brightness = Some(pct);
                        self.sync_panel_anim_targets(false);
                        self.controls_svc.send(ControlsAction::SetBrightness(pct));
                        self.redraw();
                    }
                }
            }
            ActiveSlider::SettingsOpacity => {
                let r = self.ui.settings.opacity_bar_rect;
                if r.w > 1.0 {
                    let pct = (((x - r.x) / r.w).clamp(0.0, 1.0) * 100.0).round() as u8;
                    if pct != self.cfg.opacity {
                        let mut next = self.cfg.clone();
                        next.opacity = pct;
                        self.preview_config(next);
                    }
                }
            }
            ActiveSlider::AppVol(pid) => {
                if let Some((_, r)) = self
                    .ui
                    .controls_rects
                    .app_bars
                    .iter()
                    .find(|(p, _)| *p == pid)
                    .copied()
                {
                    if r.w > 1.0 {
                        let pct = (((x - r.x) / r.w).clamp(0.0, 1.0) * 100.0).round() as u8;
                        let mut changed = false;
                        if let Some(a) = self.controls.apps.iter_mut().find(|a| a.pid == pid) {
                            if a.volume != pct || (pct > 0 && a.muted) {
                                a.volume = pct;
                                a.muted = pct == 0;
                                changed = true;
                            }
                        }
                        if changed {
                            self.controls_svc.send(ControlsAction::SetAppVol(pid, pct));
                            self.redraw();
                        }
                    }
                }
            }
        }
    }

    fn handle_action(&mut self, action: Action, x: f32, y: f32) {
        match action {
            Action::OpenIsland => self.set_mode(IslandMode::Expanded, true),
            Action::CollapseIsland => self.collapse_to_idle(true),
            Action::SwitchTab(tab) => {
                let was_settings = self.ui.settings.open;
                let prev_tab_idx = self.active_tab_index();
                if !was_settings && self.ui.active_tab == tab {
                    return;
                }
                self.ui.settings.open = false;
                self.ui.settings.focused_ai = None;
                self.ui.settings.focused_weather_city = false;
                self.ui.controls_anim.set_audio_picker(None, true);
                self.ui.controls_anim.set_lyrics_stage(false, true);
                self.ui.active_tab = tab;
                let new_tab_idx = self.active_tab_index();
                let slide_dir = if was_settings {
                    -1.0
                } else if new_tab_idx >= prev_tab_idx {
                    1.0
                } else {
                    -1.0
                };
                self.ui.hovered_action = None;
                self.ui.hovered_memory_id = None;
                self.ui.hovered_shelf_idx = None;
                let shape = self.current_shape();
                let pill_r = tab_pill_canvas_rect(shape, new_tab_idx);
                let _ = self.visual.set_tab_pill(
                    &self.device,
                    self.mode == IslandMode::Expanded,
                    pill_r,
                    self.metrics.scale(),
                    self.cfg.motion,
                    !was_settings,
                );
                self.sync_sub_pill(false);
                if tab == PanelId::Home {
                    self.controls_svc.send(ControlsAction::Refresh);
                } else if tab == PanelId::Ai && !self.cfg.ai.is_ready() {
                    self.maybe_probe_ollama(false);
                } else if tab == PanelId::Memory {
                    self.ui.memory_list_reveal = 1.0;
                    self.reload_memories();
                } else if tab == PanelId::Notifications {
                    let had_unread = self.notif_unread_count > 0;
                    self.notif_unread_count = 0;
                    if let Some(top) = self.notifications.first() {
                        self.notif_last_read_id = self.notif_last_read_id.max(top.id);
                    }
                    self.ui.notif_list_reveal = 0.0;
                    self.notif_refresh_flag.store(true, Ordering::Release);
                    let _ = had_unread;
                }
                self.sync_panel_anim_targets(false);
                self.sync_ambient_timer();
                self.sync_ui_anim_timer();
                self.redraw();
                let _ = self.visual.animate_to_shape(
                    &self.device,
                    shape,
                    self.mode,
                    &self.theme,
                    self.metrics.scale(),
                    self.cfg.motion,
                    true,
                    false,
                    ContentTransition::SlideTab(slide_dir),
                );
            }
            Action::FocusAiInput => {
                self.ui.ai_input.focused = true;
                self.ui.memory_search.focused = false;
                self.ui.caret_visible = true;
                self.ai_slash_dismissed = false;
                self.refresh_ai_slash_candidates();
                unsafe {
                    let _ = SetForegroundWindow(self.hwnd);
                }
                self.redraw();
                update_ime_position(self.hwnd, self.caret_rect, self.metrics.scale());
            }
            Action::FocusMemorySearch => {
                self.ui.memory_search.focused = true;
                self.ui.ai_input.focused = false;
                self.ui.caret_visible = true;
                unsafe {
                    let _ = SetForegroundWindow(self.hwnd);
                }
                self.redraw();
                update_ime_position(self.hwnd, self.caret_rect, self.metrics.scale());
            }
            Action::ClearMemorySearch => {
                self.ui.memory_search.clear();
                self.ui.memory_scroll.set_immediate(0.0);
                self.ui.expanded_memory_id = None;
                self.ui.memory_expand_open = false;
                self.ui.memory_expand_spring = Spring::new(0.0);
                self.reload_memories();
                self.sync_ui_anim_timer();
                self.redraw();
            }
            Action::SetMemoryFilter(code) => {
                let next = MemoryFilter::from_code(code);
                if next != self.memory_filter {
                    let dir = if next.code() >= self.memory_filter.code() {
                        1.0
                    } else {
                        -1.0
                    };
                    self.memory_filter = next;
                    self.ui.memory_scroll.set_immediate(0.0);
                    self.ui.expanded_memory_id = None;
                    self.ui.memory_expand_open = false;
                    self.ui.memory_expand_spring = Spring::new(0.0);
                    self.ui.memory_list_reveal_dir = dir;
                    self.ui.memory_list_reveal = if self.cfg.motion == MotionProfile::Reduced {
                        1.0
                    } else {
                        0.0
                    };
                    self.reload_memories();
                    self.sync_sub_pill(true);
                    self.sync_ui_anim_timer();
                    self.redraw();
                }
            }
            Action::StartRegionSnip => self.start_snip(),
            Action::MemoryCopy(id) => self.copy_memory_item(id),
            Action::MemoryOpen(id) => self.open_memory_item(id),
            Action::MemoryOpenQuickLook(id) => self.open_memory_quicklook(id),
            Action::MemoryOcr(id) => self.ocr_memory_item(id),
            Action::MemoryPin(id) => self.pin_memory_item(id),
            Action::MemoryAskAi(id) => self.ask_ai_memory_item(id),
            Action::MemoryToggleStar(id) => {
                let _ = self.memory_db.toggle_star(id);
                self.reload_memories();
                self.redraw();
            }
            Action::MemoryDelete(id) => {
                let _ = self.memory_db.delete_memory(id);
                self.memory_thumbs.remove(&id);
                if self.ui.expanded_memory_id == Some(id) {
                    self.ui.expanded_memory_id = None;
                    self.ui.memory_expand_open = false;
                    self.ui.memory_expand_spring = Spring::new(0.0);
                }
                self.reload_memories();
                self.sync_ui_anim_timer();
                self.redraw();
            }
            Action::ToggleIdleFace => {
                let mut next = self.cfg.clone();
                next.idle_face = match next.idle_face {
                    IdleFace::Tool => IdleFace::Eyes,
                    IdleFace::Eyes => IdleFace::Tool,
                };
                self.apply_config(next);
            }
            Action::OpenSettings => {
                if self.mode == IslandMode::Expanded && self.ui.settings.open {
                    self.close_settings();
                } else {
                    self.open_settings(SettingsTab::General);
                }
            }
            Action::CloseSettings => self.close_settings(),
            Action::SetSettingsTab(code) => {
                let next = if code == 1 {
                    SettingsTab::Ai
                } else {
                    SettingsTab::General
                };
                if self.ui.settings.tab != next {
                    let slide_dir = if next == SettingsTab::Ai { 1.0 } else { -1.0 };
                    self.ui.settings.tab = next;
                    self.ui.settings.scroll.offset = 0.0;
                    self.ui.settings.scroll_target = 0.0;
                    self.ui.settings.focused_ai = None;
                    self.ui.settings.focused_weather_city = false;
                    if next == SettingsTab::Ai {
                        self.ui.settings.sync_ai_fields(&self.cfg.ai);
                    }
                    self.sync_ui_anim_timer();
                    self.sync_sub_pill(true);
                    self.redraw();
                    let _ = self.visual.animate_to_shape(
                        &self.device,
                        self.current_shape(),
                        self.mode,
                        &self.theme,
                        self.metrics.scale(),
                        self.cfg.motion,
                        true,
                        false,
                        ContentTransition::SlideTab(slide_dir),
                    );
                }
            }
            Action::SettingsOpacityStart => {
                self.active_slider = Some(ActiveSlider::SettingsOpacity);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.apply_slider_at(ActiveSlider::SettingsOpacity, x);
            }
            Action::SetIdleFace(f) => {
                let mut next = self.cfg.clone();
                next.idle_face = f;
                self.apply_config(next);
            }
            Action::SetIslandSize(size) => {
                if self.cfg.island_size != size {
                    let mut next = self.cfg.clone();
                    next.island_size = size;
                    self.visual.set_island_size(size, self.metrics.scale());
                    self.apply_config(next);
                }
            }
            Action::DismissOsdBanner => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_OSD);
                }
                self.ui.active_osd = None;
                self.ui.osd_hovered = false;
                self.ui.hovered_action = None;
                if self.mode == IslandMode::Osd {
                    self.sync_idle_mode(true);
                }
            }
            Action::SetBackdrop(b) => {
                let mut next = self.cfg.clone();
                next.backdrop = b;
                self.apply_config(next);
            }
            Action::SetAccent(a) => {
                let mut next = self.cfg.clone();
                next.accent_mode = a;
                self.apply_config(next);
            }
            Action::SetOpenTrigger(t) => {
                let mut next = self.cfg.clone();
                next.open_trigger = t;
                self.apply_config(next);
            }
            Action::SetMotion(m) => {
                let mut next = self.cfg.clone();
                next.motion = m;
                self.apply_config(next);
            }
            Action::SetLang(l) => {
                let mut next = self.cfg.clone();
                next.language = l;
                self.apply_config(next);
            }
            Action::SetClockFont(f) => {
                let mut next = self.cfg.clone();
                next.clock_font = f;
                self.apply_config(next);
            }
            Action::SetPillWidget(w) => {
                let mut next = self.cfg.clone();
                next.pill_widget = w;
                if matches!(
                    w,
                    config::PillWidget::System
                        | config::PillWidget::Network
                        | config::PillWidget::Battery
                ) {
                    self.vitals = self.vitals_sampler.sample();
                }
                self.apply_config(next);
                if w == config::PillWidget::Weather {
                    self.ensure_weather_fresh(false);
                }
            }
            Action::ToggleShowDate => {
                let mut next = self.cfg.clone();
                next.clock_show_date = !next.clock_show_date;
                self.apply_config(next);
            }
            Action::ToggleShowSeconds => {
                let mut next = self.cfg.clone();
                next.clock_show_seconds = !next.clock_show_seconds;
                self.apply_config(next);
            }
            Action::SettingsWeatherCityFocus => {
                self.ui.settings.focused_weather_city = true;
                self.ui.settings.focused_ai = None;
                self.ui.ai_input.focused = false;
                self.ui.memory_search.focused = false;
                self.ui.caret_visible = true;
                unsafe {
                    let _ = SetForegroundWindow(self.hwnd);
                }
                self.redraw();
                update_ime_position(self.hwnd, self.caret_rect, self.metrics.scale());
            }
            Action::SettingsWeatherCityApply => {
                let mut next = self.cfg.clone();
                next.weather_city = self.ui.settings.weather_city_field.text.trim().to_string();
                self.ui.settings.focused_weather_city = false;
                self.apply_config(next);
                self.ensure_weather_fresh(true);
                self.redraw();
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
            Action::ToggleHideInGames => {
                let mut next = self.cfg.clone();
                next.hide_in_games = !next.hide_in_games;
                self.apply_config(next);
            }
            Action::ToggleClosedLyrics => {
                let mut next = self.cfg.clone();
                next.closed_lyrics = !next.closed_lyrics;
                self.apply_config(next);
            }
            Action::ToggleMusicRhythm => {
                let mut next = self.cfg.clone();
                next.music_rhythm = !next.music_rhythm;
                self.apply_config(next);
            }
            Action::ToggleOsdPopups => {
                let mut next = self.cfg.clone();
                next.osd_popups = !next.osd_popups;
                self.apply_config(next);
            }
            Action::ToggleNotifTakeover => {
                let mut next = self.cfg.clone();
                next.notif_takeover = !next.notif_takeover;
                self.apply_config(next);
            }
            Action::ToggleNotifSound => {
                let mut next = self.cfg.clone();
                next.notif_sound = !next.notif_sound;
                self.apply_config(next);
            }
            Action::ToggleQuickSearch => {
                let mut next = self.cfg.clone();
                next.quick_search_enabled = !next.quick_search_enabled;
                self.apply_config(next);
            }
            Action::ToggleQuickLook => {
                let mut next = self.cfg.clone();
                next.quicklook_enabled = !next.quicklook_enabled;
                self.apply_config(next);
            }
            Action::ToggleAutostart => {
                let mut next = self.cfg.clone();
                next.autostart = !next.autostart;
                self.apply_config(next);
            }
            Action::SettingsAiProvider(prov) => {
                let mut next = self.cfg.clone();
                next.ai.provider = prov;
                self.ui
                    .settings
                    .url_field
                    .set_text(prov.default_base_url());
                self.ui.settings.model_field.set_text(prov.default_model());
                self.ui.settings.ai_status = None;
                self.cfg = next;
                if self.ui.settings.open {
                    self.ui.settings.sync_anim_targets(
                        &self.cfg,
                        self.cfg.motion == MotionProfile::Reduced,
                    );
                    self.sync_ui_anim_timer();
                }
                self.redraw();
            }
            Action::SettingsAiFocus(code) => {
                self.ui.settings.focused_ai = Some(SettingsAiField::from_code(code));
                self.ui.ai_input.focused = false;
                self.ui.memory_search.focused = false;
                self.ui.caret_visible = true;
                unsafe {
                    let _ = SetForegroundWindow(self.hwnd);
                }
                self.redraw();
                update_ime_position(self.hwnd, self.caret_rect, self.metrics.scale());
            }
            Action::SettingsAiPaste(code) => {
                let fid = SettingsAiField::from_code(code);
                if let Some(txt) = read_clipboard_text() {
                    let clean = txt.replace(['\r', '\n'], "").trim().to_string();
                    self.ui.settings.field_mut(fid).set_text(&clean);
                    self.ui.settings.focused_ai = Some(fid);
                    self.ui.caret_visible = true;
                    self.redraw();
                }
            }
            Action::SettingsAiToggleWeb => {
                let mut next = self.cfg.clone();
                next.ai.web_search = !next.ai.web_search;
                self.apply_config(next);
            }
            Action::SettingsAiToggleThink => {
                let mut next = self.cfg.clone();
                next.ai.thinking_enabled = !next.ai.thinking_enabled;
                self.apply_config(next);
            }
            Action::SettingsAiSave => {
                let mut next = self.cfg.clone();
                next.ai = self.ui.settings.build_ai_config(&self.cfg.ai);
                self.apply_config(next);
                let s = i18n::strings(self.cfg.language);
                self.ui.settings.ai_status = Some((true, s.settings_ai_saved.to_string()));
                self.redraw();
            }
            Action::SettingsAiTest => {
                if !self.ui.settings.ai_testing {
                    let ai_cfg = self.ui.settings.build_ai_config(&self.cfg.ai);
                    self.ui.settings.ai_testing = true;
                    self.ui.settings.ai_status = None;
                    let bus = self.bus.clone();
                    std::thread::spawn(move || {
                        let res = test_connection(&ai_cfg);
                        bus.send(AppEvent::AiTestResult(res));
                    });
                    self.redraw();
                }
            }
            Action::SettingsAiOpenPrompts => self.open_prompts_folder(),
            Action::SettingsAiPreset(id) => {
                self.apply_ai_preset_to_settings(id);
                self.redraw();
            }
            Action::SettingsAiOpenKeyUrl => {
                let url = key_url_for(self.cfg.ai.provider, &self.ui.settings.url_field.text);
                self.open_url(url);
            }
            Action::SettingsAiDetectOllama => {
                self.ollama_detect_manual = true;
                self.ui.settings.ai_status = Some((
                    true,
                    i18n::strings(self.cfg.language).settings_checking_update.to_string(),
                ));
                self.maybe_probe_ollama(true);
                self.redraw();
            }
            Action::AiQuickPickPreset(id) => {
                self.open_settings(SettingsTab::Ai);
                self.apply_ai_preset_to_settings(id);
                self.redraw();
            }
            Action::AiQuickConnectOllama => {
                let model = self
                    .ollama_models
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "qwen2.5:7b".into());
                let mut next = self.cfg.clone();
                next.ai = AiConfig {
                    provider: AiProvider::Ollama,
                    base_url: "http://127.0.0.1:11434/v1".into(),
                    api_key: String::new(),
                    model: model.clone(),
                    web_search: self.cfg.ai.web_search,
                    thinking_enabled: self.cfg.ai.thinking_enabled,
                };
                self.ui.settings.sync_ai_fields(&next.ai);
                self.ui.settings.open = false;
                self.ui.settings.focused_ai = None;
                self.ui.active_tab = PanelId::Ai;
                self.ui.ai_input.focused = true;
                self.ui.caret_visible = true;
                self.apply_config(next);
                let shape = self.current_shape();
                let pill_r = tab_pill_canvas_rect(shape, self.active_tab_index());
                let _ = self.visual.set_tab_pill(
                    &self.device,
                    self.mode == IslandMode::Expanded,
                    pill_r,
                    self.metrics.scale(),
                    self.cfg.motion,
                    false,
                );
                self.sync_sub_pill(false);
                self.show_osd(OsdKind::Toast {
                    title: "Ollama".into(),
                    subtitle: model,
                });
                self.redraw();
            }
            Action::SettingsOpenReleases => self.open_url(RELEASES_PAGE_URL),
            Action::SettingsCheckUpdate => {
                if !matches!(
                    self.ui.settings.update_state,
                    UpdateUiState::Checking | UpdateUiState::Downloading { .. }
                ) {
                    self.ui.settings.update_state = UpdateUiState::Checking;
                    check_for_update_async(self.bus.clone());
                    self.redraw();
                }
            }
            Action::SettingsInstallUpdate => {
                if let UpdateUiState::Available(upd) = self.ui.settings.update_state.clone() {
                    if config::is_portable_mode() || !is_trusted_installer_url(&upd.download_url) {
                        let s = i18n::strings(self.cfg.language);
                        self.open_url(RELEASES_PAGE_URL);
                        self.show_osd(OsdKind::Toast {
                            title: s.settings_update_available.to_string(),
                            subtitle: s.settings_update_portable_hint.to_string(),
                        });
                        self.redraw();
                    } else {
                        self.ui.settings.update_state = UpdateUiState::Downloading {
                            version: upd.version.clone(),
                            percent: 0,
                        };
                        download_installer_async(upd.version, upd.download_url, self.bus.clone());
                        self.redraw();
                    }
                }
            }
            Action::AiOpenConfig => self.open_settings(SettingsTab::Ai),
            Action::AiSend => self.submit_ai_input(),
            Action::AiStopStream => {
                self.ai_cancel.store(true, Ordering::Release);
                self.ai_streaming = false;
                self.redraw();
            }
            Action::AiClearChat => {
                self.ai_cancel.store(true, Ordering::Release);
                self.ai_streaming = false;
                self.ai_messages.clear();
                clear_chat_history(&self.data_dir);
                self.ai_attachment = None;
                self.ui.ai_scroll.set_immediate(0.0);
                self.redraw();
            }
            Action::AiAttachClipboard => {
                if let Some(txt) = read_clipboard_text() {
                    let preview: String = txt
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(24)
                        .collect();
                    self.ai_attachment = Some(AiAttachment::Text {
                        label: preview,
                        content: txt,
                    });
                    self.redraw();
                }
            }
            Action::AiAttachLatestShot => {
                if let Ok(imgs) = self.memory_db.list_memories(None, MemoryFilter::Image, 1) {
                    if let Some(it) = imgs.into_iter().next() {
                        if let Some(fp) = it.file_path {
                            let p = PathBuf::from(&fp);
                            let name = p
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| "screenshot.png".into());
                            self.ai_attachment = Some(AiAttachment::Image {
                                label: name,
                                path: p,
                            });
                            self.redraw();
                        }
                    }
                }
            }
            Action::AiClearAttachment => {
                self.ai_attachment = None;
                self.redraw();
            }
            Action::AiToggleWebSearch => {
                let mut next = self.cfg.clone();
                next.ai.web_search = !next.ai.web_search;
                self.apply_config(next);
            }
            Action::AiTogglePilotMode => {
                self.ui.ai_pilot_mode = !self.ui.ai_pilot_mode;
                self.sync_panel_anim_targets(false);
                self.sync_ui_anim_timer();
                self.redraw();
            }
            Action::AiToggleThought(idx) => {
                if let Some(m) = self.ai_messages.get_mut(idx) {
                    m.thought_expanded = !m.thought_expanded;
                    self.redraw();
                }
            }
            Action::AiCopyMessage(idx) => {
                let s = i18n::strings(self.cfg.language);
                if let Some(m) = self.ai_messages.get(idx) {
                    if write_text_to_clipboard(&m.text, &self.self_copy_guard).is_ok() {
                        self.show_osd(OsdKind::Toast {
                            title: s.memory_copy.to_string(),
                            subtitle: m
                                .text
                                .split_whitespace()
                                .collect::<Vec<_>>()
                                .join(" ")
                                .chars()
                                .take(36)
                                .collect(),
                        });
                    }
                }
            }
            Action::AiCopyCodeBlock(msg_idx, block_idx) => {
                let s = i18n::strings(self.cfg.language);
                if let Some(m) = self.ai_messages.get(msg_idx) {
                    if let Some(code) = extract_code_block_by_index(&m.text, block_idx) {
                        if write_text_to_clipboard(&code, &self.self_copy_guard).is_ok() {
                            self.show_osd(OsdKind::Toast {
                                title: s.ai_copy_code.to_string(),
                                subtitle: code.lines().next().unwrap_or("").chars().take(36).collect(),
                            });
                        }
                    }
                }
            }
            Action::AiPickSlash(idx) => self.apply_slash_candidate(idx),
            Action::TimerStartPreset(mins) => {
                self.timer.start(mins, TimerKind::Focus);
                self.set_mode(IslandMode::Collapsed, true);
            }
            Action::TimerStartBreak(mins) => {
                self.timer.start(mins, TimerKind::Break);
                self.set_mode(IslandMode::Collapsed, true);
            }
            Action::TimerStartCustom => {
                self.timer.start(self.timer.custom_mins, TimerKind::Focus);
                self.set_mode(IslandMode::Collapsed, true);
            }
            Action::TimerCustomStep(dir) => {
                self.timer.adjust_custom(dir as i32);
                self.redraw();
            }
            Action::TimerTogglePause => {
                self.timer.toggle_pause();
                self.redraw();
            }
            Action::TimerAddMinute => {
                self.timer.add_minute();
                self.redraw();
            }
            Action::TimerCancel => {
                self.timer.cancel();
                self.collapse_to_idle(true);
            }
            Action::TimerDismiss => {
                self.timer.dismiss_finished();
                self.collapse_to_idle(true);
            }
            Action::TimerRestartLast => {
                let mins = self.timer.last_focus_mins.max(1);
                self.timer.start(mins, TimerKind::Focus);
                self.set_mode(IslandMode::Collapsed, true);
            }
            Action::CloseTimerBar => {
                self.collapse_to_idle(true);
            }
            Action::PilotApprove => {
                if let PilotStatus::AwaitingApproval(plan) = self.pilot_status.clone() {
                    self.pilot_ctrl.run_plan(
                        plan,
                        self.cfg.ai.clone(),
                        self.app_index.clone(),
                        self.self_copy_guard.clone(),
                        self.data_dir.clone(),
                        self.bus.clone(),
                        self.cfg.language,
                    );
                }
            }
            Action::PilotCancel => {
                self.pilot_status = PilotStatus::Idle;
                self.redraw();
            }
            Action::PilotStop => {
                self.pilot_ctrl.stop();
                self.pilot_status = PilotStatus::Stopped {
                    reason: i18n::strings(self.cfg.language).pilot_stopped.to_string(),
                };
                self.redraw();
            }
            Action::PilotWatchActive => {
                if let Some(win) = active_external_window(self.own_pid) {
                    let goal = if self.ui.ai_input.text.trim().is_empty() {
                        win.title.clone()
                    } else {
                        self.ui.ai_input.text.trim().to_string()
                    };
                    self.pilot_ctrl.start_watch_only(
                        win,
                        goal,
                        self.cfg.ai.clone(),
                        self.data_dir.clone(),
                        self.bus.clone(),
                        self.cfg.language,
                    );
                    self.ui.ai_input.clear();
                    self.redraw();
                }
            }
            Action::PilotFocusWindow(raw) => {
                let target = HWND(raw as *mut _);
                unsafe {
                    let _ = ShowWindow(target, SW_RESTORE);
                    let _ = SetForegroundWindow(target);
                }
            }
            Action::PilotDismiss => {
                self.pilot_status = PilotStatus::Idle;
                self.redraw();
            }
            Action::ExportBackup => self.export_backup(),
            Action::OpenDataFolder => self.open_data_folder(),

            // Music
            Action::MusicPlayPause => self.music_ctrl.send(MusicAction::PlayPause),
            Action::MusicPrev => self.music_ctrl.send(MusicAction::Prev),
            Action::MusicNext => self.music_ctrl.send(MusicAction::Next),
            Action::MusicSelectSession(i) => {
                self.music_ctrl.send(MusicAction::SelectSession(i));
            }
            Action::MusicSeekStart => {
                self.active_slider = Some(ActiveSlider::MusicSeek);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.apply_slider_at(ActiveSlider::MusicSeek, x);
            }
            Action::ToggleMusicLyricsStage => {
                let next = !self.ui.controls_anim.lyrics_stage_open;
                let reduced = self.cfg.motion == MotionProfile::Reduced;
                self.ui.controls_anim.set_lyrics_stage(next, reduced);
                if next
                    && self.music.has_track()
                    && self.lyrics.is_empty()
                    && !self.lyrics_loading
                {
                    self.trigger_lyrics_fetch();
                }
                self.sync_panel_anim_targets(false);
                self.sync_ui_anim_timer();
                self.sync_ambient_timer();
                self.redraw();
                let _ = self.visual.animate_to_shape(
                    &self.device,
                    self.current_shape(),
                    self.mode,
                    &self.theme,
                    self.metrics.scale(),
                    self.cfg.motion,
                    true,
                    false,
                    ContentTransition::None,
                );
            }
            Action::ToggleSyncedLyrics => {
                let mut next = self.cfg.clone();
                next.synced_lyrics = !next.synced_lyrics;
                self.apply_config(next);
                if self.cfg.synced_lyrics && self.music.has_track() && self.lyrics.is_empty() {
                    self.trigger_lyrics_fetch();
                    self.redraw();
                }
            }

            // Controls
            Action::MasterVolStart => {
                self.active_slider = Some(ActiveSlider::MasterVol);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.apply_slider_at(ActiveSlider::MasterVol, x);
            }
            Action::ToggleMasterMute => self.controls_svc.send(ControlsAction::ToggleMasterMute),
            Action::ToggleMicMute => self.controls_svc.send(ControlsAction::ToggleMicMute),
            Action::ToggleAudioPicker(code) => {
                let kind = if code == 0 {
                    AudioPickerKind::Output
                } else {
                    AudioPickerKind::Input
                };
                let next = if self.ui.controls_anim.audio_picker == Some(kind) {
                    None
                } else {
                    Some(kind)
                };
                self.ui
                    .controls_anim
                    .set_audio_picker(next, self.cfg.motion == MotionProfile::Reduced);
                if next.is_some() {
                    self.controls_svc.send(ControlsAction::Refresh);
                }
                self.sync_ui_anim_timer();
                self.sync_ambient_timer();
                self.redraw();
                let _ = self.visual.animate_to_shape(
                    &self.device,
                    self.current_shape(),
                    self.mode,
                    &self.theme,
                    self.metrics.scale(),
                    self.cfg.motion,
                    true,
                    false,
                    ContentTransition::None,
                );
            }
            Action::SelectOutputDevice(idx) => {
                if let Some(id) = self.controls.output_devices.get(idx).map(|d| d.id.clone()) {
                    for d in &mut self.controls.output_devices {
                        d.is_default = d.id == id;
                    }
                    self.ui
                        .controls_anim
                        .set_audio_picker(None, self.cfg.motion == MotionProfile::Reduced);
                    self.controls_svc.send(ControlsAction::SetOutputDevice(id));
                    self.sync_ui_anim_timer();
                    self.redraw();
                    let _ = self.visual.animate_to_shape(
                        &self.device,
                        self.current_shape(),
                        self.mode,
                        &self.theme,
                        self.metrics.scale(),
                        self.cfg.motion,
                        true,
                        false,
                        ContentTransition::None,
                    );
                }
            }
            Action::SelectInputDevice(idx) => {
                if let Some(id) = self.controls.input_devices.get(idx).map(|d| d.id.clone()) {
                    for d in &mut self.controls.input_devices {
                        d.is_default = d.id == id;
                    }
                    self.ui
                        .controls_anim
                        .set_audio_picker(None, self.cfg.motion == MotionProfile::Reduced);
                    self.controls_svc.send(ControlsAction::SetInputDevice(id));
                    self.sync_ui_anim_timer();
                    self.redraw();
                    let _ = self.visual.animate_to_shape(
                        &self.device,
                        self.current_shape(),
                        self.mode,
                        &self.theme,
                        self.metrics.scale(),
                        self.cfg.motion,
                        true,
                        false,
                        ContentTransition::None,
                    );
                }
            }
            Action::BrightnessStart => {
                self.active_slider = Some(ActiveSlider::Brightness);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.apply_slider_at(ActiveSlider::Brightness, x);
            }
            Action::ToggleWifi => self.controls_svc.send(ControlsAction::ToggleWifi),
            Action::ToggleBluetooth => self.controls_svc.send(ControlsAction::ToggleBluetooth),
            Action::ToggleNightLight => self.controls_svc.send(ControlsAction::ToggleNightLight),
            Action::ToggleDnd => self.controls_svc.send(ControlsAction::ToggleDnd),
            Action::ToggleKeepAwake => {
                let next = !self.controls.keep_awake;
                self.controls.keep_awake = next;
                self.controls_svc.set_keep_awake_immediate(next);
                self.controls_svc.send(ControlsAction::SetKeepAwake(next));
                self.sync_panel_anim_targets(false);
                self.sync_ui_anim_timer();
                self.redraw();
            }
            Action::AppVolStart(pid) => {
                self.active_slider = Some(ActiveSlider::AppVol(pid));
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.apply_slider_at(ActiveSlider::AppVol(pid), x);
            }
            Action::ToggleAppMute(pid) => self.controls_svc.send(ControlsAction::ToggleAppMute(pid)),

            Action::ActivateOsdNotification(id) => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_OSD);
                }
                self.ui.active_osd = None;
                self.ui.osd_hovered = false;
                self.ui.hovered_action = None;
                self.notif_last_read_id = self.notif_last_read_id.max(id);
                self.notif_unread_count = self
                    .notifications
                    .iter()
                    .filter(|n| n.id > self.notif_last_read_id)
                    .count();
                let activated = self
                    .notifications
                    .iter()
                    .find(|n| n.id == id)
                    .cloned()
                    .is_some_and(|item| activate_notification_target(&item, self.own_pid));
                if activated {
                    self.collapse_to_idle(true);
                } else {
                    self.ui.settings.open = false;
                    self.ui.settings.focused_ai = None;
                    self.ui.settings.focused_weather_city = false;
                    self.ui.controls_anim.set_audio_picker(None, true);
                    self.ui.controls_anim.set_lyrics_stage(false, true);
                    self.ui.active_tab = PanelId::Notifications;
                    self.notif_unread_count = 0;
                    if let Some(top) = self.notifications.first() {
                        self.notif_last_read_id = self.notif_last_read_id.max(top.id);
                    }
                    self.ui.notif_list_reveal = 0.0;
                    self.notif_refresh_flag.store(true, Ordering::Release);
                    self.set_mode(IslandMode::Expanded, true);
                }
            }
            Action::OpenNotificationsTab => {
                self.ui.settings.open = false;
                self.ui.settings.focused_ai = None;
                self.ui.settings.focused_weather_city = false;
                self.ui.controls_anim.set_audio_picker(None, true);
                self.ui.controls_anim.set_lyrics_stage(false, true);
                self.ui.active_tab = PanelId::Notifications;
                self.notif_unread_count = 0;
                if let Some(top) = self.notifications.first() {
                    self.notif_last_read_id = self.notif_last_read_id.max(top.id);
                }
                self.ui.notif_list_reveal = 0.0;
                self.notif_refresh_flag.store(true, Ordering::Release);
                self.set_mode(IslandMode::Expanded, true);
            }
            Action::NotifToggleStack(stack_idx) => {
                let target_key = group_notifications_by_app(&self.notifications, self.notif_last_read_id)
                    .get(stack_idx)
                    .map(|st| st.app_key.clone());
                if let Some(key) = target_key {
                    let reduced = self.cfg.motion == MotionProfile::Reduced;
                    if self.ui.expanded_notif_app.as_deref() == Some(key.as_str()) {
                        self.ui.expanded_notif_app = None;
                        self.ui.notif_stack_spring.set_target(0.0);
                        if reduced {
                            self.ui.last_expanded_notif_app = None;
                            self.ui.notif_stack_spring.snap();
                        }
                    } else {
                        self.ui.last_expanded_notif_app = Some(key.clone());
                        self.ui.expanded_notif_app = Some(key);
                        self.ui.notif_stack_spring.pos = 0.0;
                        self.ui.notif_stack_spring.vel = 0.0;
                        self.ui.notif_stack_spring.set_target(1.0);
                        if reduced {
                            self.ui.notif_stack_spring.snap();
                        }
                    }
                    self.sync_ui_anim_timer();
                    self.redraw();
                }
            }
            Action::NotifDismissApp(stack_idx) => {
                let target = group_notifications_by_app(&self.notifications, self.notif_last_read_id)
                    .get(stack_idx)
                    .map(|st| {
                        let ids: Vec<i64> = st.items.iter().map(|i| i.id).collect();
                        (st.app_key.clone(), ids)
                    });
                if let Some((key, ids)) = target {
                    self.notif_state.dismiss_many(&ids);
                    self.notifications.retain(|n| !ids.contains(&n.id));
                    if self.ui.expanded_notif_app.as_deref() == Some(key.as_str()) {
                        self.ui.expanded_notif_app = None;
                        self.ui.last_expanded_notif_app = None;
                        self.ui.notif_stack_spring.pos = 0.0;
                        self.ui.notif_stack_spring.set_target(0.0);
                    }
                    self.ui.hovered_notif_id = None;
                    self.redraw();
                }
            }
            Action::NotifRefresh => {
                self.notif_refresh_flag.store(true, Ordering::Release);
            }
            Action::NotifClearAll => {
                if let Some(max_id) = self.notifications.iter().map(|n| n.id).max() {
                    self.notif_state.clear_up_to(max_id);
                    self.notif_last_read_id = self.notif_last_read_id.max(max_id);
                }
                self.notifications.clear();
                self.notif_unread_count = 0;
                self.ui.hovered_notif_id = None;
                self.redraw();
            }
            Action::NotifDismiss(id) => {
                self.notif_state.dismiss(id);
                self.notifications.retain(|n| n.id != id);
                if self.ui.hovered_notif_id == Some(id) {
                    self.ui.hovered_notif_id = None;
                }
                self.redraw();
            }
            Action::NotifCopy(id) => {
                if let Some(item) = self.notifications.iter().find(|n| n.id == id) {
                    let text = if item.body.trim().is_empty() {
                        item.title.clone()
                    } else {
                        format!("{}\n{}", item.title, item.body)
                    };
                    let _ = write_text_to_clipboard(&text, &self.self_copy_guard);
                }
            }
            Action::NotifOpen(id) => {
                if let Some(item) = self.notifications.iter().find(|n| n.id == id).cloned() {
                    if activate_notification_target(&item, self.own_pid) {
                        self.collapse_to_idle(true);
                    } else {
                        let text = if item.body.trim().is_empty() {
                            item.title
                        } else {
                            format!("{}\n{}", item.title, item.body)
                        };
                        let _ = write_text_to_clipboard(&text, &self.self_copy_guard);
                    }
                }
            }

            // Shelf
            Action::SetShelfMoveMode(move_mode) => {
                if self.cfg.shelf_move_mode != move_mode {
                    let mut next = self.cfg.clone();
                    next.shelf_move_mode = move_mode;
                    self.apply_config(next);
                    self.sync_sub_pill(true);
                }
            }
            Action::ShelfItemPress(idx) => {
                if let Some(it) = self.shelf.items.get(idx) {
                    self.pending_drag_out = Some((vec![it.path.clone()], x, y));
                }
            }
            Action::ShelfDragAll => {
                let paths = self.shelf.all_paths();
                if !paths.is_empty() {
                    self.pending_drag_out = Some((paths, x, y));
                }
            }
            Action::ShelfRemove(idx) => {
                self.shelf.remove_at(idx);
                self.redraw();
            }
            Action::ShelfClear => {
                self.shelf.clear();
                self.redraw();
            }
            Action::ShelfOpenFolder(idx) => {
                if let Some(it) = self.shelf.items.get(idx) {
                    let arg = format!("/select,\"{}\"", it.path.display());
                    let mut wide: Vec<u16> = arg.encode_utf16().collect();
                    wide.push(0);
                    unsafe {
                        let _ = ShellExecuteW(
                            Some(self.hwnd),
                            w!("open"),
                            w!("explorer.exe"),
                            PCWSTR(wide.as_ptr()),
                            None,
                            SW_SHOWNORMAL,
                        );
                    }
                }
            }
            Action::ShelfSendToAi(idx) => {
                if let Some(it) = self.shelf.items.get(idx) {
                    let name = it.name.clone();
                    let ext = it
                        .path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .unwrap_or_default();
                    let is_img = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp");
                    self.ai_attachment = Some(if is_img {
                        AiAttachment::Image {
                            label: name,
                            path: it.path.clone(),
                        }
                    } else {
                        AiAttachment::File {
                            label: name,
                            path: it.path.clone(),
                        }
                    });
                    self.ui.active_tab = PanelId::Ai;
                    let shape = self.current_shape();
                    let pill_r = tab_pill_canvas_rect(shape, self.active_tab_index());
                    let _ = self.visual.set_tab_pill(
                        &self.device,
                        self.mode == IslandMode::Expanded,
                        pill_r,
                        self.metrics.scale(),
                        self.cfg.motion,
                        true,
                    );
                    self.sync_sub_pill(false);
                    let _ = self.visual.animate_to_shape(
                        &self.device,
                        shape,
                        self.mode,
                        &self.theme,
                        self.metrics.scale(),
                        self.cfg.motion,
                        true,
                        false,
                        ContentTransition::SlideTab(-1.0),
                    );
                    self.redraw();
                }
            }
            _ => {}
        }
    }

    pub fn on_wheel(&mut self, delta: f32) {
        if self.mode == IslandMode::Collapsed
            && self.cfg.idle_face == IdleFace::Tool
            && !self.has_live_media_pill()
        {
            if self.last_wheel_cycle.elapsed().as_millis() >= 140 {
                self.last_wheel_cycle = Instant::now();
                let dir = if delta < 0.0 { 1 } else { -1 };
                let next_w = self.cfg.pill_widget.cycle(dir, self.vitals_sampler.has_battery());
                if next_w != self.cfg.pill_widget {
                    self.cfg.pill_widget = next_w;
                    let _ = self.cfg.save_to(&self.data_dir);
                    if matches!(
                        next_w,
                        config::PillWidget::System
                            | config::PillWidget::Network
                            | config::PillWidget::Battery
                    ) {
                        self.vitals = self.vitals_sampler.sample();
                    }
                    if next_w == config::PillWidget::Weather {
                        self.ensure_weather_fresh(false);
                    }
                    if self.ui.settings.open {
                        self.ui
                            .settings
                            .sync_anim_targets(&self.cfg, self.cfg.motion == MotionProfile::Reduced);
                    }
                    let shape = self.current_shape();
                    self.redraw();
                    let _ = self.visual.animate_to_shape(
                        &self.device,
                        shape,
                        self.mode,
                        &self.theme,
                        self.metrics.scale(),
                        self.cfg.motion,
                        true,
                        false,
                        ContentTransition::SlideTab(dir as f32),
                    );
                }
            }
            return;
        }
        if self.mode == IslandMode::Expanded {
            if self.ui.settings.open {
                self.ui.settings.wheel_smooth(delta * 0.45, self.cfg.motion);
                self.sync_ui_anim_timer();
                self.redraw();
                return;
            }
            if self.ui.active_tab == PanelId::Shelf {
                self.ui.shelf_scroll.wheel_smooth(delta * 0.4, self.cfg.motion);
                self.sync_ui_anim_timer();
                self.redraw();
            } else if self.ui.active_tab == PanelId::Memory {
                self.ui.memory_scroll.wheel_smooth(delta * 0.45, self.cfg.motion);
                self.sync_ui_anim_timer();
                self.redraw();
            } else if self.ui.active_tab == PanelId::Ai {
                self.ui.ai_scroll.wheel_smooth(delta * 0.45, self.cfg.motion);
                self.sync_ui_anim_timer();
                self.redraw();
            } else if self.ui.active_tab == PanelId::Notifications {
                self.ui.notif_scroll.wheel_smooth(delta * 0.45, self.cfg.motion);
                self.sync_ui_anim_timer();
                self.redraw();
            }
        }
    }

    pub fn on_hotkey(&mut self, id: i32) {
        match id {
            HK_QUICK_SEARCH => self.toggle_quick_search(),
            HK_REGION_SNIP => self.start_snip(),
            HK_TOGGLE_ISLAND => {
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

    pub fn on_key(&mut self, vk: u32) {
        if vk == VK_ESCAPE.0 as u32 {
            if self.ui.ai_input.focused && !self.ui.ai_slash_candidates.is_empty() {
                self.ai_slash_dismissed = true;
                self.refresh_ai_slash_candidates();
                self.redraw();
            } else if self.any_text_field_focused() {
                self.ui.ai_input.focused = false;
                self.ui.memory_search.focused = false;
                self.ui.settings.focused_ai = None;
                self.ui.settings.focused_weather_city = false;
                self.refresh_ai_slash_candidates();
                self.redraw();
            } else if self.ui.settings.open {
                self.close_settings();
            } else if self.mode == IslandMode::TimerBar {
                if self.timer.is_finished() {
                    self.timer.dismiss_finished();
                }
                self.set_mode(IslandMode::Collapsed, true);
            } else if self.mode == IslandMode::Expanded {
                self.set_mode(IslandMode::Collapsed, true);
            }
            return;
        }
        if self.ui.ai_input.focused && !self.ui.ai_slash_candidates.is_empty() {
            let len = self.ui.ai_slash_candidates.len();
            if vk == VK_UP.0 as u32 {
                self.ui.ai_slash_selected = (self.ui.ai_slash_selected + len - 1) % len;
                self.redraw();
                return;
            }
            if vk == VK_DOWN.0 as u32 {
                self.ui.ai_slash_selected = (self.ui.ai_slash_selected + 1) % len;
                self.redraw();
                return;
            }
            if vk == VK_TAB.0 as u32 {
                self.apply_slash_candidate(self.ui.ai_slash_selected);
                return;
            }
        }
        let is_weather_city = self.ui.settings.open && self.ui.settings.focused_weather_city;
        let is_settings_ai = self.ui.settings.open && self.ui.settings.focused_ai.is_some();
        let is_mem = self.ui.memory_search.focused;
        if !self.ui.ai_input.focused && !is_mem && !is_settings_ai && !is_weather_city {
            return;
        }
        let ctrl = unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
        if ctrl && vk == 0x56 {
            if let Some(txt) = read_clipboard_text() {
                let clean = if is_settings_ai || is_weather_city {
                    txt.replace(['\r', '\n'], "").trim().to_string()
                } else {
                    txt.replace(['\r', '\n'], " ")
                };
                if is_weather_city {
                    self.ui.settings.weather_city_field.insert_str(&clean);
                } else if is_settings_ai {
                    if let Some(f) = self.ui.settings.active_field_mut() {
                        f.insert_str(&clean);
                    }
                } else if is_mem {
                    self.ui.memory_search.insert_str(&clean);
                    self.ui.memory_scroll.set_immediate(0.0);
                    self.reload_memories();
                } else {
                    self.ui.ai_input.insert_str(&clean);
                    self.ai_slash_dismissed = false;
                    self.refresh_ai_slash_candidates();
                }
                self.ui.caret_visible = true;
                self.redraw();
            }
            return;
        }
        let field = if is_weather_city {
            &mut self.ui.settings.weather_city_field
        } else if is_settings_ai {
            let Some(f) = self.ui.settings.active_field_mut() else {
                return;
            };
            f
        } else if is_mem {
            &mut self.ui.memory_search
        } else {
            &mut self.ui.ai_input
        };
        let mut text_changed = false;
        match vk {
            x if x == VK_BACK.0 as u32 => {
                field.backspace();
                text_changed = true;
            }
            x if x == VK_DELETE.0 as u32 => {
                field.delete();
                text_changed = true;
            }
            x if x == VK_LEFT.0 as u32 => field.move_left(),
            x if x == VK_RIGHT.0 as u32 => field.move_right(),
            x if x == VK_HOME.0 as u32 => field.home(),
            x if x == VK_END.0 as u32 => field.end(),
            _ => return,
        }
        if is_mem && text_changed {
            self.ui.memory_scroll.set_immediate(0.0);
            self.reload_memories();
        } else if self.ui.ai_input.focused && text_changed {
            self.ai_slash_dismissed = false;
            self.refresh_ai_slash_candidates();
        }
        self.ui.caret_visible = true;
        self.redraw();
    }

    pub fn on_char(&mut self, unit: u16) {
        let is_weather_city = self.ui.settings.open && self.ui.settings.focused_weather_city;
        let is_settings_ai = self.ui.settings.open && self.ui.settings.focused_ai.is_some();
        let is_mem = self.ui.memory_search.focused;
        if !self.ui.ai_input.focused && !is_mem && !is_settings_ai && !is_weather_city {
            return;
        }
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
                if is_weather_city {
                    self.handle_action(Action::SettingsWeatherCityApply, 0.0, 0.0);
                    return;
                }
                if !is_mem && !is_settings_ai {
                    if self.ui.ai_input.focused
                        && !self.ui.ai_slash_candidates.is_empty()
                        && !self.ui.ai_input.text.contains(' ')
                    {
                        self.apply_slash_candidate(self.ui.ai_slash_selected);
                        return;
                    }
                    self.submit_ai_input();
                    return;
                }
            } else if !c.is_control() {
                if is_weather_city {
                    self.ui.settings.weather_city_field.insert_char(c);
                } else if is_settings_ai {
                    if let Some(f) = self.ui.settings.active_field_mut() {
                        f.insert_char(c);
                    }
                } else if is_mem {
                    self.ui.memory_search.insert_char(c);
                    self.ui.memory_scroll.set_immediate(0.0);
                    self.reload_memories();
                } else {
                    self.ui.ai_input.insert_char(c);
                    self.ai_slash_dismissed = false;
                    self.refresh_ai_slash_candidates();
                }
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
                self._tray.show_menu(
                    &self.bus,
                    self.cfg.language,
                    self.mode == IslandMode::Expanded,
                );
            }
            WM_LBUTTONDBLCLK => {
                if self.mode == IslandMode::Expanded {
                    self.collapse_to_idle(true);
                } else {
                    self.set_mode(IslandMode::Expanded, true);
                }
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
                    self.accent_rgb = match self.cfg.accent_mode {
                        AccentMode::Wallpaper => wallpaper.unwrap_or(windows),
                        AccentMode::Windows => windows,
                        AccentMode::Cyan => (56, 189, 248),
                    };
                    self.refresh_theme();
                }
                AppEvent::MusicUpdated(snap) => {
                    let old_shape = self.current_shape();
                    let prev_key = self.lyrics_key.clone();
                    let new_key = snap.track_key();
                    self.music = *snap;
                    if new_key != prev_key {
                        self.lyrics_key = new_key;
                        self.lyrics.clear();
                        self.lyrics_loading = false;
                        self.album_color = self.music.cover.as_ref().map(|c| {
                            let (r, g, b) = winver::pick_accent_from_bgra(&c.bgra);
                            Rgba::rgba8(r, g, b, 1.0)
                        });
                        if self.cfg.synced_lyrics && self.music.has_track() {
                            self.trigger_lyrics_fetch();
                        }
                    } else if self.album_color.is_none() {
                        self.album_color = self.music.cover.as_ref().map(|c| {
                            let (r, g, b) = winver::pick_accent_from_bgra(&c.bgra);
                            Rgba::rgba8(r, g, b, 1.0)
                        });
                    }
                    if !self.music.has_track() && self.ui.controls_anim.lyrics_stage_open {
                        self.ui.controls_anim.set_lyrics_stage(
                            false,
                            self.cfg.motion == MotionProfile::Reduced,
                        );
                    }
                    self.sync_rhythm_flag();
                    if !self.music.playing || !self.cfg.music_rhythm {
                        self.ui.rhythm_level = 0.0;
                        self.visual
                            .animate_eyes_rhythm(&self.device, 0.0, 0.0, false, self.cfg.motion);
                    }
                    self.sync_lyrics_timer();
                    self.sync_lyric_rolls();
                    let new_shape = self.current_shape();
                    if new_shape != old_shape {
                        let _ = self.visual.animate_to_shape(
                            &self.device,
                            new_shape,
                            self.mode,
                            &self.theme,
                            self.metrics.scale(),
                            self.cfg.motion,
                            true,
                            false,
                            ContentTransition::None,
                        );
                    }
                    self.sync_ambient_timer();
                    if (self.mode == IslandMode::Expanded
                        && !self.ui.settings.open
                        && self.ui.active_tab == PanelId::Home)
                        || self.mode == IslandMode::Collapsed
                    {
                        self.redraw();
                    }
                }
                AppEvent::LyricsLoaded { key, lines } => {
                    if key == self.lyrics_key {
                        self.lyrics = lines;
                        self.lyrics_loading = false;
                        self.sync_lyric_rolls();
                        self.sync_ambient_timer();
                        self.redraw();
                    }
                }
                AppEvent::RhythmLevel(lvl) => {
                    self.ui.rhythm_level = lvl;
                    if self.mode == IslandMode::Collapsed
                        && self.cfg.idle_face == IdleFace::Eyes
                        && !self.ui.is_sleeping
                    {
                        self.visual.animate_eyes_rhythm(
                            &self.device,
                            lvl,
                            self.ui.ambient_phase,
                            self.music.playing && self.cfg.music_rhythm,
                            self.cfg.motion,
                        );
                    }
                }
                AppEvent::ControlsUpdated(mut snap) => {
                    let old_shape = self.current_shape();
                    match self.active_slider {
                        Some(ActiveSlider::MasterVol) => {
                            snap.master_vol = self.controls.master_vol;
                            snap.master_muted = self.controls.master_muted;
                        }
                        Some(ActiveSlider::Brightness) => {
                            snap.brightness = self.controls.brightness;
                        }
                        Some(ActiveSlider::AppVol(pid)) => {
                            if let Some((vol, muted)) = self
                                .controls
                                .apps
                                .iter()
                                .find(|a| a.pid == pid)
                                .map(|a| (a.volume, a.muted))
                            {
                                if let Some(dst) = snap.apps.iter_mut().find(|a| a.pid == pid) {
                                    dst.volume = vol;
                                    dst.muted = muted;
                                }
                            }
                        }
                        _ => {}
                    }
                    self.controls = snap;
                    self.sync_panel_anim_targets(false);
                    if self.mode == IslandMode::Expanded
                        && !self.ui.settings.open
                        && self.ui.active_tab == PanelId::Home
                    {
                        self.sync_ui_anim_timer();
                        let new_shape = self.current_shape();
                        if self.active_slider.is_none() && new_shape != old_shape {
                            let _ = self.visual.animate_to_shape(
                                &self.device,
                                new_shape,
                                self.mode,
                                &self.theme,
                                self.metrics.scale(),
                                self.cfg.motion,
                                true,
                                false,
                                ContentTransition::None,
                            );
                        }
                        self.redraw();
                    }
                }
                AppEvent::Osd(kind) => {
                    if let OsdKind::Volume { percent, muted } = kind {
                        if !matches!(self.active_slider, Some(ActiveSlider::MasterVol)) {
                            self.controls.master_vol = percent;
                            self.controls.master_muted = muted;
                            self.sync_panel_anim_targets(false);
                            if self.mode == IslandMode::Expanded
                                && !self.ui.settings.open
                                && self.ui.active_tab == PanelId::Home
                            {
                                self.sync_ui_anim_timer();
                                self.redraw();
                            }
                        }
                    }
                    self.show_osd(kind);
                }
                AppEvent::NotificationsSynced {
                    items,
                    new_arrivals,
                    icons,
                } => {
                    if self.notif_icons.len() > 128 {
                        self.notif_icons.clear();
                    }
                    for (k, v) in icons {
                        self.notif_icons.insert(k, v);
                    }
                    let visible: Vec<NotificationItem> = items
                        .into_iter()
                        .filter(|n| !self.notif_state.is_hidden(n.id))
                        .collect();
                    let was_empty_cursor = self.notif_last_read_id == 0;
                    if was_empty_cursor && new_arrivals.is_empty() {
                        if let Some(top) = visible.first() {
                            self.notif_last_read_id = top.id;
                        }
                    }
                    self.notifications = visible;

                    let fresh: Vec<NotificationItem> = new_arrivals
                        .into_iter()
                        .filter(|n| !self.notif_state.is_hidden(n.id))
                        .collect();
                    let viewing_notifs = self.mode == IslandMode::Expanded
                        && !self.ui.settings.open
                        && self.ui.active_tab == PanelId::Notifications;
                    if !fresh.is_empty() {
                        if viewing_notifs {
                            if let Some(top) = fresh.first() {
                                self.notif_last_read_id = self.notif_last_read_id.max(top.id);
                            }
                            self.notif_unread_count = 0;
                        } else {
                            self.notif_unread_count =
                                self.notif_unread_count.saturating_add(fresh.len());
                            if !self.in_game
                                && !self.overlay_blocking_island()
                                && self.controls.dnd != Some(true)
                            {
                                let top = &fresh[0];
                                if self.cfg.notif_sound {
                                    play_notification_chime();
                                }
                                self.show_osd(OsdKind::Notification {
                                    id: top.id,
                                    app_name: top.app_name.clone(),
                                    title: top.title.clone(),
                                    body: top.body.clone(),
                                });
                            }
                        }
                    }
                    if self.mode == IslandMode::Expanded && !self.ui.settings.open {
                        self.redraw();
                    }
                }
                AppEvent::SnipFinished => self.on_snip_finished(),
                AppEvent::DragHoverStart => {
                    self.ui.active_tab = PanelId::Shelf;
                    let shape = self.current_shape();
                    let pill_r = tab_pill_canvas_rect(shape, self.active_tab_index());
                    if self.mode != IslandMode::Expanded {
                        self.set_mode(IslandMode::Expanded, true);
                    } else {
                        let _ = self.visual.set_tab_pill(
                            &self.device,
                            true,
                            pill_r,
                            self.metrics.scale(),
                            self.cfg.motion,
                            true,
                        );
                        self.sync_sub_pill(false);
                        let _ = self.visual.animate_to_shape(
                            &self.device,
                            shape,
                            self.mode,
                            &self.theme,
                            self.metrics.scale(),
                            self.cfg.motion,
                            true,
                            true,
                            ContentTransition::SlideTab(1.0),
                        );
                        self.redraw();
                    }
                }
                AppEvent::FilesDropped(paths) => {
                    self.shelf.add_paths(&paths);
                    self.ui.active_tab = PanelId::Shelf;
                    if self.mode != IslandMode::Expanded {
                        self.set_mode(IslandMode::Expanded, true);
                    } else {
                        self.sync_sub_pill(false);
                        self.redraw();
                    }
                }
                AppEvent::MemoryUpdated => {
                    self.reload_memories();
                    if self.mode == IslandMode::Expanded && self.ui.active_tab == PanelId::Memory {
                        self.redraw();
                    }
                }
                AppEvent::MemoryOcrDone { memory_id, result } => {
                    let s = i18n::strings(self.cfg.language);
                    match result {
                        Ok(text) => {
                            let trimmed = text.trim();
                            if trimmed.is_empty() {
                                self.show_osd(OsdKind::Toast {
                                    title: s.ocr_empty.to_string(),
                                    subtitle: String::new(),
                                });
                            } else {
                                if let Some(id) = memory_id {
                                    let _ = self.memory_db.update_content_text(id, trimmed);
                                    self.reload_memories();
                                }
                                let _ = write_text_to_clipboard(trimmed, &self.self_copy_guard);
                                let preview: String = trimmed
                                    .split_whitespace()
                                    .collect::<Vec<_>>()
                                    .join(" ")
                                    .chars()
                                    .take(42)
                                    .collect();
                                self.show_osd(OsdKind::Toast {
                                    title: s.ocr_done.to_string(),
                                    subtitle: preview,
                                });
                            }
                        }
                        Err(err) => {
                            self.show_osd(OsdKind::Toast {
                                title: s.ocr_failed.to_string(),
                                subtitle: err.chars().take(42).collect(),
                            });
                        }
                    }
                }
                AppEvent::QuickSearchClosed => {
                    self.quick_search = None;
                    self.quick_search_closed_at = Some(Instant::now());
                }
                AppEvent::QuickSearchAskAi(q) => {
                    self.quick_search = None;
                    self.ui.ai_input.set_text(&q);
                    self.ui.ai_input.focused = true;
                    self.ui.memory_search.focused = false;
                    self.ui.active_tab = PanelId::Ai;
                    self.set_mode(IslandMode::Expanded, true);
                }
                AppEvent::QuickLookTrigger(raw_hwnd) => {
                    let ex_hwnd = HWND(raw_hwnd as *mut _);
                    if let Some(path) = quicklook::query_explorer_selected_path(ex_hwnd) {
                        if self.quicklook.as_ref().is_some_and(|ql| ql.path == path) {
                            self.quicklook = None;
                        } else {
                            self.quicklook = None;
                            if let Ok(ql) = QuickLookWindow::open(
                                &self.device,
                                self.bus.clone(),
                                self.self_copy_guard.clone(),
                                path,
                                self.cfg.language,
                                &self.theme,
                            ) {
                                self.quicklook = Some(ql);
                            }
                        }
                    }
                }
                AppEvent::QuickLookToggle | AppEvent::QuickLookClosed => {
                    self.quicklook = None;
                }
                AppEvent::AiStreamDelta {
                    stream_id,
                    thought,
                    text,
                } => {
                    if stream_id == self.ai_stream_id {
                        if let Some(last) = self.ai_messages.last_mut() {
                            if last.role == "assistant" {
                                last.thought.push_str(&thought);
                                last.text.push_str(&text);
                            }
                        }
                        self.ui
                            .ai_scroll
                            .set_immediate(self.ui.ai_scroll.max_offset() + 600.0);
                        save_chat_history(&self.data_dir, &self.ai_messages);
                        if self.mode == IslandMode::Expanded && self.ui.active_tab == PanelId::Ai {
                            self.redraw();
                        }
                    }
                }
                AppEvent::AiStreamDone {
                    stream_id,
                    error,
                    memories,
                } => {
                    if stream_id == self.ai_stream_id {
                        self.ai_streaming = false;
                        if let Some(last) = self.ai_messages.last_mut() {
                            if last.role == "assistant" {
                                if !memories.is_empty() {
                                    last.text = last.text.trim_end().to_string();
                                }
                                if let Some(err) = error {
                                    if last.text.is_empty() {
                                        last.text = format!("⚠ {err}");
                                    }
                                }
                            }
                        }
                        if !memories.is_empty() {
                            let mut first_saved = None;
                            for fact in &memories {
                                if matches!(append_memory_entry(&self.data_dir, fact), Ok(true))
                                    && first_saved.is_none()
                                {
                                    first_saved = Some(fact.clone());
                                }
                            }
                            if let Some(saved) = first_saved {
                                let s = i18n::strings(self.cfg.language);
                                self.show_osd(OsdKind::Toast {
                                    title: s.ai_memory_saved.to_string(),
                                    subtitle: saved,
                                });
                            }
                        }
                        save_chat_history(&self.data_dir, &self.ai_messages);
                        if self.mode == IslandMode::Expanded && self.ui.active_tab == PanelId::Ai {
                            self.redraw();
                        }
                    }
                }
                AppEvent::AiTestResult(res) => {
                    self.ui.settings.ai_testing = false;
                    let s = i18n::strings(self.cfg.language);
                    self.ui.settings.ai_status = Some(match res {
                        Ok(ms) => (true, format!("{} ({ms} ms)", s.settings_ai_test_ok)),
                        Err(e) => (false, e),
                    });
                    if self.mode == IslandMode::Expanded && self.ui.settings.open {
                        self.redraw();
                    }
                }
                AppEvent::OllamaDetected(models) => {
                    let manual = self.ollama_detect_manual;
                    self.ollama_detect_manual = false;
                    self.ollama_models = models;
                    let s = i18n::strings(self.cfg.language);
                    if self.ui.settings.open
                        && self.ui.settings.tab == SettingsTab::Ai
                        && self.cfg.ai.provider == AiProvider::Ollama
                    {
                        if let Some(first) = self.ollama_models.first() {
                            if self.ui.settings.model_field.text.trim().is_empty()
                                || self.ui.settings.model_field.text.trim() == "qwen2.5:7b"
                            {
                                self.ui.settings.model_field.set_text(first);
                            }
                            self.ui.settings.ai_status = Some((
                                true,
                                format!("{}: {first}", s.settings_ai_ollama_ready),
                            ));
                        } else if manual {
                            self.ui.settings.ai_status =
                                Some((false, s.settings_ai_ollama_missing.to_string()));
                        }
                    }
                    if self.mode == IslandMode::Expanded
                        && (self.ui.active_tab == PanelId::Ai || self.ui.settings.open)
                    {
                        self.redraw();
                    }
                }
                AppEvent::PilotStatusChanged(status) => {
                    self.pilot_status = status;
                    self.sync_ambient_timer();
                    self.redraw();
                }
                AppEvent::WeatherUpdated(res) => {
                    self.weather_loading = false;
                    if let Ok(snap) = res {
                        self.weather = Some(snap);
                    }
                    if self.mode == IslandMode::Collapsed
                        && self.cfg.idle_face == IdleFace::Tool
                        && self.cfg.pill_widget == config::PillWidget::Weather
                    {
                        self.redraw();
                    }
                }
                AppEvent::UpdateChecked(res) => {
                    self.ui.settings.update_state = match res {
                        Ok(UpdateCheckOutcome::UpToDate { latest }) => {
                            UpdateUiState::UpToDate(latest)
                        }
                        Ok(UpdateCheckOutcome::Available(upd)) => UpdateUiState::Available(upd),
                        Err(err) => UpdateUiState::Error(err),
                    };
                    if self.mode == IslandMode::Expanded && self.ui.settings.open {
                        self.redraw();
                    }
                }
                AppEvent::UpdateDownloadProgress(pct) => {
                    if let UpdateUiState::Downloading { percent, .. } =
                        &mut self.ui.settings.update_state
                    {
                        *percent = pct;
                        if self.mode == IslandMode::Expanded && self.ui.settings.open {
                            self.redraw();
                        }
                    }
                }
                AppEvent::UpdateDownloadFinished(res) => match res {
                    Ok(path) => match std::process::Command::new(&path)
                        .args(["/P", "/R"])
                        .spawn()
                    {
                        Ok(_) => unsafe { PostQuitMessage(0) },
                        Err(e) => {
                            self.ui.settings.update_state = UpdateUiState::Error(e.to_string());
                            if self.mode == IslandMode::Expanded && self.ui.settings.open {
                                self.redraw();
                            }
                        }
                    },
                    Err(err) => {
                        self.ui.settings.update_state = UpdateUiState::Error(err);
                        if self.mode == IslandMode::Expanded && self.ui.settings.open {
                            self.redraw();
                        }
                    }
                },
            }
        }
    }

    fn trigger_lyrics_fetch(&mut self) {
        self.lyrics_loading = true;
        fetch_lrclib_async(
            self.lyrics_key.clone(),
            self.music.artist.clone(),
            self.music.title.clone(),
            self.music.duration_ms / 1000,
            self.bus.clone(),
        );
    }

    fn handle_command(&mut self, cmd: AppCommand) {
        match cmd {
            AppCommand::OpenIsland(tab) => {
                if let Some(t) = tab {
                    self.ui.active_tab = t;
                }
                self.set_mode(IslandMode::Expanded, true);
            }
            AppCommand::CloseIsland => self.collapse_to_idle(true),
            AppCommand::ToggleIsland => {
                if self.mode == IslandMode::Expanded {
                    self.collapse_to_idle(true);
                } else {
                    self.set_mode(IslandMode::Expanded, true);
                }
            }
            AppCommand::SwitchTab(tab) => {
                self.ui.active_tab = tab;
                self.redraw();
            }
            AppCommand::ToggleIdleFace => self.handle_action(Action::ToggleIdleFace, 0.0, 0.0),
            AppCommand::OpenSettings => self.open_settings(SettingsTab::General),
            AppCommand::OpenSettingsAi => self.open_settings(SettingsTab::Ai),
            AppCommand::PreviewConfig(next) => self.preview_config(next),
            AppCommand::ApplyConfig(next) => self.apply_config(next),
            AppCommand::TestAiConnection(ai_cfg) => {
                let bus = self.bus.clone();
                std::thread::spawn(move || {
                    let res = test_connection(&ai_cfg);
                    bus.send(AppEvent::AiTestResult(res));
                });
            }
            AppCommand::ExportBackup => self.export_backup(),
            AppCommand::OpenDataFolder => self.open_data_folder(),
            AppCommand::StartSnip => self.start_snip(),
            AppCommand::OpenTimerBar => self.set_mode(IslandMode::TimerBar, true),
            AppCommand::ToggleQuickSearch => self.toggle_quick_search(),
            AppCommand::CloseQuickLook => self.quicklook = None,
            AppCommand::Quit => unsafe { PostQuitMessage(0) },
        }
    }

    /// Live in-memory preview during opacity slider drag (zero disk writes!).
    fn preview_config(&mut self, next: Config) {
        self.cfg = next.clamped();
        self.refresh_theme();
        self.redraw();
    }

    fn apply_config(&mut self, next: Config) {
        let old_shape = self.current_shape();
        let next = next.clamped();
        let autostart_changed = next.autostart != self.cfg.autostart;
        let accent_changed = next.accent_mode != self.cfg.accent_mode;
        let lang_changed = next.language != self.cfg.language;
        let qs_changed = next.quick_search_enabled != self.cfg.quick_search_enabled;
        let ql_changed = next.quicklook_enabled != self.cfg.quicklook_enabled;
        let takeover_changed = next.notif_takeover != self.cfg.notif_takeover;
        self.cfg = next;
        self.osd_enabled.store(self.cfg.osd_popups, Ordering::Release);
        if takeover_changed {
            crate::controls::dnd::set_native_toast_suppression(self.cfg.notif_takeover);
            self.controls_svc.send(ControlsAction::Refresh);
        }
        let _ = self.cfg.save_to(&self.data_dir);
        if autostart_changed {
            config::sync_autostart(self.cfg.autostart);
        }
        if qs_changed {
            register_hotkeys(self.hwnd, self.cfg.quick_search_enabled);
        }
        if ql_changed {
            self.quicklook_hook.set_enabled(self.cfg.quicklook_enabled);
            if !self.cfg.quicklook_enabled {
                self.quicklook = None;
            }
        }
        if accent_changed {
            self.accent_rgb = resolve_accent(&self.cfg);
        }
        self.sync_rhythm_flag();
        if !self.music.playing || !self.cfg.music_rhythm {
            self.ui.rhythm_level = 0.0;
            self.visual
                .animate_eyes_rhythm(&self.device, 0.0, 0.0, false, self.cfg.motion);
        }
        self.sync_lyrics_timer();
        self.refresh_theme();
        self.sync_eyes_visibility();
        let new_shape = self.current_shape();
        if new_shape != old_shape {
            let _ = self.visual.animate_to_shape(
                &self.device,
                new_shape,
                self.mode,
                &self.theme,
                self.metrics.scale(),
                self.cfg.motion,
                true,
                false,
                ContentTransition::None,
            );
        }
        self.sync_ambient_timer();
        self.sync_panel_anim_targets(false);
        if lang_changed {
            self.sync_sub_pill(false);
        }
        if self.ui.settings.open {
            self.ui.settings.sync_anim_targets(
                &self.cfg,
                self.cfg.motion == MotionProfile::Reduced,
            );
        }
        self.sync_ui_anim_timer();
        self.redraw();
    }

    fn refresh_theme(&mut self) {
        self.theme = Theme::resolve(&self.cfg, winver::blur_behind(), self.accent_rgb);
        let _ = self.visual.apply_theme(&self.device, &self.theme, self.mode);
    }

    fn open_settings(&mut self, tab: SettingsTab) {
        let was_open = self.ui.settings.open;
        let prev_tab = self.ui.settings.tab;
        if !was_open {
            self.ui.settings.sync_ai_fields(&self.cfg.ai);
            self.ui.settings.weather_city_field.set_text(&self.cfg.weather_city);
            self.ui.settings.tab = tab;
            self.ui.settings.sync_anim_targets(&self.cfg, true);
        } else {
            self.ui.settings.tab = tab;
        }
        self.ui.settings.open = true;
        self.ui.controls_anim.set_audio_picker(None, true);
        self.ui.controls_anim.set_lyrics_stage(false, true);
        self.ui.settings.scroll.offset = 0.0;
        self.ui.settings.scroll_target = 0.0;
        self.ui.settings.backup_note = false;
        self.ui.settings.focused_ai = None;
        self.ui.settings.focused_weather_city = false;
        self.ui.ai_input.focused = false;
        self.ui.memory_search.focused = false;
        self.ui.hovered_action = None;
        self.ui.hovered_memory_id = None;
        self.ui.hovered_shelf_idx = None;
        if tab == SettingsTab::Ai {
            self.maybe_probe_ollama(false);
        }
        if self.mode != IslandMode::Expanded {
            self.set_mode(IslandMode::Expanded, true);
        } else {
            let shape = self.current_shape();
            let pill_r = tab_pill_canvas_rect(shape, self.active_tab_index());
            let _ = self.visual.set_tab_pill(
                &self.device,
                false,
                pill_r,
                self.metrics.scale(),
                self.cfg.motion,
                false,
            );
            self.sync_sub_pill(was_open && prev_tab != tab);
            self.sync_ui_anim_timer();
            self.redraw();
            let _ = self.visual.animate_to_shape(
                &self.device,
                shape,
                self.mode,
                &self.theme,
                self.metrics.scale(),
                self.cfg.motion,
                true,
                false,
                ContentTransition::SlideTab(1.0),
            );
        }
    }

    fn close_settings(&mut self) {
        if !self.ui.settings.open {
            return;
        }
        self.ui.settings.open = false;
        self.ui.settings.focused_ai = None;
        self.ui.settings.focused_weather_city = false;
        self.ui.hovered_action = None;
        self.sync_ui_anim_timer();
        let shape = self.current_shape();
        let pill_r = tab_pill_canvas_rect(shape, self.active_tab_index());
        let _ = self.visual.set_tab_pill(
            &self.device,
            self.mode == IslandMode::Expanded,
            pill_r,
            self.metrics.scale(),
            self.cfg.motion,
            false,
        );
        self.sync_sub_pill(false);
        self.redraw();
        let _ = self.visual.animate_to_shape(
            &self.device,
            shape,
            self.mode,
            &self.theme,
            self.metrics.scale(),
            self.cfg.motion,
            true,
            false,
            ContentTransition::SlideTab(-1.0),
        );
    }

    fn export_backup(&mut self) {
        let out = self.data_dir.join("backup.json");
        if config::export_backup(&self.cfg, &out).is_ok() {
            self.ui.settings.backup_note = true;
            self.redraw();
        }
    }

    fn maybe_probe_ollama(&mut self, force: bool) {
        if force || !self.ollama_probed {
            self.ollama_probed = true;
            detect_ollama_async(self.bus.clone());
        }
    }

    fn apply_ai_preset_to_settings(&mut self, id: u8) {
        let Some(preset) = preset_by_id(id) else {
            return;
        };
        self.cfg.ai.provider = preset.provider;
        self.ui.settings.url_field.set_text(preset.base_url);
        let model = if preset.provider == AiProvider::Ollama {
            self.ollama_models
                .first()
                .map(|s| s.as_str())
                .unwrap_or(preset.model)
        } else {
            preset.model
        };
        self.ui.settings.model_field.set_text(model);
        self.ui.settings.ai_status = None;
        self.ui
            .settings
            .sync_anim_targets(&self.cfg, self.cfg.motion == MotionProfile::Reduced);
        self.sync_ui_anim_timer();
        if preset.provider == AiProvider::Ollama {
            self.ui.settings.focused_ai = None;
            self.ollama_detect_manual = true;
            self.maybe_probe_ollama(true);
        } else {
            self.ui.settings.focused_ai = Some(SettingsAiField::ApiKey);
            self.ui.caret_visible = true;
            unsafe {
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
    }

    fn open_url(&self, url: &str) {
        let mut wide: Vec<u16> = url.encode_utf16().collect();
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

    fn open_prompts_folder(&self) {
        ensure_default_prompts(&self.data_dir);
        let dir = prompts_dir(&self.data_dir);
        let mut wide: Vec<u16> = dir.to_string_lossy().encode_utf16().collect();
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

    fn toggle_quick_search(&mut self) {
        if self.quick_search.is_some() {
            self.quick_search = None;
            self.quick_search_closed_at = None;
            return;
        }
        if self
            .quick_search_closed_at
            .take()
            .is_some_and(|t| t.elapsed().as_millis() < 320)
        {
            return;
        }
        if self.mode == IslandMode::Expanded {
            self.collapse_to_idle(true);
        }
        if let Ok(qs) = QuickSearchWindow::open(
            &self.device,
            self.bus.clone(),
            self.memory_db.clone(),
            self.self_copy_guard.clone(),
            self.app_index.clone(),
            self.shelf.items.clone(),
            self.cfg.clone(),
            self.theme,
        ) {
            self.quick_search = Some(qs);
        }
    }

    fn start_snip(&mut self) {
        if self.snip_active || snip::is_snip_active() {
            return;
        }
        if self.mode == IslandMode::Expanded {
            self.collapse_to_idle(false);
        }
        self.quick_search = None;
        self.quicklook = None;
        self.snip_active = true;
        set_click_through(self.hwnd, true);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        snip::start_region_snip(
            self.memory_db.clone(),
            self.self_copy_guard.clone(),
            self.bus.clone(),
            self.cfg.language,
        );
    }

    fn on_snip_finished(&mut self) {
        if !self.snip_active {
            return;
        }
        self.snip_active = false;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        if !self.in_game {
            ensure_topmost(self.hwnd);
        }
    }

    fn reload_memories(&mut self) {
        let q = self.ui.memory_search.text.trim();
        let q_opt = if q.is_empty() { None } else { Some(q) };
        self.memory_items = self
            .memory_db
            .list_memories(q_opt, self.memory_filter, 50)
            .unwrap_or_default();
        self.refresh_memory_thumbs();
    }

    fn resolve_memory_image_path(&self, item: &MemoryItem) -> Option<PathBuf> {
        for raw in [item.file_path.as_deref(), item.thumb_path.as_deref()]
            .into_iter()
            .flatten()
        {
            let direct = PathBuf::from(raw);
            if direct.exists() {
                return Some(direct);
            }
            let joined = self.data_dir.join(raw);
            if joined.exists() {
                return Some(joined);
            }
        }
        None
    }

    fn resolve_memory_thumb_path(&self, item: &MemoryItem) -> Option<PathBuf> {
        for raw in [item.thumb_path.as_deref(), item.file_path.as_deref()]
            .into_iter()
            .flatten()
        {
            let direct = PathBuf::from(raw);
            if direct.exists() {
                return Some(direct);
            }
            let joined = self.data_dir.join(raw);
            if joined.exists() {
                return Some(joined);
            }
        }
        None
    }

    fn refresh_memory_thumbs(&mut self) {
        let mut loaded = 0usize;
        for item in self.memory_items.iter().take(24) {
            if self.memory_thumbs.contains_key(&item.id) {
                continue;
            }
            if let Some(p) = self.resolve_memory_thumb_path(item) {
                if let Some(img) = decode_image_file(&p, Some(160)) {
                    self.memory_thumbs.insert(item.id, img);
                    loaded += 1;
                    if loaded >= 8 {
                        break;
                    }
                }
            }
        }
        if self.memory_thumbs.len() > 32 {
            let keep: std::collections::HashSet<i64> =
                self.memory_items.iter().take(24).map(|i| i.id).collect();
            self.memory_thumbs.retain(|id, _| keep.contains(id));
        }
    }

    fn open_memory_item(&mut self, id: i64) {
        let s = i18n::strings(self.cfg.language);
        let Ok(item) = self.memory_db.get_by_id(id) else {
            return;
        };
        let is_img = item.kind == "screenshot" || item.kind == "clipboard_image";
        if is_img {
            if let Some(path) = self.resolve_memory_image_path(&item) {
                if self.mode == IslandMode::Expanded {
                    self.collapse_to_idle(true);
                }
                self.quicklook = None;
                match QuickLookWindow::open(
                    &self.device,
                    self.bus.clone(),
                    self.self_copy_guard.clone(),
                    path.clone(),
                    self.cfg.language,
                    &self.theme,
                ) {
                    Ok(ql) => {
                        self.quicklook = Some(ql);
                    }
                    Err(_) => {
                        let mut wide: Vec<u16> =
                            path.to_string_lossy().encode_utf16().collect();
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
                }
            } else {
                self.show_osd(OsdKind::Toast {
                    title: s.memory_image_missing.to_string(),
                    subtitle: String::new(),
                });
            }
        } else {
            if self.ui.expanded_memory_id == Some(id) && self.ui.memory_expand_open {
                self.ui.memory_expand_open = false;
                self.ui.memory_expand_spring.set_target(0.0);
                if self.cfg.motion == MotionProfile::Reduced {
                    self.ui.memory_expand_spring.snap();
                    self.ui.expanded_memory_id = None;
                }
            } else {
                self.ui.expanded_memory_id = Some(id);
                self.ui.memory_expand_open = true;
                self.ui.memory_expand_spring = Spring::new(0.0);
                self.ui.memory_expand_spring.set_target(1.0);
                if self.cfg.motion == MotionProfile::Reduced {
                    self.ui.memory_expand_spring.snap();
                }
            }
            self.sync_ui_anim_timer();
            self.redraw();
        }
    }

    fn open_memory_quicklook(&mut self, id: i64) {
        let Ok(item) = self.memory_db.get_by_id(id) else {
            return;
        };
        let is_img = item.kind == "screenshot" || item.kind == "clipboard_image";
        if is_img {
            self.open_memory_item(id);
            return;
        }
        let text = item.content_text.unwrap_or_default();
        let meta = match self.cfg.language {
            config::Lang::Zh => format!("{} 字", text.chars().count()),
            config::Lang::En => format!("{} chars", text.chars().count()),
        };
        if self.mode == IslandMode::Expanded {
            self.collapse_to_idle(true);
        }
        self.quicklook = None;
        if let Ok(ql) = QuickLookWindow::open_text(
            &self.device,
            self.bus.clone(),
            self.self_copy_guard.clone(),
            item.app_name,
            meta,
            text,
            self.cfg.language,
            &self.theme,
        ) {
            self.quicklook = Some(ql);
        }
    }

    fn copy_memory_item(&mut self, id: i64) {
        let s = i18n::strings(self.cfg.language);
        let Ok(item) = self.memory_db.get_by_id(id) else {
            return;
        };
        let is_img = item.kind == "screenshot" || item.kind == "clipboard_image";
        if is_img {
            if let Some(p) = self.resolve_memory_image_path(&item) {
                if let Some(img) = decode_image_file(&p, None) {
                    if write_image_to_clipboard(&img, &self.self_copy_guard).is_ok() {
                        self.show_osd(OsdKind::Toast {
                            title: s.snip_copied.to_string(),
                            subtitle: format!("{}×{}", img.width, img.height),
                        });
                    }
                }
            } else {
                self.show_osd(OsdKind::Toast {
                    title: s.memory_image_missing.to_string(),
                    subtitle: String::new(),
                });
            }
        } else if let Some(txt) = &item.content_text {
            if write_text_to_clipboard(txt, &self.self_copy_guard).is_ok() {
                self.show_osd(OsdKind::Toast {
                    title: s.memory_copy.to_string(),
                    subtitle: txt
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(36)
                        .collect(),
                });
            }
        }
    }

    fn ocr_memory_item(&mut self, id: i64) {
        let s = i18n::strings(self.cfg.language);
        let Ok(item) = self.memory_db.get_by_id(id) else {
            return;
        };
        let Some(path) = self.resolve_memory_image_path(&item) else {
            self.show_osd(OsdKind::Toast {
                title: s.memory_image_missing.to_string(),
                subtitle: String::new(),
            });
            return;
        };
        let bus = self.bus.clone();
        self.show_osd(OsdKind::Toast {
            title: s.ocr_running.to_string(),
            subtitle: String::new(),
        });
        std::thread::spawn(move || {
            let res = ocr::run_ocr_on_file(&path);
            bus.send(AppEvent::MemoryOcrDone {
                memory_id: Some(id),
                result: res,
            });
        });
    }

    fn pin_memory_item(&mut self, id: i64) {
        let s = i18n::strings(self.cfg.language);
        let Ok(item) = self.memory_db.get_by_id(id) else {
            return;
        };
        if let Some(p) = self.resolve_memory_image_path(&item) {
            if let Some(img) = decode_image_file(&p, None) {
                pin::spawn_pin_window(
                    img,
                    None,
                    self.self_copy_guard.clone(),
                    self.bus.clone(),
                    self.cfg.language,
                );
            }
        } else {
            self.show_osd(OsdKind::Toast {
                title: s.memory_image_missing.to_string(),
                subtitle: String::new(),
            });
        }
    }

    fn ask_ai_memory_item(&mut self, id: i64) {
        let Ok(item) = self.memory_db.get_by_id(id) else {
            return;
        };
        let is_img = item.kind == "screenshot" || item.kind == "clipboard_image";
        if is_img {
            if let Some(p) = self.resolve_memory_image_path(&item) {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "image.png".into());
                self.ai_attachment = Some(AiAttachment::Image {
                    label: name,
                    path: p,
                });
            }
        } else if let Some(txt) = item.content_text {
            self.ui.ai_input.set_text(&txt);
        }
        self.ui.active_tab = PanelId::Ai;
        let shape = self.current_shape();
        let pill_r = tab_pill_canvas_rect(shape, self.active_tab_index());
        let _ = self.visual.set_tab_pill(
            &self.device,
            self.mode == IslandMode::Expanded && !self.ui.settings.open,
            pill_r,
            self.metrics.scale(),
            self.cfg.motion,
            true,
        );
        self.sync_sub_pill(false);
        let _ = self.visual.animate_to_shape(
            &self.device,
            shape,
            self.mode,
            &self.theme,
            self.metrics.scale(),
            self.cfg.motion,
            true,
            false,
            ContentTransition::SlideTab(1.0),
        );
        self.redraw();
    }

    fn submit_ai_input(&mut self) {
        let raw = self.ui.ai_input.text.trim().to_string();
        if raw.is_empty() && self.ai_attachment.is_none() {
            return;
        }

        // Route App Pilot directives through 1-time confirmation gate.
        if self.ui.ai_pilot_mode || raw.starts_with("/pilot ") {
            let plan = parse_pilot_request(&raw);
            self.ui.ai_input.clear();
            self.pilot_status = PilotStatus::AwaitingApproval(plan);
            self.redraw();
            return;
        }

        // Local slash commands (`/remember`, `/skills`, `/<skill>`)
        let active_skill: Option<(String, String)>;
        let effective_raw: String;
        match parse_slash_command(&raw, &self.data_dir) {
            SlashCommand::Remember(fact) => {
                let s = i18n::strings(self.cfg.language);
                self.ui.ai_input.clear();
                self.ai_messages.push(ChatMessage {
                    role: "user".into(),
                    text: raw.clone(),
                    thought: String::new(),
                    thought_expanded: false,
                    attachment_label: None,
                    image_jpeg_b64: None,
                });
                let reply = if fact.trim().is_empty() {
                    match self.cfg.language {
                        config::Lang::Zh => "用法：/remember 一句话内容（例如：/remember 我常用 Rust 和 Windows 11）".to_string(),
                        config::Lang::En => "Usage: /remember <fact> (e.g. /remember I prefer concise Rust answers)".to_string(),
                    }
                } else {
                    match append_memory_entry(&self.data_dir, &fact) {
                        Ok(true) => {
                            self.show_osd(OsdKind::Toast {
                                title: s.ai_memory_saved.to_string(),
                                subtitle: fact.clone(),
                            });
                            format!("✓ {}：{fact}", s.ai_memory_saved)
                        }
                        Ok(false) => format!("• {}：{fact}", s.ai_memory_exists),
                        Err(e) => format!("⚠ {e}"),
                    }
                };
                self.ai_messages.push(ChatMessage {
                    role: "assistant".into(),
                    text: reply,
                    thought: String::new(),
                    thought_expanded: false,
                    attachment_label: None,
                    image_jpeg_b64: None,
                });
                save_chat_history(&self.data_dir, &self.ai_messages);
                self.ui
                    .ai_scroll
                    .set_immediate(self.ui.ai_scroll.max_offset() + 600.0);
                self.redraw();
                return;
            }
            SlashCommand::ListSkills => {
                let s = i18n::strings(self.cfg.language);
                self.ui.ai_input.clear();
                let skills = list_skills(&self.data_dir);
                let mut reply = if skills.is_empty() {
                    s.ai_skills_empty.to_string()
                } else {
                    let mut out = format!("{}\n", s.ai_skills_header);
                    for (slug, summary) in skills {
                        if summary.is_empty() {
                            out.push_str(&format!("- /{slug}\n"));
                        } else {
                            out.push_str(&format!("- /{slug} — {summary}\n"));
                        }
                    }
                    out.push_str(&format!(
                        "\n/remember <内容>  ·  {}",
                        prompts_dir(&self.data_dir).display()
                    ));
                    out
                };
                reply = reply.trim_end().to_string();
                self.ai_messages.push(ChatMessage {
                    role: "user".into(),
                    text: raw,
                    thought: String::new(),
                    thought_expanded: false,
                    attachment_label: None,
                    image_jpeg_b64: None,
                });
                self.ai_messages.push(ChatMessage {
                    role: "assistant".into(),
                    text: reply,
                    thought: String::new(),
                    thought_expanded: false,
                    attachment_label: None,
                    image_jpeg_b64: None,
                });
                save_chat_history(&self.data_dir, &self.ai_messages);
                self.ui
                    .ai_scroll
                    .set_immediate(self.ui.ai_scroll.max_offset() + 600.0);
                self.redraw();
                return;
            }
            SlashCommand::Skill {
                name,
                body,
                user_prompt,
            } => {
                effective_raw = if user_prompt.is_empty() && self.ai_attachment.is_some() {
                    match self.cfg.language {
                        config::Lang::Zh => "请按当前技能要求处理附件内容。".to_string(),
                        config::Lang::En => "Process the attached context with the active skill.".to_string(),
                    }
                } else if user_prompt.is_empty() {
                    raw.clone()
                } else {
                    user_prompt
                };
                active_skill = Some((name, body));
            }
            SlashCommand::None => {
                effective_raw = raw;
                active_skill = None;
            }
        }

        if self.ai_streaming {
            return;
        }
        if !self.cfg.ai.is_ready() {
            let s = i18n::strings(self.cfg.language);
            self.show_osd(OsdKind::Toast {
                title: s.ai_config_btn.to_string(),
                subtitle: s.ai_config_needed.to_string(),
            });
            return;
        }

        let mut prompt = effective_raw;
        let mut att_label = None;
        let mut image_b64 = None;
        if let Some(att) = self.ai_attachment.take() {
            att_label = Some(att.label().to_string());
            match att {
                AiAttachment::Text { content, .. } => {
                    prompt = if prompt.is_empty() {
                        content
                    } else {
                        format!("{prompt}\n\n[Clipboard]\n{content}")
                    };
                }
                AiAttachment::File { path, .. } => {
                    let excerpt = std::fs::read(&path)
                        .ok()
                        .map(|b| {
                            let lim = b.len().min(8192);
                            String::from_utf8_lossy(&b[..lim]).into_owned()
                        })
                        .unwrap_or_default();
                    prompt = format!("{prompt}\n\n[File: {}]\n{excerpt}", path.display());
                }
                AiAttachment::Image { path, .. } => {
                    if let Some(img) = decode_image_file(&path, Some(1024)) {
                        image_b64 = encode_jpeg_b64(&img, &self.data_dir, 1024);
                    }
                    if prompt.is_empty() {
                        prompt = "Please describe or analyze this image.".to_string();
                    }
                }
            }
        }

        self.ui.ai_input.clear();
        self.refresh_ai_slash_candidates();
        self.ai_messages.push(ChatMessage {
            role: "user".into(),
            text: prompt,
            thought: String::new(),
            thought_expanded: false,
            attachment_label: att_label,
            image_jpeg_b64: image_b64,
        });
        save_chat_history(&self.data_dir, &self.ai_messages);
        self.ai_messages.push(ChatMessage {
            role: "assistant".into(),
            text: String::new(),
            thought: String::new(),
            thought_expanded: false,
            attachment_label: None,
            image_jpeg_b64: None,
        });

        self.ai_stream_id = self.ai_stream_id.wrapping_add(1);
        let sid = self.ai_stream_id;
        let cancel = Arc::new(AtomicBool::new(false));
        self.ai_cancel = cancel.clone();
        self.ai_streaming = true;

        let history: Vec<ChatMessage> = self.ai_messages[..self.ai_messages.len() - 1]
            .iter()
            .rev()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();

        let sys_prompt = compose_chat_system_prompt(
            &self.data_dir,
            self.cfg.language,
            active_skill
                .as_ref()
                .map(|(n, b)| (n.as_str(), b.as_str())),
        );
        stream_chat_turn(
            self.cfg.ai.clone(),
            sys_prompt,
            history,
            self.cfg.ai.web_search,
            sid,
            cancel,
            self.bus.clone(),
        );
        self.redraw();
    }

    fn redraw(&mut self) {
        let shape = self.current_shape();
        let scale = self.metrics.scale();
        let dpi = scale * 96.0;
        let music_pos_ms = self.music.interpolated_pos_ms(now_epoch_ms());
        let mut recorded_hits = Vec::new();
        let mut recorded_caret = None;

        let data = IslandRenderData {
            music: &self.music,
            music_pos_ms,
            album_color: self.album_color,
            lyrics: &self.lyrics,
            lyrics_loading: self.lyrics_loading,
            controls: &self.controls,
            shelf_items: &self.shelf.items,
            memory_items: &self.memory_items,
            memory_filter: self.memory_filter,
            memory_thumbs: &self.memory_thumbs,
            ai_messages: &self.ai_messages,
            ai_streaming: self.ai_streaming,
            ai_attachment_label: self.ai_attachment.as_ref().map(|a| a.label()),
            pilot_status: &self.pilot_status,
            ollama_models: &self.ollama_models,
            vitals: &self.vitals,
            weather: self.weather.as_ref(),
            weather_loading: self.weather_loading,
            timer: &self.timer,
            notifications: &self.notifications,
            notif_icons: &self.notif_icons,
            notif_unread_count: self.notif_unread_count,
            notif_last_read_id: self.notif_last_read_id,
        };

        let hovered = self.ui.hovered_action;
        let draw_res = self.device.draw_surface(&self.visual.surface, dpi, |dc, _dw| {
            let mut p = Painter::new(dc, &self.device, scale, hovered);
            draw_island(&mut p, self.mode, shape, &self.cfg, &self.theme, &mut self.ui, &data);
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

impl Drop for App {
    fn drop(&mut self) {
        self.ai_cancel.store(true, Ordering::Release);
        self.pilot_ctrl.stop();
        unregister_hotkeys(self.hwnd);
        pin::close_all_pins();
        self.quicklook = None;
        self.quick_search = None;
        crate::controls::dnd::restore_native_toast_suppression_if_active();
        self.workers_stop.store(true, Ordering::Release);
        revoke_drop_target(self.hwnd);
    }
}

fn resolve_accent(cfg: &Config) -> (u8, u8, u8) {
    match cfg.accent_mode {
        AccentMode::Cyan => (245, 245, 247),
        AccentMode::Windows => winver::windows_accent_rgb(),
        AccentMode::Wallpaper => {
            winver::wallpaper_accent_rgb().unwrap_or_else(winver::windows_accent_rgb)
        }
    }
}
