//! Pure Win32 multi-monitor Region Snip overlay (`Alt+Shift+S`).
//! Captures the virtual desktop into a BGRA buffer, draws a dimmed preview with a crisp
//! Direct2D + DirectWrite HUD (hint pill, selection frame + corner handles, dimension
//! badge, and floating 5-action toolbar: Copy / Pin / OCR / Save / Cancel).

use chrono::Local;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory,
    ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFactory2, IDWriteRenderingParams,
    IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_GRID_FIT_MODE_ENABLED, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PIXEL_GEOMETRY_FLAT,
    DWRITE_RENDERING_MODE_NATURAL, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint,
    GetDC, GetDIBits, InvalidateRect, ReleaseDC, SelectObject, CreateCompatibleBitmap, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
    GetMessageW, GetSystemMetrics, GetWindowLongPtrW, LoadCursorW, PostQuitMessage,
    RegisterClassW, SetCursor, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    TranslateMessage, CS_DBLCLKS, GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, IDC_CROSS, MSG,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOZORDER,
    WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WNDCLASSW, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};
use windows_core::{w, Interface};
use windows_numerics::Matrix3x2;

use crate::config::Lang;
use crate::events::{AppEvent, EventBus};
use crate::i18n;
use crate::memory::db::MemoryDb;
use crate::memory::media::{
    crop_bgra, foreground_app_name, save_png, write_image_to_clipboard, BgraImage, SelfCopyGuard,
};
use crate::memory::ocr;
use crate::osd::OsdKind;
use crate::presence::{monitor_metrics_at_point, primary_monitor_metrics};
use crate::tools::pin;
use crate::winver;

static SNIP_ACTIVE: AtomicBool = AtomicBool::new(false);
static SNIP_CLASS_ONCE: Once = Once::new();

pub fn is_snip_active() -> bool {
    SNIP_ACTIVE.load(Ordering::Acquire)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SnipBtn {
    Copy,
    Pin,
    Ocr,
    Save,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragPhase {
    Idle,
    Dragging,
    Selected,
}

#[derive(Clone, Copy, Debug)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl RectF {
    const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    fn right(self) -> f32 {
        self.x + self.w
    }

    fn bottom(self) -> f32 {
        self.y + self.h
    }

    fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }

    fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.right(),
            bottom: self.bottom(),
        }
    }

    fn to_round(self, r: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: self.to_d2d(),
            radiusX: r,
            radiusY: r,
        }
    }
}

fn color(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: a.clamp(0.0, 1.0),
    }
}

fn compute_hint_pill_rect(
    mon_x: i32,
    mon_y: i32,
    mon_w: i32,
    scale: f32,
    text_w: f32,
) -> RectF {
    let h = (38.0 * scale).round();
    let pad_x = 54.0 * scale;
    let margin = (16.0 * scale).round();
    let max_w = (mon_w as f32 - margin * 2.0).max(160.0);
    let w = (text_w + pad_x).clamp((180.0 * scale).min(max_w), max_w).round();
    let x = (mon_x as f32 + (mon_w as f32 - w) * 0.5).round();
    let y = mon_y as f32 + (24.0 * scale).round();
    RectF::new(x, y, w, h)
}

fn compute_dim_badge_rect(sel: RECT, vw: i32, vh: i32, scale: f32, text_w: f32) -> RectF {
    let h = (26.0 * scale).round();
    let w = (text_w + 22.0 * scale).max(68.0 * scale).round();
    let gap = (6.0 * scale).round();
    let pad = (6.0 * scale).round();
    let max_x = (vw as f32 - w - pad).max(pad);
    let x = (sel.left as f32).clamp(pad, max_x).round();
    let y = if sel.top as f32 >= h + gap + pad {
        sel.top as f32 - h - gap
    } else {
        (sel.top as f32 + gap).min((vh as f32 - h - pad).max(pad))
    };
    RectF::new(x, y.round(), w, h)
}

fn compute_toolbar_rect(sel: RECT, vw: i32, vh: i32, scale: f32, total_w: f32) -> RectF {
    let h = (40.0 * scale).round();
    let gap = (8.0 * scale).round();
    let pad = (8.0 * scale).round();
    let max_x = (vw as f32 - total_w - pad).max(pad);
    let x = (sel.right as f32 - total_w).clamp(pad, max_x).round();
    let y = if sel.bottom as f32 + h + gap + pad <= vh as f32 {
        sel.bottom as f32 + gap
    } else if sel.top as f32 - h - gap >= pad {
        sel.top as f32 - h - gap
    } else {
        (sel.bottom as f32 - h - gap).max(pad)
    };
    RectF::new(x, y.round(), total_w.round(), h)
}

struct SnipD2D {
    _d2d_factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    hint_fmt: IDWriteTextFormat,
    badge_fmt: IDWriteTextFormat,
    btn_fmt: IDWriteTextFormat,
    btn_bold_fmt: IDWriteTextFormat,
    _render_params: Option<IDWriteRenderingParams>,
}

impl SnipD2D {
    fn new(scale: f32) -> Option<Self> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;

            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
                ..Default::default()
            };
            let rt = d2d_factory.CreateDCRenderTarget(&props).ok()?;
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let render_params = create_custom_rendering_params(&dwrite);
            if let Some(ref p) = render_params {
                rt.SetTextRenderingParams(Some(p));
            }

            let brush = rt.CreateSolidColorBrush(&color(255, 255, 255, 1.0), None).ok()?;
            let family = if winver::is_win11() {
                w!("Segoe UI Variable Text")
            } else {
                w!("Segoe UI")
            };

            let make_fmt = |px: f32, bold: bool| -> Option<IDWriteTextFormat> {
                let weight = if bold {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_MEDIUM
                };
                let fmt = dwrite
                    .CreateTextFormat(
                        family,
                        None,
                        weight,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        px,
                        w!("zh-CN"),
                    )
                    .ok()?;
                let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                Some(fmt)
            };

            let hint_fmt = make_fmt(13.0 * scale, false)?;
            let badge_fmt = make_fmt(12.0 * scale, false)?;
            let btn_fmt = make_fmt(12.0 * scale, false)?;
            let btn_bold_fmt = make_fmt(12.0 * scale, true)?;

            Some(Self {
                _d2d_factory: d2d_factory,
                dwrite,
                rt,
                brush,
                hint_fmt,
                badge_fmt,
                btn_fmt,
                btn_bold_fmt,
                _render_params: render_params,
            })
        }
    }

    fn measure_width(&self, text: &str, fmt: &IDWriteTextFormat) -> f32 {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        if utf16.is_empty() {
            return 0.0;
        }
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(&utf16, fmt, 4096.0, 200.0) else {
                return utf16.len() as f32 * 8.0;
            };
            let mut m = Default::default();
            if layout.GetMetrics(&mut m).is_ok() {
                m.widthIncludingTrailingWhitespace.max(m.width)
            } else {
                utf16.len() as f32 * 8.0
            }
        }
    }

    fn set_color(&self, c: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&c);
        }
    }

    fn fill_round(&self, r: RectF, rad: f32, c: D2D1_COLOR_F) {
        self.set_color(c);
        unsafe {
            self.rt.FillRoundedRectangle(&r.to_round(rad), &self.brush);
        }
    }

    fn stroke_round(&self, r: RectF, rad: f32, stroke: f32, c: D2D1_COLOR_F) {
        self.set_color(c);
        unsafe {
            self.rt
                .DrawRoundedRectangle(&r.to_round(rad), &self.brush, stroke, None);
        }
    }

    fn fill_ellipse(&self, cx: f32, cy: f32, r: f32, c: D2D1_COLOR_F) {
        self.set_color(c);
        unsafe {
            self.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: windows_numerics::Vector2 { X: cx, Y: cy },
                    radiusX: r,
                    radiusY: r,
                },
                &self.brush,
            );
        }
    }

    fn draw_text(&self, r: RectF, text: &str, fmt: &IDWriteTextFormat, c: D2D1_COLOR_F) {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        self.set_color(c);
        unsafe {
            self.rt.DrawText(
                &utf16,
                fmt,
                &r.to_d2d(),
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

fn create_custom_rendering_params(dwrite: &IDWriteFactory) -> Option<IDWriteRenderingParams> {
    unsafe {
        if let Ok(f2) = dwrite.cast::<IDWriteFactory2>() {
            f2.CreateCustomRenderingParams(
                1.8,
                0.5,
                0.75,
                0.0,
                DWRITE_PIXEL_GEOMETRY_FLAT,
                DWRITE_RENDERING_MODE_NATURAL,
                DWRITE_GRID_FIT_MODE_ENABLED,
            )
            .ok()
            .and_then(|p| p.cast::<IDWriteRenderingParams>().ok())
        } else {
            dwrite
                .CreateCustomRenderingParams(
                    1.8,
                    0.5,
                    0.0,
                    DWRITE_PIXEL_GEOMETRY_FLAT,
                    DWRITE_RENDERING_MODE_NATURAL,
                )
                .ok()
        }
    }
}

struct SnipState {
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
    mon_x: i32,
    mon_y: i32,
    mon_w: i32,
    mon_scale: f32,
    orig: BgraImage,
    dimmed: Vec<u8>,
    phase: DragPhase,
    start_x: i32,
    start_y: i32,
    cur_x: i32,
    cur_y: i32,
    hover_btn: Option<SnipBtn>,
    toolbar_rect: Option<RectF>,
    toolbar: Vec<(RectF, SnipBtn, String)>,
    mem_dc: HDC,
    hbm: HBITMAP,
    old_bm: HGDIOBJ,
    bits: *mut u8,
    d2d: Option<SnipD2D>,
    app_name: String,
    db: Arc<MemoryDb>,
    guard: Arc<SelfCopyGuard>,
    bus: EventBus,
    lang: Lang,
}

impl Drop for SnipState {
    fn drop(&mut self) {
        // Drop D2D objects before deleting the backing DC/DIBSection.
        self.d2d = None;
        unsafe {
            if !self.mem_dc.is_invalid() {
                if !self.old_bm.is_invalid() {
                    SelectObject(self.mem_dc, self.old_bm);
                }
                if !self.hbm.is_invalid() {
                    let _ = DeleteObject(self.hbm.into());
                }
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}

impl SnipState {
    fn selection_rect(&self) -> Option<RECT> {
        if self.phase == DragPhase::Idle {
            return None;
        }
        let l = self.start_x.min(self.cur_x).clamp(0, self.vw);
        let t = self.start_y.min(self.cur_y).clamp(0, self.vh);
        let r = self.start_x.max(self.cur_x).clamp(0, self.vw);
        let b = self.start_y.max(self.cur_y).clamp(0, self.vh);
        if r - l >= 4 && b - t >= 4 {
            Some(RECT {
                left: l,
                top: t,
                right: r,
                bottom: b,
            })
        } else {
            None
        }
    }

    fn layout_toolbar(&mut self) {
        self.toolbar.clear();
        self.toolbar_rect = None;
        self.hover_btn = None;
        if self.phase != DragPhase::Selected {
            return;
        }
        let Some(sel) = self.selection_rect() else {
            return;
        };
        let scale = self.mon_scale;
        let s = i18n::strings(self.lang);
        let specs = [
            (SnipBtn::Copy, s.snip_copy, true),
            (SnipBtn::Pin, s.snip_pin, false),
            (SnipBtn::Ocr, s.snip_ocr, false),
            (SnipBtn::Save, s.snip_save, false),
            (SnipBtn::Cancel, s.snip_cancel, false),
        ];
        let pad_btn = 20.0 * scale;
        let gap = 5.0 * scale;
        let pad_outer = 6.0 * scale;
        let mut widths = [0.0f32; 5];
        for (i, (_, label, bold)) in specs.iter().enumerate() {
            let tw = if let Some(ref d2d) = self.d2d {
                let fmt = if *bold {
                    &d2d.btn_bold_fmt
                } else {
                    &d2d.btn_fmt
                };
                d2d.measure_width(label, fmt)
            } else {
                label.chars().count() as f32 * 10.0 * scale
            };
            widths[i] = (tw + pad_btn).max(48.0 * scale).round();
        }
        let total_w = widths.iter().sum::<f32>()
            + gap * (specs.len() as f32 - 1.0)
            + pad_outer * 2.0;
        let bar = compute_toolbar_rect(sel, self.vw, self.vh, scale, total_w);
        self.toolbar_rect = Some(bar);

        let btn_y = bar.y + (5.0 * scale).round();
        let btn_h = (bar.h - (10.0 * scale).round()).max(22.0 * scale);
        let mut cx = bar.x + pad_outer;
        for (i, (id, label, _)) in specs.into_iter().enumerate() {
            let w = widths[i];
            self.toolbar
                .push((RectF::new(cx, btn_y, w, btn_h), id, label.to_string()));
            cx += w + gap;
        }
    }

    fn hit_toolbar(&self, x: f32, y: f32) -> Option<SnipBtn> {
        if self.phase != DragPhase::Selected {
            return None;
        }
        self.toolbar
            .iter()
            .find(|(r, _, _)| r.contains(x, y))
            .map(|(_, id, _)| *id)
    }

    fn execute_action(&self, hwnd: HWND, btn: SnipBtn) {
        let s = i18n::strings(self.lang);
        if btn == SnipBtn::Cancel {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        }
        let Some(sel) = self.selection_rect() else {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        };
        let Some(cropped) = crop_bgra(
            &self.orig,
            sel.left as u32,
            sel.top as u32,
            (sel.right - sel.left) as u32,
            (sel.bottom - sel.top) as u32,
        ) else {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        };

        let db = self.db.clone();
        let guard = self.guard.clone();
        let bus = self.bus.clone();
        let app_name = self.app_name.clone();
        let lang = self.lang;
        let abs_pos = (self.vx + sel.left, self.vy + sel.top);

        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        // Restore island BEFORE posting any OSD toast.
        bus.send(AppEvent::SnipFinished);

        match btn {
            SnipBtn::Copy => {
                let _ = write_image_to_clipboard(&cropped, &guard);
                let _ = db.save_image_memory(&cropped, "screenshot", &app_name);
                bus.send(AppEvent::MemoryUpdated);
                bus.send(AppEvent::Osd(OsdKind::Toast {
                    title: s.snip_copied.to_string(),
                    subtitle: format!("{}×{}", cropped.width, cropped.height),
                }));
            }
            SnipBtn::Pin => {
                let _ = db.save_image_memory(&cropped, "screenshot", &app_name);
                bus.send(AppEvent::MemoryUpdated);
                pin::spawn_pin_window(cropped, Some(abs_pos), guard, bus.clone(), lang);
                bus.send(AppEvent::Osd(OsdKind::Toast {
                    title: s.snip_pinned.to_string(),
                    subtitle: String::new(),
                }));
            }
            SnipBtn::Ocr => {
                bus.send(AppEvent::Osd(OsdKind::Toast {
                    title: s.ocr_running.to_string(),
                    subtitle: String::new(),
                }));
                std::thread::spawn(move || {
                    let mem_id = db
                        .save_image_memory(&cropped, "screenshot", &app_name)
                        .ok()
                        .map(|(it, _)| it.id);
                    bus.send(AppEvent::MemoryUpdated);
                    let res = ocr::run_ocr_on_bgra(&cropped);
                    bus.send(AppEvent::MemoryOcrDone {
                        memory_id: mem_id,
                        result: res,
                    });
                });
            }
            SnipBtn::Save => {
                let out_dir = std::env::var_os("USERPROFILE")
                    .map(|h| PathBuf::from(h).join("Pictures"))
                    .filter(|p| p.is_dir())
                    .or_else(|| {
                        std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Desktop"))
                    })
                    .unwrap_or_else(|| db.screenshots_dir.clone());
                let name = format!("BuddySnip_{}.png", Local::now().format("%Y%m%d_%H%M%S"));
                let out_path = out_dir.join(&name);
                let _ = save_png(&cropped, &out_path);
                let _ = db.save_image_memory(&cropped, "screenshot", &app_name);
                bus.send(AppEvent::MemoryUpdated);
                bus.send(AppEvent::Osd(OsdKind::Toast {
                    title: s.snip_saved.to_string(),
                    subtitle: name,
                }));
            }
            SnipBtn::Cancel => {}
        }
    }
}

fn create_backbuffer(vw: i32, vh: i32) -> Option<(HDC, HBITMAP, HGDIOBJ, *mut u8)> {
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(Some(screen));
        ReleaseDC(None, screen);
        if mem_dc.is_invalid() {
            return None;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: vw,
                biHeight: -vh, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(hbm) = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        else {
            let _ = DeleteDC(mem_dc);
            return None;
        };
        if bits.is_null() {
            let _ = DeleteObject(hbm.into());
            let _ = DeleteDC(mem_dc);
            return None;
        }
        let old_bm = SelectObject(mem_dc, hbm.into());
        Some((mem_dc, hbm, old_bm, bits as *mut u8))
    }
}

fn capture_virtual_screen() -> Option<(i32, i32, i32, i32, BgraImage)> {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if vw <= 0 || vh <= 0 {
            return None;
        }
        let hdc_screen = GetDC(None);
        if hdc_screen.is_invalid() {
            return None;
        }
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        let hbm = CreateCompatibleBitmap(hdc_screen, vw, vh);
        let old = SelectObject(hdc_mem, hbm.into());
        let ok = BitBlt(hdc_mem, 0, 0, vw, vh, Some(hdc_screen), vx, vy, SRCCOPY).is_ok();

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: vw,
                biHeight: -vh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (vw as usize) * (vh as usize) * 4];
        let lines = if ok {
            GetDIBits(
                hdc_mem,
                hbm,
                0,
                vh as u32,
                Some(pixels.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbm.into());
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(None, hdc_screen);
        if lines == 0 {
            return None;
        }
        for px in pixels.chunks_exact_mut(4) {
            px[3] = 255;
        }
        let img = BgraImage::from_raw(vw as u32, vh as u32, pixels)?;
        Some((vx, vy, vw, vh, img))
    }
}

fn paint_snip(hwnd: HWND, st: &SnipState) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        if st.mem_dc.is_invalid() || st.bits.is_null() {
            let _ = EndPaint(hwnd, &ps);
            return;
        }

        // 1. Copy dimmed desktop snapshot into persistent top-down DIB backbuffer.
        let byte_len = st.dimmed.len();
        std::ptr::copy_nonoverlapping(st.dimmed.as_ptr(), st.bits, byte_len);

        let sel = st.selection_rect();
        if let Some(s) = sel {
            let stride = (st.vw as usize) * 4;
            let x0 = s.left.clamp(0, st.vw) as usize;
            let x1 = s.right.clamp(0, st.vw) as usize;
            let row_bytes = x1.saturating_sub(x0) * 4;
            if row_bytes > 0 {
                for y in s.top.clamp(0, st.vh)..s.bottom.clamp(0, st.vh) {
                    let off = (y as usize) * stride + x0 * 4;
                    std::ptr::copy_nonoverlapping(
                        st.orig.pixels.as_ptr().add(off),
                        st.bits.add(off),
                        row_bytes,
                    );
                }
            }
        }

        // 2. Render crisp Direct2D + DirectWrite HUD on top of the backbuffer.
        if let Some(ref d2d) = st.d2d {
            let bind_rc = RECT {
                left: 0,
                top: 0,
                right: st.vw,
                bottom: st.vh,
            };
            if d2d.rt.BindDC(st.mem_dc, &bind_rc).is_ok() {
                let scale = st.mon_scale;
                let rt = &d2d.rt;
                rt.BeginDraw();
                rt.SetTransform(&Matrix3x2::identity());

                if let Some(s) = sel {
                    let sel_r = RectF::new(
                        s.left as f32 + 0.5,
                        s.top as f32 + 0.5,
                        (s.right - s.left) as f32 - 1.0,
                        (s.bottom - s.top) as f32 - 1.0,
                    );
                    let stroke = (1.5 * scale).max(1.5);
                    d2d.set_color(color(56, 189, 248, 0.96));
                    rt.DrawRectangle(&sel_r.to_d2d(), &d2d.brush, stroke, None);

                    // 4 crisp white-centered corner handles
                    let outer_r = (3.6 * scale).max(3.0);
                    let inner_r = (2.0 * scale).max(1.6);
                    for (cx, cy) in [
                        (s.left as f32, s.top as f32),
                        (s.right as f32, s.top as f32),
                        (s.left as f32, s.bottom as f32),
                        (s.right as f32, s.bottom as f32),
                    ] {
                        d2d.fill_ellipse(cx, cy, outer_r, color(56, 189, 248, 0.98));
                        d2d.fill_ellipse(cx, cy, inner_r, color(255, 255, 255, 0.98));
                    }

                    // Dimension badge
                    let sw = s.right - s.left;
                    let sh = s.bottom - s.top;
                    let dim_txt = format!("{sw} × {sh}");
                    let dim_tw = d2d.measure_width(&dim_txt, &d2d.badge_fmt);
                    let badge = compute_dim_badge_rect(s, st.vw, st.vh, scale, dim_tw);
                    let br = 9.0 * scale;
                    d2d.fill_round(
                        RectF::new(badge.x, badge.y + 2.0 * scale, badge.w, badge.h),
                        br,
                        color(0, 0, 0, 0.28),
                    );
                    d2d.fill_round(badge, br, color(14, 15, 20, 0.88));
                    d2d.stroke_round(badge, br, 1.0, color(255, 255, 255, 0.14));
                    d2d.draw_text(badge, &dim_txt, &d2d.badge_fmt, color(248, 250, 252, 0.96));

                    // Floating 5-action toolbar
                    if let Some(bar) = st.toolbar_rect {
                        let bar_r = 12.0 * scale;
                        d2d.fill_round(
                            RectF::new(bar.x - 2.0, bar.y + 3.0 * scale, bar.w + 4.0, bar.h + 2.0),
                            bar_r + 2.0,
                            color(0, 0, 0, 0.24),
                        );
                        d2d.fill_round(
                            RectF::new(bar.x, bar.y + 1.5 * scale, bar.w, bar.h),
                            bar_r,
                            color(0, 0, 0, 0.30),
                        );
                        d2d.fill_round(bar, bar_r, color(14, 15, 20, 0.90));
                        d2d.stroke_round(bar, bar_r, 1.0, color(255, 255, 255, 0.14));

                        let btn_rad = 8.0 * scale;
                        for (r, id, label) in &st.toolbar {
                            let hov = st.hover_btn == Some(*id);
                            let (bg, fg, fmt) = match *id {
                                SnipBtn::Copy => (
                                    color(245, 245, 247, if hov { 1.0 } else { 0.96 }),
                                    color(10, 11, 14, 0.98),
                                    &d2d.btn_bold_fmt,
                                ),
                                SnipBtn::Cancel => (
                                    if hov {
                                        color(239, 68, 68, 0.85)
                                    } else {
                                        color(255, 255, 255, 0.06)
                                    },
                                    color(248, 250, 252, if hov { 1.0 } else { 0.90 }),
                                    &d2d.btn_fmt,
                                ),
                                _ => (
                                    color(255, 255, 255, if hov { 0.16 } else { 0.08 }),
                                    color(248, 250, 252, 0.96),
                                    &d2d.btn_fmt,
                                ),
                            };
                            d2d.fill_round(*r, btn_rad, bg);
                            d2d.draw_text(*r, label, fmt, fg);
                        }
                    }
                } else {
                    // Sleek top hint pill centered on active monitor
                    let hint = i18n::strings(st.lang).snip_hint;
                    let tw = d2d.measure_width(hint, &d2d.hint_fmt);
                    let pill = compute_hint_pill_rect(st.mon_x, st.mon_y, st.mon_w, scale, tw);
                    let rad = pill.h * 0.5;
                    d2d.fill_round(
                        RectF::new(pill.x - 3.0 * scale, pill.y + 4.0 * scale, pill.w + 6.0 * scale, pill.h + 2.0 * scale),
                        rad + 2.0 * scale,
                        color(0, 0, 0, 0.18),
                    );
                    d2d.fill_round(
                        RectF::new(pill.x, pill.y + 2.0 * scale, pill.w, pill.h),
                        rad,
                        color(0, 0, 0, 0.30),
                    );
                    d2d.fill_round(pill, rad, color(14, 15, 20, 0.88));
                    d2d.stroke_round(pill, rad, 1.0, color(255, 255, 255, 0.14));

                    let dot_r = 3.2 * scale;
                    let dot_cx = pill.x + 20.0 * scale;
                    let dot_cy = pill.y + pill.h * 0.5;
                    d2d.fill_ellipse(dot_cx, dot_cy, dot_r * 2.0, color(56, 189, 248, 0.22));
                    d2d.fill_ellipse(dot_cx, dot_cy, dot_r, color(56, 189, 248, 0.98));

                    let text_r = RectF::new(
                        pill.x + 30.0 * scale,
                        pill.y,
                        (pill.w - 46.0 * scale).max(20.0),
                        pill.h,
                    );
                    d2d.draw_text(text_r, hint, &d2d.hint_fmt, color(248, 250, 252, 0.96));
                }

                let _ = rt.EndDraw(None, None);
            }
        }

        let _ = BitBlt(hdc, 0, 0, st.vw, st.vh, Some(st.mem_dc), 0, 0, SRCCOPY);
        let _ = EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn snip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut SnipState;
    if !ptr.is_null() {
        let st = unsafe { &mut *ptr };
        let x = (lparam.0 & 0xFFFF) as i16 as i32;
        let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
        match msg {
            WM_ERASEBKGND => return LRESULT(1),
            WM_SETCURSOR => {
                let mut pt = POINT::default();
                let over_bar = unsafe { GetCursorPos(&mut pt) }.is_ok()
                    && st.phase == DragPhase::Selected
                    && st
                        .toolbar_rect
                        .is_some_and(|r| r.contains((pt.x - st.vx) as f32, (pt.y - st.vy) as f32));
                unsafe {
                    let id = if over_bar { IDC_ARROW } else { IDC_CROSS };
                    if let Ok(cur) = LoadCursorW(None, id) {
                        SetCursor(Some(cur));
                    }
                }
                return LRESULT(1);
            }
            WM_PAINT => {
                paint_snip(hwnd, st);
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                if let Some(chosen) = st.hit_toolbar(x as f32, y as f32) {
                    st.execute_action(hwnd, chosen);
                    return LRESULT(0);
                }
                st.phase = DragPhase::Dragging;
                st.start_x = x;
                st.start_y = y;
                st.cur_x = x;
                st.cur_y = y;
                st.hover_btn = None;
                st.toolbar_rect = None;
                st.toolbar.clear();
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                if st.phase == DragPhase::Dragging {
                    st.cur_x = x;
                    st.cur_y = y;
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                } else if st.phase == DragPhase::Selected {
                    let new_hov = st.hit_toolbar(x as f32, y as f32);
                    if new_hov != st.hover_btn {
                        st.hover_btn = new_hov;
                        unsafe {
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                    }
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                if st.phase == DragPhase::Dragging {
                    st.cur_x = x;
                    st.cur_y = y;
                    if st.selection_rect().is_some() {
                        st.phase = DragPhase::Selected;
                        st.layout_toolbar();
                    } else {
                        st.phase = DragPhase::Idle;
                        st.hover_btn = None;
                        st.toolbar_rect = None;
                        st.toolbar.clear();
                    }
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                return LRESULT(0);
            }
            WM_LBUTTONDBLCLK => {
                if let Some(sel) = st.selection_rect() {
                    if x >= sel.left && x <= sel.right && y >= sel.top && y <= sel.bottom {
                        st.execute_action(hwnd, SnipBtn::Copy);
                        return LRESULT(0);
                    }
                }
            }
            WM_RBUTTONUP => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                if wparam.0 == VK_ESCAPE.0 as usize {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    return LRESULT(0);
                }
                if wparam.0 == VK_RETURN.0 as usize && st.selection_rect().is_some() {
                    st.execute_action(hwnd, SnipBtn::Copy);
                    return LRESULT(0);
                }
            }
            WM_DESTROY => {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(ptr));
                    PostQuitMessage(0);
                }
                return LRESULT(0);
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub fn start_region_snip(
    db: Arc<MemoryDb>,
    guard: Arc<SelfCopyGuard>,
    bus: EventBus,
    lang: Lang,
) {
    if SNIP_ACTIVE.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        // Brief pause so DWM commits the hidden island before desktop capture.
        std::thread::sleep(std::time::Duration::from_millis(70));
        let app_name = foreground_app_name();
        let Some((vx, vy, vw, vh, orig)) = capture_virtual_screen() else {
            SNIP_ACTIVE.store(false, Ordering::Release);
            bus.send(AppEvent::SnipFinished);
            return;
        };

        let mut pt = POINT::default();
        let mon = unsafe {
            if GetCursorPos(&mut pt).is_ok() {
                monitor_metrics_at_point(pt.x, pt.y)
            } else {
                primary_monitor_metrics()
            }
        };
        let mon_x = mon.origin_x - vx;
        let mon_y = mon.origin_y - vy;
        let mon_w = mon.width_px.max(320);
        let mon_scale = mon.scale();

        let Some((mem_dc, hbm, old_bm, bits)) = create_backbuffer(vw, vh) else {
            SNIP_ACTIVE.store(false, Ordering::Release);
            bus.send(AppEvent::SnipFinished);
            return;
        };
        let d2d = SnipD2D::new(mon_scale);

        let mut dimmed = orig.pixels.clone();
        for px in dimmed.chunks_exact_mut(4) {
            px[0] = ((px[0] as u16 * 115) / 255) as u8;
            px[1] = ((px[1] as u16 * 115) / 255) as u8;
            px[2] = ((px[2] as u16 * 115) / 255) as u8;
        }

        let finish_bus = bus.clone();
        unsafe {
            let Ok(hinst) = GetModuleHandleW(None) else {
                SelectObject(mem_dc, old_bm);
                let _ = DeleteObject(hbm.into());
                let _ = DeleteDC(mem_dc);
                drop(d2d);
                SNIP_ACTIVE.store(false, Ordering::Release);
                finish_bus.send(AppEvent::SnipFinished);
                return;
            };
            let cls = w!("BuddyV2SnipOverlayClass");
            SNIP_CLASS_ONCE.call_once(|| {
                let wc = WNDCLASSW {
                    style: CS_DBLCLKS,
                    lpfnWndProc: Some(snip_wnd_proc),
                    hInstance: hinst.into(),
                    hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                    lpszClassName: cls,
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
            });

            let Ok(hwnd) = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                cls,
                w!("Buddy Snip"),
                WS_POPUP | WS_VISIBLE,
                vx,
                vy,
                vw,
                vh,
                None,
                None,
                Some(hinst.into()),
                None,
            ) else {
                SelectObject(mem_dc, old_bm);
                let _ = DeleteObject(hbm.into());
                let _ = DeleteDC(mem_dc);
                drop(d2d);
                SNIP_ACTIVE.store(false, Ordering::Release);
                finish_bus.send(AppEvent::SnipFinished);
                return;
            };

            let state = Box::new(SnipState {
                vx,
                vy,
                vw,
                vh,
                mon_x,
                mon_y,
                mon_w,
                mon_scale,
                orig,
                dimmed,
                phase: DragPhase::Idle,
                start_x: 0,
                start_y: 0,
                cur_x: 0,
                cur_y: 0,
                hover_btn: None,
                toolbar_rect: None,
                toolbar: Vec::new(),
                mem_dc,
                hbm,
                old_bm,
                bits,
                d2d,
                app_name,
                db,
                guard,
                bus,
                lang,
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), vx, vy, vw, vh, SWP_NOZORDER);
            let _ = SetForegroundWindow(hwnd);
            let _ = InvalidateRect(Some(hwnd), None, false);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        SNIP_ACTIVE.store(false, Ordering::Release);
        finish_bus.send(AppEvent::SnipFinished);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hint_pill_centers_on_active_monitor_and_clamps_width() {
        let r = compute_hint_pill_rect(1920, 0, 1920, 1.25, 220.0);
        let cx = r.x + r.w * 0.5;
        assert!((cx - 2880.0).abs() <= 1.0);
        assert!(r.y > 0.0 && r.h >= 46.0);

        let clamped = compute_hint_pill_rect(0, 0, 400, 1.0, 900.0);
        assert!(clamped.x >= 0.0 && clamped.right() <= 400.0);
    }

    #[test]
    fn dim_badge_and_toolbar_stay_inside_virtual_desktop() {
        let near_top = RECT {
            left: 10,
            top: 4,
            right: 210,
            bottom: 104,
        };
        let b = compute_dim_badge_rect(near_top, 1920, 1080, 1.25, 70.0);
        assert!(b.x >= 0.0 && b.y >= 0.0 && b.right() <= 1920.0 && b.bottom() <= 1080.0);

        let near_bottom = RECT {
            left: 1700,
            top: 900,
            right: 1915,
            bottom: 1076,
        };
        let tb = compute_toolbar_rect(near_bottom, 1920, 1080, 1.25, 420.0);
        assert!(tb.x >= 0.0 && tb.right() <= 1920.0);
        assert!(tb.y >= 0.0 && tb.bottom() <= near_bottom.top as f32);
    }
}
