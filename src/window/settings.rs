//! Independent lightweight native Direct2D + Composition Settings window.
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
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW, IsIconic,
    LoadCursorW, RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, IDC_ARROW, SWP_NOZORDER, SW_RESTORE, SW_SHOW,
    WM_CAPTURECHANGED, WM_DESTROY, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WNDCLASSW,
    WS_CAPTION, WS_EX_NOREDIRECTIONBITMAP, WS_MINIMIZEBOX, WS_SYSMENU,
};
use windows_core::{w, Interface, PCWSTR};
use windows_numerics::Vector2;

use crate::config::{AccentMode, Backdrop, Config, IdleFace, Lang, OpenTrigger, Rgba, Theme};
use crate::events::{AppCommand, AppEvent, EventBus};
use crate::i18n;
use crate::presence::{primary_monitor_metrics, RectF};
use crate::render::device::{to_winrt_color, RenderDevice};
use crate::ui::{Action, HitRegion, Painter, TextAlign};

const WIN_W_DIP: f32 = 520.0;
const WIN_H_DIP: f32 = 648.0;
const CLASS_NAME: PCWSTR = w!("BuddySettingsWindowClass");

struct SettingsCtx {
    bus: EventBus,
    hits: Vec<HitRegion>,
    scale: f32,
    cfg: Config,
    slider_rect: RectF,
    dragging_opacity: bool,
    backup_note: bool,
}

pub struct SettingsWindow {
    hwnd: HWND,
    _target: DesktopWindowTarget,
    _root: ContainerVisual,
    bg_brush: CompositionColorBrush,
    surface: CompositionDrawingSurface,
    ctx: Box<SettingsCtx>,
    scale: f32,
}

impl SettingsWindow {
    pub fn open(
        device: &RenderDevice,
        bus: EventBus,
        cfg: Config,
        theme: &Theme,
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
        let min_y = m.work_y + (64.0 * scale).round() as i32;
        let x = m.work_x + ((m.work_w - outer_w) / 2).max(0);
        let y = (m.work_y + (m.work_h - outer_h) / 2).max(min_y);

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
            let r_min_y = m.work_y + (64.0 * actual_scale).round() as i32;
            let rx = m.work_x + ((m.work_w - rw) / 2).max(0);
            let ry = (m.work_y + (m.work_h - rh) / 2).max(r_min_y);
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

        let mut ctx = Box::new(SettingsCtx {
            bus,
            hits: Vec::new(),
            scale: actual_scale,
            cfg,
            slider_rect: RectF::new(0.0, 0.0, 0.0, 0.0),
            dragging_opacity: false,
            backup_note: false,
        });
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *ctx as *mut SettingsCtx as isize);
        }

        let mut win = Self {
            hwnd,
            _target: target,
            _root: root,
            bg_brush,
            surface,
            ctx,
            scale: actual_scale,
        };
        win.redraw(device, theme);
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(win)
    }

    pub fn bring_to_front(&self) {
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn sync_config(&mut self, device: &RenderDevice, cfg: &Config, theme: &Theme) {
        self.ctx.cfg = cfg.clone();
        self.redraw(device, theme);
    }

    pub fn mark_backup_ok(&mut self, device: &RenderDevice, theme: &Theme) {
        self.ctx.backup_note = true;
        self.redraw(device, theme);
    }

    pub fn redraw(&mut self, device: &RenderDevice, theme: &Theme) {
        let _ = self
            .bg_brush
            .SetColor(to_winrt_color(Rgba::rgba8(14, 16, 22, 1.0)));

        let cfg = self.ctx.cfg.clone();
        let backup_note = self.ctx.backup_note;
        let dpi = self.scale * 96.0;
        let mut hits = Vec::new();
        let mut slider_r = RectF::new(0.0, 0.0, 0.0, 0.0);

        let _ = device.draw_surface(&self.surface, dpi, |dc, dwrite| {
            let mut p = Painter::new(dc, dwrite, self.scale);
            let s = i18n::strings(cfg.language);
            let x = 22.0;
            let w = WIN_W_DIP - 44.0;
            let mut y = 16.0;

            p.text(
                RectF::new(x, y, w, 28.0),
                s.settings_title,
                18.0,
                650,
                theme.text_primary,
                TextAlign::Left,
            );
            y += 38.0;

            // Segmented option helper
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
                        p.fill_round_rect(br, 12.0, theme.accent_soft);
                        p.stroke_round_rect(br, 12.0, 1.0, theme.accent.with_alpha(0.55));
                    }
                    p.text(
                        br,
                        txt,
                        11.5,
                        if *active { 600 } else { 450 },
                        if *active {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        },
                        TextAlign::Center,
                    );
                    p.hit(br, *act);
                }
                y += 36.0;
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

            // Opacity slider row (40..=100%)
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
            let frac = ((cfg.opacity.clamp(40, 100) as f32) - 40.0) / 60.0;
            let fill_w = (bar.w * frac).max(6.0);
            p.fill_round_rect(RectF::new(bar.x, bar.y, fill_w, bar.h), 3.0, theme.accent);
            p.fill_ellipse(bar.x + fill_w, bar.y + 3.0, 6.5, 6.5, Rgba::rgba8(255, 255, 255, 0.98));
            y += 38.0;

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
                    RectF::new(x, y, w, 26.0),
                    label,
                    on,
                    theme.accent,
                    theme.text_primary,
                    theme.text_muted,
                    act,
                );
                y += 28.0;
            }

            y += 8.0;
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

            let (recorded, _) = p.take_hits();
            hits = recorded;
        });

        self.ctx.hits = hits;
        self.ctx.slider_rect = slider_r;
    }
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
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
            WM_LBUTTONDOWN => {
                let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let x = x_px / ctx.scale;
                let y = y_px / ctx.scale;

                if ctx.slider_rect.contains(x, y) && ctx.slider_rect.w > 1.0 {
                    ctx.dragging_opacity = true;
                    unsafe {
                        SetCapture(hwnd);
                    }
                    let frac = ((x - ctx.slider_rect.x) / ctx.slider_rect.w).clamp(0.0, 1.0);
                    let opacity = (40.0 + frac * 60.0).round() as u8;
                    if opacity != ctx.cfg.opacity {
                        let mut next = ctx.cfg.clone();
                        next.opacity = opacity;
                        ctx.cfg.opacity = opacity;
                        ctx.bus.send_cmd(AppCommand::ApplyConfig(next));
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
                    let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
                    let x = x_px / ctx.scale;
                    let frac = ((x - ctx.slider_rect.x) / ctx.slider_rect.w).clamp(0.0, 1.0);
                    let opacity = (40.0 + frac * 60.0).round() as u8;
                    if opacity != ctx.cfg.opacity {
                        let mut next = ctx.cfg.clone();
                        next.opacity = opacity;
                        ctx.cfg.opacity = opacity;
                        ctx.bus.send_cmd(AppCommand::ApplyConfig(next));
                    }
                    return LRESULT(0);
                }
            }
            WM_LBUTTONUP => {
                if ctx.dragging_opacity {
                    ctx.dragging_opacity = false;
                    let _ = unsafe { ReleaseCapture() };
                    return LRESULT(0);
                }
            }
            WM_CAPTURECHANGED => {
                ctx.dragging_opacity = false;
                return LRESULT(0);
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
