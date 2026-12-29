//! Independent lightweight native Direct2D + Composition Settings window (`General` / `AI Model`).
//! Completely destroyed when closed so it consumes 0 RAM while idle.

use std::ffi::c_void;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBitmapInterpolationMode, CompositionColorBrush, CompositionDrawingSurface,
    CompositionStretch, ContainerVisual,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_BACK, VK_CONTROL, VK_DELETE, VK_END,
    VK_HOME, VK_LEFT, VK_RIGHT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW, IsIconic,
    KillTimer, LoadCursorW, RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, IDC_ARROW, SWP_NOZORDER,
    SW_RESTORE, SW_SHOW, WM_CAPTURECHANGED, WM_CHAR, WM_DESTROY, WM_IME_STARTCOMPOSITION,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_TIMER, WNDCLASSW, WS_CAPTION,
    WS_EX_NOREDIRECTIONBITMAP, WS_MINIMIZEBOX, WS_SYSMENU,
};
use windows_core::{w, Interface, PCWSTR};
use windows_numerics::Vector2;

use crate::config::{AccentMode, AiProvider, Backdrop, Config, IdleFace, Lang, MotionProfile, OpenTrigger, Rgba, Theme};
use crate::events::{AppCommand, AppEvent, EventBus};
use crate::i18n;
use crate::memory::media::read_clipboard_text;
use crate::presence::{primary_monitor_metrics, RectF};
use crate::render::device::{to_winrt_color, RenderDevice};
use crate::ui::{Action, HitRegion, Painter, TextAlign, TextField};
use crate::window::update_ime_position;

const WIN_W_DIP: f32 = 520.0;
const WIN_H_DIP: f32 = 704.0;
const CLASS_NAME: PCWSTR = w!("BuddySettingsWindowClass");
const TIMER_CARET: usize = 1;
const VK_V: u32 = 0x56;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Ai,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AiField {
    BaseUrl,
    ApiKey,
    Model,
}

#[derive(Clone, Copy, Debug)]
enum LocalHit {
    Tab(SettingsTab),
    Provider(AiProvider),
    FocusField(AiField),
    PasteField(AiField),
    ToggleAiWeb,
    ToggleAiThink,
    TestAi,
    SaveAi,
}

struct SettingsCtx {
    bus: EventBus,
    device: RenderDevice,
    surface: CompositionDrawingSurface,
    bg_brush: CompositionColorBrush,
    theme: Theme,
    hits: Vec<HitRegion>,
    local_hits: Vec<(RectF, LocalHit)>,
    scale: f32,
    cfg: Config,
    tab: SettingsTab,
    slider_rect: RectF,
    dragging_opacity: bool,
    backup_note: bool,
    // AI tab editor state
    url_field: TextField,
    key_field: TextField,
    model_field: TextField,
    focused_ai: Option<AiField>,
    caret_visible: bool,
    caret_rect: Option<RectF>,
    pending_surrogate: Option<u16>,
    ai_status: Option<(bool, String)>,
    ai_testing: bool,
}

pub struct SettingsWindow {
    hwnd: HWND,
    _target: DesktopWindowTarget,
    _root: ContainerVisual,
    ctx: Box<SettingsCtx>,
}

impl SettingsWindow {
    pub fn open(
        device: &RenderDevice,
        bus: EventBus,
        cfg: Config,
        theme: &Theme,
        initial_tab: SettingsTab,
    ) -> windows_core::Result<Self> {
        let m = primary_monitor_metrics();
        let scale = m.scale();
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let ex_style = WS_EX_NOREDIRECTIONBITMAP;
        let mut wr = RECT {
            left: 0,
            top: 0,
            right: (WIN_W_DIP * scale).round() as i32,
            bottom: (WIN_H_DIP * scale).round() as i32,
        };
        let _ = unsafe { AdjustWindowRectExForDpi(&mut wr, style, false, ex_style, m.dpi) };
        let outer_w = wr.right - wr.left;
        let outer_h = wr.bottom - wr.top;
        let min_y = m.work_y + (264.0 * scale).round() as i32;
        let x = m.work_x + ((m.work_w - outer_w) / 2).max(0);
        let max_y = (m.work_y + m.work_h - outer_h - 12).max(m.work_y + 12);
        let y = (m.work_y + (m.work_h - outer_h) / 2).max(min_y).min(max_y);

        let hwnd = unsafe {
            let hinst = GetModuleHandleW(None)?;
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(settings_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let title = i18n::strings(cfg.language).settings_title;
            let mut title_w: Vec<u16> = title.encode_utf16().collect();
            title_w.push(0);

            CreateWindowExW(
                ex_style,
                CLASS_NAME,
                PCWSTR(title_w.as_ptr()),
                style,
                x,
                y,
                outer_w,
                outer_h,
                None,
                None,
                Some(hinst.into()),
                None,
            )?
        };

        unsafe {
            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }

        let actual_dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
        let actual_scale = actual_dpi as f32 / 96.0;
        if actual_dpi != m.dpi {
            let mut rwr = RECT {
                left: 0,
                top: 0,
                right: (WIN_W_DIP * actual_scale).round() as i32,
                bottom: (WIN_H_DIP * actual_scale).round() as i32,
            };
            let _ =
                unsafe { AdjustWindowRectExForDpi(&mut rwr, style, false, ex_style, actual_dpi) };
            let rw = rwr.right - rwr.left;
            let rh = rwr.bottom - rwr.top;
            let r_min_y = m.work_y + (264.0 * actual_scale).round() as i32;
            let r_max_y = (m.work_y + m.work_h - rh - 12).max(m.work_y + 12);
            let rx = m.work_x + ((m.work_w - rw) / 2).max(0);
            let ry = (m.work_y + (m.work_h - rh) / 2).max(r_min_y).min(r_max_y);
            let _ = unsafe { SetWindowPos(hwnd, None, rx, ry, rw, rh, SWP_NOZORDER) };
        }

        let mut cr = RECT::default();
        let _ = unsafe { GetClientRect(hwnd, &mut cr) };
        let surf_w = (cr.right - cr.left).max(1) as f32;
        let surf_h = (cr.bottom - cr.top).max(1) as f32;

        let c = &device.compositor;
        let interop: ICompositorDesktopInterop = c.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };
        let root = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        target.SetRoot(&root)?;

        let bg_brush = c.CreateColorBrush()?;
        let bg_vis = c.CreateSpriteVisual()?;
        bg_vis.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        bg_vis.SetBrush(&bg_brush)?;

        let surface = device.create_surface(surf_w, surf_h)?;
        let content_brush = c.CreateSurfaceBrushWithSurface(&surface)?;
        content_brush.SetStretch(CompositionStretch::None)?;
        content_brush.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::Linear)?;
        let content_vis = c.CreateSpriteVisual()?;
        content_vis.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        content_vis.SetBrush(&content_brush)?;

        let kids = root.Children()?;
        kids.InsertAtTop(&bg_vis)?;
        kids.InsertAtTop(&content_vis)?;

        let mut url_field = TextField::default();
        url_field.set_text(&cfg.ai.base_url);
        let mut key_field = TextField::default();
        key_field.set_text(&cfg.ai.api_key);
        let mut model_field = TextField::default();
        model_field.set_text(&cfg.ai.model);

        let mut ctx = Box::new(SettingsCtx {
            bus,
            device: device.clone(),
            surface,
            bg_brush,
            theme: *theme,
            hits: Vec::new(),
            local_hits: Vec::new(),
            scale: actual_scale,
            cfg,
            tab: initial_tab,
            slider_rect: RectF::new(0.0, 0.0, 0.0, 0.0),
            dragging_opacity: false,
            backup_note: false,
            url_field,
            key_field,
            model_field,
            focused_ai: None,
            caret_visible: true,
            caret_rect: None,
            pending_surrogate: None,
            ai_status: None,
            ai_testing: false,
        });
        ctx.redraw();

        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *ctx as *mut SettingsCtx as isize);
            let _ = SetTimer(Some(hwnd), TIMER_CARET, 530, None);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(Self {
            hwnd,
            _target: target,
            _root: root,
            ctx,
        })
    }

    pub fn bring_to_front(&self) {
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn switch_tab(&mut self, tab: SettingsTab) {
        self.ctx.tab = tab;
        self.ctx.focused_ai = None;
        self.ctx.redraw();
    }

    pub fn sync_config(&mut self, _device: &RenderDevice, cfg: &Config, theme: &Theme) {
        self.ctx.cfg = cfg.clone();
        self.ctx.theme = *theme;
        if self.ctx.focused_ai.is_none() {
            self.ctx.url_field.set_text(&cfg.ai.base_url);
            self.ctx.key_field.set_text(&cfg.ai.api_key);
            self.ctx.model_field.set_text(&cfg.ai.model);
        }
        self.ctx.redraw();
    }

    pub fn mark_backup_ok(&mut self, _device: &RenderDevice, theme: &Theme) {
        self.ctx.theme = *theme;
        self.ctx.backup_note = true;
        self.ctx.redraw();
    }

    pub fn set_ai_test_result(&mut self, res: Result<u64, String>) {
        self.ctx.ai_testing = false;
        let s = i18n::strings(self.ctx.cfg.language);
        self.ctx.ai_status = Some(match res {
            Ok(ms) => (true, format!("{} ({ms} ms)", s.settings_ai_test_ok)),
            Err(err) => (false, err.chars().take(72).collect()),
        });
        self.ctx.redraw();
    }
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CARET);
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn mask_secret(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        String::new()
    } else if chars.len() <= 8 {
        "•".repeat(chars.len())
    } else {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}••••{tail}")
    }
}

impl SettingsCtx {
    fn active_field_mut(&mut self) -> Option<&mut TextField> {
        match self.focused_ai? {
            AiField::BaseUrl => Some(&mut self.url_field),
            AiField::ApiKey => Some(&mut self.key_field),
            AiField::Model => Some(&mut self.model_field),
        }
    }

    fn current_ai_config(&self) -> crate::config::AiConfig {
        let mut ai = self.cfg.ai.clone();
        ai.base_url = self.url_field.text.trim().to_string();
        ai.api_key = self.key_field.text.trim().to_string();
        ai.model = self.model_field.text.trim().to_string();
        ai
    }

    fn redraw(&mut self) {
        let _ = self
            .bg_brush
            .SetColor(to_winrt_color(Rgba::rgba8(14, 15, 19, 1.0)));

        let cfg = self.cfg.clone();
        let theme = self.theme;
        let tab = self.tab;
        let backup_note = self.backup_note;
        let dpi = self.scale * 96.0;
        let mut hits = Vec::new();
        let mut local_hits = Vec::new();
        let mut slider_r = RectF::new(0.0, 0.0, 0.0, 0.0);
        let mut caret_rect = None;

        let _ = self.device.draw_surface(&self.surface, dpi, |dc, _dwrite| {
            let mut p = Painter::new(dc, &self.device, self.scale, None);
            let s = i18n::strings(cfg.language);
            let x = 22.0;
            let w = WIN_W_DIP - 44.0;
            let mut y = 14.0;

            // Header + 2-tab switch
            p.text(
                RectF::new(x, y, 220.0, 30.0),
                s.settings_title,
                18.0,
                650,
                theme.text_primary,
                TextAlign::Left,
            );
            let tab_w = 188.0;
            let tx = x + w - tab_w;
            p.fill_round_rect(RectF::new(tx, y + 1.0, tab_w, 28.0), 14.0, theme.card);
            for (i, (label, t)) in [
                (s.settings_tab_general, SettingsTab::General),
                (s.settings_tab_ai, SettingsTab::Ai),
            ]
            .into_iter()
            .enumerate()
            {
                let tr = RectF::new(tx + i as f32 * (tab_w * 0.5) + 2.0, y + 3.0, tab_w * 0.5 - 4.0, 24.0);
                let active = tab == t;
                if active {
                    p.fill_round_rect(tr, 12.0, Rgba::rgba8(245, 245, 247, 0.96));
                }
                p.text(
                    tr,
                    label,
                    11.5,
                    if active { 600 } else { 450 },
                    if active {
                        Rgba::rgba8(10, 11, 14, 0.96)
                    } else {
                        theme.text_secondary
                    },
                    TextAlign::Center,
                );
                local_hits.push((tr, LocalHit::Tab(t)));
            }
            y += 42.0;

            match tab {
                SettingsTab::General => {
                    let mut seg_row = |label: &str, opts: &[(&str, bool, Action)]| {
                        p.text(
                            RectF::new(x, y, 160.0, 30.0),
                            label,
                            12.5,
                            450,
                            theme.text_secondary,
                            TextAlign::Left,
                        );
                        let count = opts.len() as f32;
                        let group_w = 276.0;
                        let gx = x + w - group_w;
                        p.fill_round_rect(RectF::new(gx, y + 1.0, group_w, 28.0), 14.0, theme.card);
                        let sw = group_w / count;
                        for (i, (txt, active, act)) in opts.iter().enumerate() {
                            let br = RectF::new(gx + i as f32 * sw + 2.0, y + 3.0, sw - 4.0, 24.0);
                            if *active {
                                p.fill_round_rect(br, 12.0, Rgba::rgba8(245, 245, 247, 0.96));
                            }
                            p.text(
                                br,
                                txt,
                                11.5,
                                if *active { 600 } else { 450 },
                                if *active {
                                    Rgba::rgba8(10, 11, 14, 0.96)
                                } else {
                                    theme.text_secondary
                                },
                                TextAlign::Center,
                            );
                            p.hit(br, *act);
                        }
                        y += 35.0;
                    };

                    seg_row(
                        s.settings_lang,
                        &[
                            ("中文", cfg.language == Lang::Zh, Action::SetLang(Lang::Zh)),
                            ("English", cfg.language == Lang::En, Action::SetLang(Lang::En)),
                        ],
                    );
                    seg_row(
                        s.settings_idle_face,
                        &[
                            (s.face_tool, cfg.idle_face == IdleFace::Tool, Action::SetIdleFace(IdleFace::Tool)),
                            (s.face_eyes, cfg.idle_face == IdleFace::Eyes, Action::SetIdleFace(IdleFace::Eyes)),
                        ],
                    );
                    seg_row(
                        s.settings_backdrop,
                        &[
                            (s.backdrop_glass, cfg.backdrop == Backdrop::Glass, Action::SetBackdrop(Backdrop::Glass)),
                            (s.backdrop_solid, cfg.backdrop == Backdrop::Solid, Action::SetBackdrop(Backdrop::Solid)),
                        ],
                    );
                    seg_row(
                        s.settings_accent,
                        &[
                            (s.accent_cyan, cfg.accent_mode == AccentMode::Cyan, Action::SetAccent(AccentMode::Cyan)),
                            (s.accent_wallpaper, cfg.accent_mode == AccentMode::Wallpaper, Action::SetAccent(AccentMode::Wallpaper)),
                            (s.accent_windows, cfg.accent_mode == AccentMode::Windows, Action::SetAccent(AccentMode::Windows)),
                        ],
                    );
                    seg_row(
                        s.settings_trigger,
                        &[
                            (s.trigger_hover, cfg.open_trigger == OpenTrigger::Hover, Action::SetOpenTrigger(OpenTrigger::Hover)),
                            (s.trigger_click, cfg.open_trigger == OpenTrigger::Click, Action::SetOpenTrigger(OpenTrigger::Click)),
                        ],
                    );
                    seg_row(
                        s.settings_motion,
                        &[
                            (s.motion_bouncy, cfg.motion == MotionProfile::Bouncy, Action::SetMotion(MotionProfile::Bouncy)),
                            (s.motion_smooth, cfg.motion == MotionProfile::Smooth, Action::SetMotion(MotionProfile::Smooth)),
                            (s.motion_reduced, cfg.motion == MotionProfile::Reduced, Action::SetMotion(MotionProfile::Reduced)),
                        ],
                    );

                    p.text(
                        RectF::new(x, y, 160.0, 28.0),
                        &format!("{}  {}%", s.settings_opacity, cfg.opacity),
                        12.5,
                        450,
                        theme.text_secondary,
                        TextAlign::Left,
                    );
                    let bar = RectF::new(x + w - 276.0, y + 11.0, 276.0, 6.0);
                    slider_r = RectF::new(bar.x, y, bar.w, 28.0);
                    p.fill_round_rect(bar, 3.0, Rgba::rgba8(255, 255, 255, 0.14));
                    let frac = (cfg.opacity.clamp(0, 100) as f32) / 100.0;
                    let fill_w = (bar.w * frac).max(6.0);
                    p.fill_round_rect(
                        RectF::new(bar.x, bar.y, fill_w, bar.h),
                        3.0,
                        Rgba::rgba8(245, 245, 247, 0.94),
                    );
                    p.fill_ellipse(bar.x + fill_w, bar.y + 3.0, 6.5, 6.5, Rgba::rgba8(255, 255, 255, 1.0));
                    y += 36.0;

                    p.line(x, y, x + w, y, 1.0, Rgba::rgba8(255, 255, 255, 0.08));
                    y += 8.0;

                    for (label, on, act) in [
                        (s.settings_show_date, cfg.clock_show_date, Action::ToggleShowDate),
                        (s.settings_oled_hide, cfg.oled_hide, Action::ToggleOledHide),
                        (s.settings_slim_max, cfg.slim_on_maximize, Action::ToggleSlimOnMax),
                        (s.settings_hide_games, cfg.hide_in_games, Action::ToggleHideInGames),
                        (s.settings_synced_lyrics, cfg.synced_lyrics, Action::ToggleSyncedLyrics),
                        (s.settings_closed_lyrics, cfg.closed_lyrics, Action::ToggleClosedLyrics),
                        (s.settings_music_rhythm, cfg.music_rhythm, Action::ToggleMusicRhythm),
                        (s.settings_osd_popups, cfg.osd_popups, Action::ToggleOsdPopups),
                        (s.settings_quick_search, cfg.quick_search_enabled, Action::ToggleQuickSearch),
                        (s.settings_quicklook, cfg.quicklook_enabled, Action::ToggleQuickLook),
                        (s.settings_autostart, cfg.autostart, Action::ToggleAutostart),
                    ] {
                        p.toggle_row(
                            RectF::new(x, y, w, 25.0),
                            label,
                            on,
                            theme.accent,
                            theme.text_primary,
                            theme.text_muted,
                            act,
                        );
                        y += 27.0;
                    }

                    y += 10.0;
                    let btn_w = 132.0;
                    p.pill_button(
                        RectF::new(x, y, btn_w, 30.0),
                        s.settings_export,
                        theme.accent_soft,
                        theme.accent,
                        Some(theme.accent.with_alpha(0.45)),
                        Action::ExportBackup,
                    );
                    p.pill_button(
                        RectF::new(x + btn_w + 10.0, y, btn_w, 30.0),
                        s.settings_open_folder,
                        theme.card,
                        theme.text_primary,
                        Some(theme.border),
                        Action::OpenDataFolder,
                    );
                    if backup_note {
                        p.text(
                            RectF::new(x + btn_w * 2.0 + 22.0, y, w - (btn_w * 2.0 + 22.0), 30.0),
                            s.settings_backup_ok,
                            10.5,
                            500,
                            theme.accent,
                            TextAlign::Left,
                        );
                    }
                }
                SettingsTab::Ai => {
                    // Provider segmented selector
                    p.text(
                        RectF::new(x, y, 160.0, 26.0),
                        s.settings_ai_provider,
                        12.5,
                        500,
                        theme.text_secondary,
                        TextAlign::Left,
                    );
                    y += 26.0;
                    let prov_bar = RectF::new(x, y, w, 34.0);
                    p.fill_round_rect(prov_bar, 17.0, theme.card);
                    let providers = [
                        ("OpenAI / 兼容", AiProvider::OpenAi),
                        ("Claude", AiProvider::Anthropic),
                        ("Gemini", AiProvider::Gemini),
                        ("Ollama", AiProvider::Ollama),
                    ];
                    let pw = w / 4.0;
                    for (i, (label, prov)) in providers.into_iter().enumerate() {
                        let br = RectF::new(x + i as f32 * pw + 3.0, y + 3.0, pw - 6.0, 28.0);
                        let active = cfg.ai.provider == prov;
                        if active {
                            p.fill_round_rect(br, 14.0, theme.accent_soft);
                            p.stroke_round_rect(br, 14.0, 1.0, theme.accent.with_alpha(0.55));
                        }
                        p.text(
                            br,
                            label,
                            11.5,
                            if active { 600 } else { 450 },
                            if active { theme.text_primary } else { theme.text_secondary },
                            TextAlign::Center,
                        );
                        local_hits.push((br, LocalHit::Provider(prov)));
                    }
                    y += 48.0;

                    // Text field rows
                    let fields = [
                        (s.settings_ai_base_url, AiField::BaseUrl, false, &self.url_field),
                        (s.settings_ai_api_key, AiField::ApiKey, true, &self.key_field),
                        (s.settings_ai_model, AiField::Model, false, &self.model_field),
                    ];
                    for (label, fid, mask, field) in fields {
                        p.text(
                            RectF::new(x, y, w, 20.0),
                            label,
                            12.0,
                            500,
                            theme.text_secondary,
                            TextAlign::Left,
                        );
                        y += 22.0;
                        let paste_w = 56.0;
                        let fr = RectF::new(x, y, w - paste_w - 8.0, 34.0);
                        let focused = self.focused_ai == Some(fid);
                        p.fill_round_rect(fr, 10.0, Rgba::rgba8(0, 0, 0, 0.35));
                        p.stroke_round_rect(
                            fr,
                            10.0,
                            1.0,
                            if focused { theme.accent.with_alpha(0.75) } else { theme.border },
                        );
                        let display = if mask && !focused {
                            mask_secret(&field.text)
                        } else if mask && focused {
                            "•".repeat(field.text.chars().count())
                        } else {
                            field.text.clone()
                        };
                        let tx_in = fr.x + 12.0;
                        let tw_in = fr.w - 24.0;
                        p.push_clip(RectF::new(tx_in, fr.y, tw_in, fr.h));
                        p.text(
                            RectF::new(tx_in, fr.y, tw_in, fr.h),
                            if display.is_empty() && !focused {
                                if fid == AiField::ApiKey && cfg.ai.is_local() { "(optional for Ollama)" } else { "" }
                            } else {
                                &display
                            },
                            12.0,
                            450,
                            if display.is_empty() { theme.text_muted } else { theme.text_primary },
                            TextAlign::Left,
                        );
                        if focused && self.caret_visible {
                            let pre = if mask {
                                "•".repeat(field.before_cursor().chars().count())
                            } else {
                                field.before_cursor().to_string()
                            };
                            let cw = p.measure_text_width(&pre, 12.0, 450);
                            p.text_cursor((tx_in + cw).min(fr.x + fr.w - 10.0), fr.y + 9.0, 16.0, theme.accent);
                        }
                        p.pop_clip();
                        local_hits.push((fr, LocalHit::FocusField(fid)));

                        let pr = RectF::new(fr.x + fr.w + 8.0, y, paste_w, 34.0);
                        p.fill_round_rect(pr, 10.0, theme.card);
                        p.stroke_round_rect(pr, 10.0, 1.0, theme.border);
                        p.text(pr, s.settings_ai_paste, 11.5, 500, theme.text_primary, TextAlign::Center);
                        local_hits.push((pr, LocalHit::PasteField(fid)));

                        y += 46.0;
                    }

                    p.line(x, y, x + w, y, 1.0, Rgba::rgba8(255, 255, 255, 0.08));
                    y += 12.0;

                    for (label, on, hit) in [
                        (s.settings_ai_web, cfg.ai.web_search, LocalHit::ToggleAiWeb),
                        (s.settings_ai_thinking, cfg.ai.thinking_enabled, LocalHit::ToggleAiThink),
                    ] {
                        let rr = RectF::new(x, y, w, 28.0);
                        p.toggle_row(rr, label, on, theme.accent, theme.text_primary, theme.text_muted, Action::None);
                        local_hits.push((rr, hit));
                        y += 34.0;
                    }

                    y += 16.0;
                    let save_r = RectF::new(x, y, 120.0, 34.0);
                    p.fill_round_rect(save_r, 17.0, theme.accent_soft);
                    p.stroke_round_rect(save_r, 17.0, 1.0, theme.accent.with_alpha(0.6));
                    p.text(save_r, s.settings_ai_save, 12.5, 600, theme.accent, TextAlign::Center);
                    local_hits.push((save_r, LocalHit::SaveAi));

                    let test_r = RectF::new(save_r.x + save_r.w + 12.0, y, 128.0, 34.0);
                    p.fill_round_rect(test_r, 17.0, theme.card);
                    p.stroke_round_rect(test_r, 17.0, 1.0, theme.border);
                    p.text(
                        test_r,
                        if self.ai_testing { s.settings_ai_testing } else { s.settings_ai_test },
                        12.0,
                        550,
                        theme.text_primary,
                        TextAlign::Center,
                    );
                    local_hits.push((test_r, LocalHit::TestAi));

                    y += 48.0;
                    if let Some((ok, msg)) = &self.ai_status {
                        let box_r = RectF::new(x, y, w, 40.0);
                        let tint = if *ok {
                            Rgba::rgba8(52, 211, 153, 0.14)
                        } else {
                            Rgba::rgba8(244, 63, 94, 0.16)
                        };
                        let fg = if *ok {
                            Rgba::rgba8(52, 211, 153, 0.96)
                        } else {
                            Rgba::rgba8(251, 113, 133, 0.96)
                        };
                        p.fill_round_rect(box_r, 12.0, tint);
                        p.stroke_round_rect(box_r, 12.0, 1.0, fg.with_alpha(0.45));
                        p.text_wrap(
                            RectF::new(box_r.x + 12.0, box_r.y + 4.0, box_r.w - 24.0, box_r.h - 8.0),
                            msg,
                            11.5,
                            500,
                            fg,
                            TextAlign::Left,
                        );
                    }
                }
            }

            let (recorded, c_opt) = p.take_hits();
            hits = recorded;
            caret_rect = c_opt;
        });

        self.hits = hits;
        self.local_hits = local_hits;
        self.slider_rect = slider_r;
        self.caret_rect = caret_rect;
    }
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut SettingsCtx;
    if !ptr.is_null() {
        let ctx = unsafe { &mut *ptr };
        match msg {
            WM_TIMER => {
                if wparam.0 == TIMER_CARET && ctx.tab == SettingsTab::Ai && ctx.focused_ai.is_some() {
                    ctx.caret_visible = !ctx.caret_visible;
                    ctx.redraw();
                }
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / ctx.scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / ctx.scale;

                if let Some((_, lhit)) = ctx.local_hits.iter().rev().find(|(r, _)| r.contains(x, y)).copied() {
                    let s = i18n::strings(ctx.cfg.language);
                    match lhit {
                        LocalHit::Tab(t) => {
                            ctx.tab = t;
                            ctx.focused_ai = None;
                            ctx.redraw();
                        }
                        LocalHit::Provider(prov) => {
                            let mut next = ctx.cfg.clone();
                            next.ai = ctx.current_ai_config();
                            next.ai.provider = prov;
                            next.ai.base_url = prov.default_base_url().to_string();
                            next.ai.model = prov.default_model().to_string();
                            ctx.url_field.set_text(&next.ai.base_url);
                            ctx.model_field.set_text(&next.ai.model);
                            ctx.cfg = next.clone();
                            ctx.ai_status = None;
                            ctx.bus.send_cmd(AppCommand::ApplyConfig(next));
                            ctx.redraw();
                        }
                        LocalHit::FocusField(f) => {
                            ctx.focused_ai = Some(f);
                            ctx.caret_visible = true;
                            ctx.redraw();
                            update_ime_position(hwnd, ctx.caret_rect, ctx.scale);
                        }
                        LocalHit::PasteField(f) => {
                            if let Some(txt) = read_clipboard_text() {
                                let clean = txt.trim().replace(['\r', '\n'], "");
                                match f {
                                    AiField::BaseUrl => ctx.url_field.set_text(&clean),
                                    AiField::ApiKey => ctx.key_field.set_text(&clean),
                                    AiField::Model => ctx.model_field.set_text(&clean),
                                }
                                ctx.focused_ai = Some(f);
                                ctx.caret_visible = true;
                                ctx.redraw();
                            }
                        }
                        LocalHit::ToggleAiWeb => {
                            let mut next = ctx.cfg.clone();
                            next.ai = ctx.current_ai_config();
                            next.ai.web_search = !next.ai.web_search;
                            ctx.cfg = next.clone();
                            ctx.bus.send_cmd(AppCommand::ApplyConfig(next));
                            ctx.redraw();
                        }
                        LocalHit::ToggleAiThink => {
                            let mut next = ctx.cfg.clone();
                            next.ai = ctx.current_ai_config();
                            next.ai.thinking_enabled = !next.ai.thinking_enabled;
                            ctx.cfg = next.clone();
                            ctx.bus.send_cmd(AppCommand::ApplyConfig(next));
                            ctx.redraw();
                        }
                        LocalHit::SaveAi => {
                            let mut next = ctx.cfg.clone();
                            next.ai = ctx.current_ai_config();
                            ctx.cfg = next.clone();
                            ctx.ai_status = Some((true, s.settings_ai_saved.to_string()));
                            ctx.bus.send_cmd(AppCommand::ApplyConfig(next));
                            ctx.redraw();
                        }
                        LocalHit::TestAi => {
                            let ai = ctx.current_ai_config();
                            ctx.ai_testing = true;
                            ctx.ai_status = Some((true, s.settings_ai_testing.to_string()));
                            ctx.bus.send_cmd(AppCommand::TestAiConnection(ai));
                            ctx.redraw();
                        }
                    }
                    return LRESULT(0);
                }

                if ctx.tab == SettingsTab::Ai {
                    if ctx.focused_ai.is_some() {
                        ctx.focused_ai = None;
                        ctx.redraw();
                    }
                    return LRESULT(0);
                }

                if ctx.slider_rect.contains(x, y) && ctx.slider_rect.w > 1.0 {
                    ctx.dragging_opacity = true;
                    unsafe {
                        SetCapture(hwnd);
                    }
                    let frac = ((x - ctx.slider_rect.x) / ctx.slider_rect.w).clamp(0.0, 1.0);
                    let opacity = (frac * 100.0).round() as u8;
                    if opacity != ctx.cfg.opacity {
                        let mut next = ctx.cfg.clone();
                        next.opacity = opacity;
                        ctx.cfg.opacity = opacity;
                        ctx.redraw();
                        ctx.bus.send_cmd(AppCommand::PreviewConfig(next));
                    }
                    return LRESULT(0);
                }

                let action = ctx
                    .hits
                    .iter()
                    .rev()
                    .find(|h| h.rect.contains(x, y))
                    .map(|h| h.action);
                if let Some(act) = action {
                    let mut next = ctx.cfg.clone();
                    let mut changed = true;
                    match act {
                        Action::SetLang(l) => next.language = l,
                        Action::SetIdleFace(f) => next.idle_face = f,
                        Action::SetBackdrop(b) => next.backdrop = b,
                        Action::SetAccent(a) => next.accent_mode = a,
                        Action::SetOpenTrigger(t) => next.open_trigger = t,
                        Action::SetMotion(m) => next.motion = m,
                        Action::ToggleShowDate => next.clock_show_date = !next.clock_show_date,
                        Action::ToggleOledHide => next.oled_hide = !next.oled_hide,
                        Action::ToggleSlimOnMax => next.slim_on_maximize = !next.slim_on_maximize,
                        Action::ToggleHideInGames => next.hide_in_games = !next.hide_in_games,
                        Action::ToggleSyncedLyrics => next.synced_lyrics = !next.synced_lyrics,
                        Action::ToggleClosedLyrics => next.closed_lyrics = !next.closed_lyrics,
                        Action::ToggleMusicRhythm => next.music_rhythm = !next.music_rhythm,
                        Action::ToggleOsdPopups => next.osd_popups = !next.osd_popups,
                        Action::ToggleQuickSearch => {
                            next.quick_search_enabled = !next.quick_search_enabled;
                        }
                        Action::ToggleQuickLook => {
                            next.quicklook_enabled = !next.quicklook_enabled;
                        }
                        Action::ToggleAutostart => next.autostart = !next.autostart,
                        Action::ExportBackup => {
                            ctx.bus.send_cmd(AppCommand::ExportBackup);
                            changed = false;
                        }
                        Action::OpenDataFolder => {
                            ctx.bus.send_cmd(AppCommand::OpenDataFolder);
                            changed = false;
                        }
                        _ => changed = false,
                    }
                    if changed {
                        ctx.bus.send_cmd(AppCommand::ApplyConfig(next));
                    }
                    return LRESULT(0);
                }
            }
            WM_MOUSEMOVE => {
                if ctx.dragging_opacity && ctx.slider_rect.w > 1.0 {
                    let x = (lparam.0 & 0xFFFF) as i16 as f32 / ctx.scale;
                    let frac = ((x - ctx.slider_rect.x) / ctx.slider_rect.w).clamp(0.0, 1.0);
                    let opacity = (frac * 100.0).round() as u8;
                    if opacity != ctx.cfg.opacity {
                        let mut next = ctx.cfg.clone();
                        next.opacity = opacity;
                        ctx.cfg.opacity = opacity;
                        ctx.redraw();
                        ctx.bus.send_cmd(AppCommand::PreviewConfig(next));
                    }
                    return LRESULT(0);
                }
            }
            WM_LBUTTONUP => {
                if ctx.dragging_opacity {
                    ctx.dragging_opacity = false;
                    let _ = unsafe { ReleaseCapture() };
                    ctx.bus.send_cmd(AppCommand::ApplyConfig(ctx.cfg.clone()));
                    return LRESULT(0);
                }
            }
            WM_CAPTURECHANGED => {
                ctx.dragging_opacity = false;
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                if ctx.tab == SettingsTab::Ai && ctx.focused_ai.is_some() {
                    let vk = wparam.0 as u32;
                    let ctrl = unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
                    if ctrl && vk == VK_V {
                        if let Some(txt) = read_clipboard_text() {
                            let clean = txt.trim().replace(['\r', '\n'], "");
                            if let Some(f) = ctx.active_field_mut() {
                                f.insert_str(&clean);
                            }
                            ctx.caret_visible = true;
                            ctx.redraw();
                        }
                        return LRESULT(0);
                    }
                    if let Some(f) = ctx.active_field_mut() {
                        match vk {
                            x if x == VK_BACK.0 as u32 => f.backspace(),
                            x if x == VK_DELETE.0 as u32 => f.delete(),
                            x if x == VK_LEFT.0 as u32 => f.move_left(),
                            x if x == VK_RIGHT.0 as u32 => f.move_right(),
                            x if x == VK_HOME.0 as u32 => f.home(),
                            x if x == VK_END.0 as u32 => f.end(),
                            _ => return LRESULT(0),
                        }
                        ctx.caret_visible = true;
                        ctx.redraw();
                        return LRESULT(0);
                    }
                }
            }
            WM_CHAR => {
                if ctx.tab == SettingsTab::Ai && ctx.focused_ai.is_some() {
                    let unit = wparam.0 as u16;
                    if (0xD800..=0xDBFF).contains(&unit) {
                        ctx.pending_surrogate = Some(unit);
                        return LRESULT(0);
                    }
                    let ch = if (0xDC00..=0xDFFF).contains(&unit) {
                        if let Some(hi) = ctx.pending_surrogate.take() {
                            char::decode_utf16([hi, unit]).next().and_then(|r| r.ok())
                        } else {
                            None
                        }
                    } else {
                        ctx.pending_surrogate = None;
                        char::from_u32(unit as u32)
                    };
                    if let Some(c) = ch {
                        if !c.is_control() {
                            if let Some(f) = ctx.active_field_mut() {
                                f.insert_char(c);
                            }
                            ctx.caret_visible = true;
                            ctx.redraw();
                            update_ime_position(hwnd, ctx.caret_rect, ctx.scale);
                        }
                    }
                    return LRESULT(0);
                }
            }
            WM_IME_STARTCOMPOSITION => {
                if ctx.tab == SettingsTab::Ai && ctx.focused_ai.is_some() {
                    update_ime_position(hwnd, ctx.caret_rect, ctx.scale);
                }
            }
            WM_DESTROY => {
                ctx.bus.send(AppEvent::SettingsClosed);
                return LRESULT(0);
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
