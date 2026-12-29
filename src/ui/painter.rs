//! Direct2D + DirectWrite immediate-mode painter with hit-region recording.
//!
//! All coordinates are in DIPs; text and 1px borders snap cleanly to physical
//! pixels so nothing shimmers at 125% / 150% / 175% DPI scaling.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows_numerics::{Matrix3x2, Vector2};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_ELLIPSE,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_READING_DIRECTION_LEFT_TO_RIGHT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows_core::{w, PCWSTR};

use crate::config::{AccentMode, Backdrop, IdleFace, Lang, MotionProfile, OpenTrigger, Rgba};
use crate::presence::RectF;
use crate::render::device::to_d2d_color;
use crate::ui::PanelId;
use crate::winver;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Action {
    None,
    OpenIsland,
    CollapseIsland,
    SwitchTab(PanelId),
    ToggleIdleFace,
    SetIdleFace(IdleFace),
    SetBackdrop(Backdrop),
    SetAccent(AccentMode),
    SetOpacity(u8),
    SetOpenTrigger(OpenTrigger),
    SetMotion(MotionProfile),
    SetLang(Lang),
    ToggleShowDate,
    ToggleOledHide,
    ToggleSlimOnMax,
    ToggleHideInGames,
    ToggleSyncedLyrics,
    ToggleClosedLyrics,
    ToggleMusicRhythm,
    ToggleOsdPopups,
    ToggleQuickSearch,
    ToggleQuickLook,
    ToggleAutostart,
    OpenSettings,
    FocusAiInput,
    ExportBackup,
    OpenDataFolder,
    // Music
    MusicPlayPause,
    MusicPrev,
    MusicNext,
    MusicSelectSession(usize),
    MusicSeekStart,
    // Controls
    MasterVolStart,
    ToggleMasterMute,
    BrightnessStart,
    ToggleWifi,
    ToggleBluetooth,
    ToggleNightLight,
    ToggleDnd,
    ToggleKeepAwake,
    AppVolStart(u32),
    ToggleAppMute(u32),
    // Shelf
    SetShelfMoveMode(bool),
    ShelfItemPress(usize),
    ShelfRemove(usize),
    ShelfOpenFolder(usize),
    ShelfClear,
    ShelfDragAll,
    ShelfSendToAi(usize),
    // Memory
    FocusMemorySearch,
    ClearMemorySearch,
    SetMemoryFilter(u8),
    StartRegionSnip,
    MemoryCopy(i64),
    MemoryOcr(i64),
    MemoryPin(i64),
    MemoryAskAi(i64),
    MemoryToggleStar(i64),
    MemoryDelete(i64),
    // AI & App Pilot
    AiOpenConfig,
    AiSend,
    AiStopStream,
    AiClearChat,
    AiAttachClipboard,
    AiAttachLatestShot,
    AiClearAttachment,
    AiToggleWebSearch,
    AiTogglePilotMode,
    AiToggleThought(usize),
    AiCopyMessage(usize),
    AiCopyCode(usize),
    PilotApprove,
    PilotCancel,
    PilotStop,
    PilotWatchActive,
    PilotFocusWindow(isize),
    PilotDismiss,
}

#[derive(Clone, Copy, Debug)]
pub struct HitRegion {
    pub rect: RectF,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

pub struct Painter<'a> {
    dc: &'a ID2D1DeviceContext,
    dwrite: &'a IDWriteFactory,
    scale: f32,
    alpha_mul: f32,
    base_transform: Matrix3x2,
    hits: Vec<HitRegion>,
    caret_rect: Option<RectF>,
    font_family: PCWSTR,
}

impl<'a> Painter<'a> {
    pub fn new(dc: &'a ID2D1DeviceContext, dwrite: &'a IDWriteFactory, scale: f32) -> Self {
        let font_family = if winver::is_win11() {
            w!("Segoe UI Variable Text")
        } else {
            w!("Segoe UI")
        };
        let mut base_transform = Matrix3x2::identity();
        unsafe {
            dc.GetTransform(&mut base_transform);
        }
        Self {
            dc,
            dwrite,
            scale: scale.max(1.0),
            alpha_mul: 1.0,
            base_transform,
            hits: Vec::with_capacity(48),
            caret_rect: None,
            font_family,
        }
    }

    pub fn set_alpha(&mut self, a: f32) {
        self.alpha_mul = a.clamp(0.0, 1.0);
    }

    /// Composes a local pivot-scaled translate transform onto `BeginDraw`'s base transform.
    pub fn push_content_transform(
        &self,
        dx: f32,
        dy: f32,
        sx: f32,
        sy: f32,
        pivot_x: f32,
        pivot_y: f32,
    ) {
        let tx = pivot_x * (1.0 - sx) + dx;
        let ty = pivot_y * (1.0 - sy) + dy;
        let m = Matrix3x2 {
            M11: sx * self.base_transform.M11,
            M12: sx * self.base_transform.M12,
            M21: sy * self.base_transform.M21,
            M22: sy * self.base_transform.M22,
            M31: tx * self.base_transform.M11 + ty * self.base_transform.M21 + self.base_transform.M31,
            M32: tx * self.base_transform.M12 + ty * self.base_transform.M22 + self.base_transform.M32,
        };
        unsafe {
            self.dc.SetTransform(&m);
        }
    }

    pub fn reset_transform(&self) {
        unsafe {
            self.dc.SetTransform(&self.base_transform);
        }
    }

    pub fn take_hits(self) -> (Vec<HitRegion>, Option<RectF>) {
        (self.hits, self.caret_rect)
    }

    pub fn hit(&mut self, rect: RectF, action: Action) {
        self.hits.push(HitRegion { rect, action });
    }

    #[inline]
    pub fn snap(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }

    fn brush(&self, color: Rgba) -> Option<ID2D1SolidColorBrush> {
        let mut c: D2D1_COLOR_F = to_d2d_color(color);
        c.a *= self.alpha_mul;
        unsafe { self.dc.CreateSolidColorBrush(&c, None).ok() }
    }

    pub fn fill_round_rect(&self, r: RectF, radius: f32, color: Rgba) {
        let Some(b) = self.brush(color) else { return };
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: r.x,
                top: r.y,
                right: r.x + r.w,
                bottom: r.y + r.h,
            },
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.dc.FillRoundedRectangle(&rr, &b);
        }
    }

    pub fn stroke_round_rect(&self, r: RectF, radius: f32, width: f32, color: Rgba) {
        let Some(b) = self.brush(color) else { return };
        let half = width * 0.5;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: self.snap(r.x) + half,
                top: self.snap(r.y) + half,
                right: self.snap(r.x + r.w) - half,
                bottom: self.snap(r.y + r.h) - half,
            },
            radiusX: (radius - half).max(0.0),
            radiusY: (radius - half).max(0.0),
        };
        unsafe {
            self.dc.DrawRoundedRectangle(&rr, &b, width, None);
        }
    }

    pub fn fill_ellipse(&self, cx: f32, cy: f32, rx: f32, ry: f32, color: Rgba) {
        let Some(b) = self.brush(color) else { return };
        let e = D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: rx,
            radiusY: ry,
        };
        unsafe {
            self.dc.FillEllipse(&e, &b);
        }
    }

    /// Draws Buddy's signature 3-layer parallax glowing eye capsule
    /// (lagging aura = Follow Through, core = Squash & Stretch, leading specular = Solid Drawing).
    #[allow(clippy::too_many_arguments)]
    pub fn glow_eye_parallax(
        &self,
        cx: f32,
        cy: f32,
        aura_cx: f32,
        aura_cy: f32,
        w: f32,
        h: f32,
        spec_dx: f32,
        spec_dy: f32,
        glow: Rgba,
        lit: bool,
    ) {
        let aura = if lit { 0.28 } else { 0.16 };
        self.fill_round_rect(
            RectF::new(aura_cx - w * 0.94, aura_cy - h * 0.84, w * 1.88, h * 1.68),
            w * 0.94,
            glow.with_alpha(aura * 0.42),
        );
        self.fill_round_rect(
            RectF::new(aura_cx - w * 0.70, aura_cy - h * 0.66, w * 1.40, h * 1.32),
            w * 0.70,
            glow.with_alpha(aura),
        );
        let core_alpha = if lit { 1.0 } else { 0.94 };
        self.fill_round_rect(
            RectF::new(cx - w * 0.5, cy - h * 0.5, w, h),
            (w * 0.5).min(h * 0.5),
            Rgba::rgba8(255, 255, 255, core_alpha),
        );
        if h >= 7.0 {
            self.fill_ellipse(
                cx - w * 0.16 + spec_dx,
                cy - h * 0.24 + spec_dy,
                (w * 0.19).max(0.8),
                (h * 0.12).max(0.8),
                Rgba::rgba8(224, 242, 254, 0.82),
            );
        }
    }

    /// Solid Drawing glass specular rim & ambient inner glow for tactile physical depth.
    pub fn glass_rim(&self, r: RectF, radius: f32, accent: Rgba, intensity: f32) {
        let k = intensity.clamp(0.0, 1.5);
        // Outer soft crisp rim
        self.stroke_round_rect(r, radius, 1.0, Rgba::rgba8(255, 255, 255, 0.14 * k));
        // Inner top specular edge highlight
        let pad_x = (radius * 0.75).min(r.w * 0.25);
        if r.w > pad_x * 2.0 + 10.0 {
            self.line(
                r.x + pad_x,
                r.y + 1.0,
                r.x + r.w - pad_x,
                r.y + 1.0,
                1.0,
                Rgba::rgba8(255, 255, 255, 0.28 * k),
            );
            // Subtle top ambient accent reflection
            self.line(
                r.x + pad_x * 1.4,
                r.y + 2.5,
                r.x + r.w - pad_x * 1.4,
                r.y + 2.5,
                1.5,
                accent.with_alpha(0.14 * k),
            );
        }
        // Subtle bottom inner shadow rim for thickness
        if r.h >= 24.0 && r.w > pad_x * 2.0 + 10.0 {
            self.line(
                r.x + pad_x,
                r.y + r.h - 1.5,
                r.x + r.w - pad_x,
                r.y + r.h - 1.5,
                1.0,
                Rgba::rgba8(0, 0, 0, 0.28 * k),
            );
        }
    }

    /// Draws 4 animated rounded equalizer bars (Secondary Action while music plays).
    pub fn equalizer_bars(&self, r: RectF, phase: f32, level: f32, color: Rgba) {
        let bar_w = ((r.w - 6.0) / 4.0).max(2.0);
        let gap = 2.0;
        let amp = (0.35 + level * 0.65).clamp(0.35, 1.0);
        for i in 0..4 {
            let fi = i as f32;
            let wave = ((phase * (4.6 + fi * 0.9) + fi * 1.35).sin() * 0.5 + 0.5) * 0.78 + 0.22;
            let bh = (r.h * wave * amp).max(3.0).min(r.h);
            let bx = r.x + fi * (bar_w + gap);
            let by = r.y + (r.h - bh) * 0.5;
            self.fill_round_rect(RectF::new(bx, by, bar_w, bh), bar_w * 0.5, color);
        }
    }

    /// Draws a cute curved sleeping eye (`◡`).
    pub fn sleep_eye_arc(&self, cx: f32, cy: f32, w: f32, color: Rgba) {
        let Some(b) = self.brush(color) else { return };
        unsafe {
            let Ok(factory): windows_core::Result<ID2D1Factory> = self.dc.GetFactory() else {
                return;
            };
            let Ok(path) = factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = path.Open() else {
                return;
            };
            let half = w * 0.5;
            sink.BeginFigure(
                Vector2 { X: cx - half, Y: cy },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: Vector2 {
                    X: cx - half * 0.4,
                    Y: cy + w * 0.42,
                },
                point2: Vector2 {
                    X: cx + half * 0.4,
                    Y: cy + w * 0.42,
                },
                point3: Vector2 { X: cx + half, Y: cy },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            self.dc.DrawGeometry(&path, &b, 1.8, None);
        }
    }

    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: Rgba) {
        let Some(b) = self.brush(color) else { return };
        unsafe {
            self.dc.DrawLine(
                Vector2 { X: x1, Y: y1 },
                Vector2 { X: x2, Y: y2 },
                &b,
                width,
                None,
            );
        }
    }

    pub fn text(
        &self,
        rect: RectF,
        value: &str,
        size: f32,
        weight: u16,
        color: Rgba,
        align: TextAlign,
    ) {
        self.text_inner(rect, value, size, weight, color, align, false);
    }

    pub fn text_wrap(
        &self,
        rect: RectF,
        value: &str,
        size: f32,
        weight: u16,
        color: Rgba,
        align: TextAlign,
    ) {
        self.text_inner(rect, value, size, weight, color, align, true);
    }

    pub fn text_mono(&self, rect: RectF, value: &str, size: f32, color: Rgba) {
        if value.is_empty() {
            return;
        }
        let Some(b) = self.brush(color) else { return };
        let Ok(fmt): windows_core::Result<IDWriteTextFormat> = (unsafe {
            self.dwrite.CreateTextFormat(
                w!("Consolas"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )
        }) else {
            return;
        };
        unsafe {
            let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
        }
        let utf16: Vec<u16> = value.encode_utf16().collect();
        let d2d_rect = D2D_RECT_F {
            left: self.snap(rect.x),
            top: self.snap(rect.y),
            right: self.snap(rect.x + rect.w),
            bottom: self.snap(rect.y + rect.h),
        };
        unsafe {
            self.dc.DrawText(
                &utf16,
                &fmt,
                &d2d_rect,
                &b,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text_inner(
        &self,
        rect: RectF,
        value: &str,
        size: f32,
        weight: u16,
        color: Rgba,
        align: TextAlign,
        wrap: bool,
    ) {
        if value.is_empty() {
            return;
        }
        let Some(b) = self.brush(color) else { return };
        let w_enum = match weight {
            650.. => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            500..=649 => DWRITE_FONT_WEIGHT_MEDIUM,
            _ => DWRITE_FONT_WEIGHT_NORMAL,
        };
        let Ok(fmt): windows_core::Result<IDWriteTextFormat> = (unsafe {
            self.dwrite.CreateTextFormat(
                self.font_family,
                None,
                w_enum,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )
        }) else {
            return;
        };
        unsafe {
            let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
            let _ = fmt.SetTextAlignment(match align {
                TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            });
        }
        let utf16: Vec<u16> = value.encode_utf16().collect();
        let d2d_rect = D2D_RECT_F {
            left: self.snap(rect.x),
            top: self.snap(rect.y),
            right: self.snap(rect.x + rect.w),
            bottom: self.snap(rect.y + rect.h),
        };
        unsafe {
            self.dc.DrawText(
                &utf16,
                &fmt,
                &d2d_rect,
                &b,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP,
                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Draws a blinking text caret and records its rect so IME candidate windows align cleanly.
    pub fn text_cursor(&mut self, x: f32, y: f32, h: f32, color: Rgba) {
        let sx = self.snap(x);
        let sy = self.snap(y);
        self.fill_round_rect(RectF::new(sx, sy, 1.5, h), 0.75, color);
        self.caret_rect = Some(RectF::new(sx, sy, 2.0, h));
    }

    pub fn measure_text_width(&self, value: &str, size: f32, weight: u16) -> f32 {
        if value.is_empty() {
            return 0.0;
        }
        let w_enum = match weight {
            650.. => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            500..=649 => DWRITE_FONT_WEIGHT_MEDIUM,
            _ => DWRITE_FONT_WEIGHT_NORMAL,
        };
        let Ok(fmt) = (unsafe {
            self.dwrite.CreateTextFormat(
                self.font_family,
                None,
                w_enum,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )
        }) else {
            return 0.0;
        };
        let utf16: Vec<u16> = value.encode_utf16().collect();
        let Ok(layout) = (unsafe { self.dwrite.CreateTextLayout(&utf16, &fmt, 2000.0, 100.0) })
        else {
            return 0.0;
        };
        let mut metrics = Default::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
            metrics.widthIncludingTrailingWhitespace
        } else {
            0.0
        }
    }

    pub fn draw_bgra_bitmap(
        &self,
        r: RectF,
        width: u32,
        height: u32,
        bgra: &[u8],
    ) {
        if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
            return;
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let size = D2D_SIZE_U { width, height };
        let pitch = width * 4;
        let Ok(bmp) = (unsafe {
            ID2D1RenderTarget::CreateBitmap(
                &self.dc,
                size,
                Some(bgra.as_ptr() as *const _),
                pitch,
                &props,
            )
        }) else {
            return;
        };
        let dst = D2D_RECT_F {
            left: r.x,
            top: r.y,
            right: r.x + r.w,
            bottom: r.y + r.h,
        };
        unsafe {
            ID2D1RenderTarget::DrawBitmap(
                &self.dc,
                &bmp,
                Some(&dst),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    pub fn progress_bar(
        &self,
        bar: RectF,
        frac: f32,
        track_color: Rgba,
        fill_color: Rgba,
        thumb: bool,
    ) {
        let f = frac.clamp(0.0, 1.0);
        let rad = bar.h * 0.5;
        self.fill_round_rect(bar, rad, track_color);
        let fw = (bar.w * f).max(if f > 0.0 { bar.h } else { 0.0 });
        if fw > 0.5 {
            self.fill_round_rect(RectF::new(bar.x, bar.y, fw, bar.h), rad, fill_color);
        }
        if thumb {
            let tx = (bar.x + bar.w * f).clamp(bar.x + 5.0, bar.x + bar.w - 5.0);
            self.fill_ellipse(
                tx,
                bar.y + bar.h * 0.5,
                5.5,
                5.5,
                Rgba::rgba8(255, 255, 255, 0.96),
            );
        }
    }

    pub fn push_clip(&self, r: RectF) {
        let rc = D2D_RECT_F {
            left: r.x,
            top: r.y,
            right: r.x + r.w,
            bottom: r.y + r.h,
        };
        unsafe {
            self.dc.PushAxisAlignedClip(
                &rc,
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
        }
    }

    pub fn pop_clip(&self) {
        unsafe {
            self.dc.PopAxisAlignedClip();
        }
    }

    pub fn pill_button(
        &mut self,
        r: RectF,
        label: &str,
        bg: Rgba,
        fg: Rgba,
        border: Option<Rgba>,
        action: Action,
    ) {
        let radius = r.h * 0.5;
        self.fill_round_rect(r, radius, bg);
        if let Some(bc) = border {
            self.stroke_round_rect(r, radius, 1.0, bc);
        }
        self.text(r, label, 12.0, 500, fg, TextAlign::Center);
        self.hit(r, action);
    }

    pub fn toggle_row(
        &mut self,
        r: RectF,
        label: &str,
        on: bool,
        accent: Rgba,
        fg: Rgba,
        muted: Rgba,
        action: Action,
    ) {
        let label_r = RectF::new(r.x, r.y, r.w - 48.0, r.h);
        self.text(label_r, label, 12.5, 450, fg, TextAlign::Left);

        let sw = RectF::new(r.x + r.w - 38.0, r.y + (r.h - 20.0) * 0.5, 38.0, 20.0);
        self.fill_round_rect(sw, 10.0, if on { accent } else { Rgba::rgba8(255, 255, 255, 0.16) });
        let knob_x = if on { sw.x + 20.0 } else { sw.x + 2.0 };
        self.fill_ellipse(
            knob_x + 8.0,
            sw.y + 10.0,
            7.5,
            7.5,
            if on {
                Rgba::rgba8(255, 255, 255, 0.98)
            } else {
                muted.with_alpha(0.95)
            },
        );
        self.hit(r, action);
    }
}
