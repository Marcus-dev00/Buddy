//! Direct2D + DirectWrite immediate-mode painter with zero per-call brush/format
//! allocations, rounded bitmap brushes, dashed strokes, and hover-aware hit regions.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1DeviceContext, ID2D1Factory1, ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_BRUSH_PROPERTIES1,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_BRUSH_PROPERTIES,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows_numerics::{Matrix3x2, Vector2};

use crate::config::{AccentMode, AiProvider, Backdrop, IdleFace, Lang, MotionProfile, OpenTrigger, Rgba};
use crate::presence::RectF;
use crate::render::device::{to_d2d_color, RenderDevice};
use crate::ui::PanelId;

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
    CloseSettings,
    SetSettingsTab(u8),
    SettingsOpacityStart,
    SettingsAiProvider(AiProvider),
    SettingsAiFocus(u8),
    SettingsAiPaste(u8),
    SettingsAiToggleWeb,
    SettingsAiToggleThink,
    SettingsAiSave,
    SettingsAiTest,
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
    MemoryOpen(i64),
    MemoryOpenQuickLook(i64),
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

impl TextAlign {
    fn code(self) -> u8 {
        match self {
            TextAlign::Left => 0,
            TextAlign::Center => 1,
            TextAlign::Right => 2,
        }
    }
}

pub struct Painter<'a> {
    dc: &'a ID2D1DeviceContext,
    device: &'a RenderDevice,
    solid_brush: Option<ID2D1SolidColorBrush>,
    scale: f32,
    alpha_mul: f32,
    hovered_action: Option<Action>,
    hits: Vec<HitRegion>,
    caret_rect: Option<RectF>,
}

impl<'a> Painter<'a> {
    pub fn new(
        dc: &'a ID2D1DeviceContext,
        device: &'a RenderDevice,
        scale: f32,
        hovered_action: Option<Action>,
    ) -> Self {
        let init_color = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        let solid_brush = unsafe { dc.CreateSolidColorBrush(&init_color, None).ok() };
        Self {
            dc,
            device,
            solid_brush,
            scale: scale.max(1.0),
            alpha_mul: 1.0,
            hovered_action,
            hits: Vec::with_capacity(56),
            caret_rect: None,
        }
    }

    #[allow(dead_code)]
    pub fn d2d_factory(&self) -> &ID2D1Factory1 {
        self.device.d2d_factory()
    }

    #[allow(dead_code)]
    pub fn round_stroke(&self) -> &ID2D1StrokeStyle {
        self.device.round_stroke()
    }

    #[allow(dead_code)]
    pub fn dc(&self) -> &ID2D1DeviceContext {
        self.dc
    }

    #[allow(dead_code)]
    pub fn set_alpha(&mut self, a: f32) {
        self.alpha_mul = a.clamp(0.0, 1.0);
    }

    pub fn is_hovered(&self, action: Action) -> bool {
        action != Action::None && self.hovered_action == Some(action)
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

    /// Reuses the single `ID2D1SolidColorBrush` with zero COM allocations.
    pub fn set_brush(&self, color: Rgba) -> Option<&ID2D1SolidColorBrush> {
        let b = self.solid_brush.as_ref()?;
        let mut c: D2D1_COLOR_F = to_d2d_color(color);
        c.a *= self.alpha_mul;
        unsafe {
            b.SetColor(&c);
        }
        Some(b)
    }

    pub fn fill_round_rect(&self, r: RectF, radius: f32, color: Rgba) {
        if color.a <= 0.001 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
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
            self.dc.FillRoundedRectangle(&rr, b);
        }
    }

    pub fn stroke_round_rect(&self, r: RectF, radius: f32, width: f32, color: Rgba) {
        if color.a <= 0.001 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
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
            self.dc.DrawRoundedRectangle(&rr, b, width, None);
        }
    }

    pub fn stroke_round_rect_dashed(&self, r: RectF, radius: f32, width: f32, color: Rgba) {
        if color.a <= 0.001 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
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
            self.dc
                .DrawRoundedRectangle(&rr, b, width, Some(self.device.dashed_stroke()));
        }
    }

    pub fn fill_ellipse(&self, cx: f32, cy: f32, rx: f32, ry: f32, color: Rgba) {
        if color.a <= 0.001 || rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
        let e = D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: rx,
            radiusY: ry,
        };
        unsafe {
            self.dc.FillEllipse(&e, b);
        }
    }

    #[allow(dead_code)]
    pub fn stroke_ellipse(&self, cx: f32, cy: f32, rx: f32, ry: f32, width: f32, color: Rgba) {
        if color.a <= 0.001 || rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
        let e = D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: rx,
            radiusY: ry,
        };
        unsafe {
            self.dc.DrawEllipse(&e, b, width, None);
        }
    }

    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: Rgba) {
        if color.a <= 0.001 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
        unsafe {
            self.dc.DrawLine(
                Vector2 { X: x1, Y: y1 },
                Vector2 { X: x2, Y: y2 },
                b,
                width,
                Some(self.device.round_stroke()),
            );
        }
    }

    /// Draws a closed filled polygon.
    #[allow(dead_code)]
    pub fn fill_polygon(&self, pts: &[(f32, f32)], color: Rgba) {
        if pts.len() < 3 || color.a <= 0.001 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
        unsafe {
            let Ok(path) = self.device.d2d_factory().CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = path.Open() else { return };
            sink.BeginFigure(
                Vector2 {
                    X: pts[0].0,
                    Y: pts[0].1,
                },
                D2D1_FIGURE_BEGIN_FILLED,
            );
            for &(px, py) in &pts[1..] {
                sink.AddLine(Vector2 { X: px, Y: py });
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            let _ = sink.Close();
            self.dc.FillGeometry(&path, b, None);
        }
    }

    /// Draws an open or closed rounded-cap polyline.
    #[allow(dead_code)]
    pub fn stroke_polyline(&self, pts: &[(f32, f32)], width: f32, color: Rgba, closed: bool) {
        if pts.len() < 2 || color.a <= 0.001 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
        unsafe {
            let Ok(path) = self.device.d2d_factory().CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = path.Open() else { return };
            sink.BeginFigure(
                Vector2 {
                    X: pts[0].0,
                    Y: pts[0].1,
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            for &(px, py) in &pts[1..] {
                sink.AddLine(Vector2 { X: px, Y: py });
            }
            sink.EndFigure(if closed {
                D2D1_FIGURE_END_CLOSED
            } else {
                D2D1_FIGURE_END_OPEN
            });
            let _ = sink.Close();
            self.dc
                .DrawGeometry(&path, b, width, Some(self.device.round_stroke()));
        }
    }

    /// Draws 4 animated rounded equalizer bars.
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

    /// Draws a smooth curved sleeping eye arc with rounded caps.
    pub fn sleep_eye_arc(&self, cx: f32, cy: f32, w: f32, color: Rgba) {
        let Some(b) = self.set_brush(color) else {
            return;
        };
        unsafe {
            let Ok(path) = self.device.d2d_factory().CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = path.Open() else { return };
            let half = w * 0.5;
            sink.BeginFigure(
                Vector2 {
                    X: cx - half,
                    Y: cy,
                },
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
                point3: Vector2 {
                    X: cx + half,
                    Y: cy,
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            self.dc
                .DrawGeometry(&path, b, 1.8, Some(self.device.round_stroke()));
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
        self.text_inner_aligned(rect, value, size, weight, color, align, false, false, false);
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
        self.text_inner_aligned(rect, value, size, weight, color, align, true, false, false);
    }

    pub fn text_wrap_top(
        &self,
        rect: RectF,
        value: &str,
        size: f32,
        weight: u16,
        color: Rgba,
        align: TextAlign,
    ) {
        self.text_inner_aligned(rect, value, size, weight, color, align, true, false, true);
    }

    #[allow(dead_code)]
    pub fn text_mono(&self, rect: RectF, value: &str, size: f32, color: Rgba) {
        self.text_inner_aligned(rect, value, size, 400, color, TextAlign::Left, true, true, true);
    }

    /// Draws a pixel-sharp native `Segoe Fluent Icons` (Win11) / `Segoe MDL2 Assets` (Win10) glyph.
    pub fn fluent_icon(&self, rect: RectF, glyph: &str, size: f32, color: Rgba) {
        if glyph.is_empty() || color.a <= 0.001 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
        let Some(fmt) = self.device.get_icon_format(size) else {
            return;
        };
        let utf16: Vec<u16> = glyph.encode_utf16().collect();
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
                b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Draws a smooth hardware radial gradient wash (used for subtle album-cover glow).
    pub fn radial_soft_glow(&self, cx: f32, cy: f32, rx: f32, ry: f32, color: Rgba) {
        if color.a <= 0.001 || rx <= 0.5 || ry <= 0.5 {
            return;
        }
        let a = color.a * self.alpha_mul;
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: to_d2d_color(color.with_alpha(a)),
            },
            D2D1_GRADIENT_STOP {
                position: 0.55,
                color: to_d2d_color(color.with_alpha(a * 0.36)),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: to_d2d_color(color.with_alpha(0.0)),
            },
        ];
        let Ok(stop_col) = (unsafe {
            ID2D1RenderTarget::CreateGradientStopCollection(
                self.dc,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )
        }) else {
            return;
        };
        let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
            center: Vector2 { X: cx, Y: cy },
            gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 },
            radiusX: rx,
            radiusY: ry,
        };
        let Ok(brush) =
            (unsafe { ID2D1RenderTarget::CreateRadialGradientBrush(self.dc, &props, None, &stop_col) })
        else {
            return;
        };
        let ellipse = D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: rx,
            radiusY: ry,
        };
        unsafe {
            self.dc.FillEllipse(&ellipse, &brush);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text_inner_aligned(
        &self,
        rect: RectF,
        value: &str,
        size: f32,
        weight: u16,
        color: Rgba,
        align: TextAlign,
        wrap: bool,
        mono: bool,
        top_align: bool,
    ) {
        if value.is_empty() || color.a <= 0.001 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
        let Some(fmt) = self
            .device
            .get_text_format_aligned(size, weight, align.code(), wrap, mono, top_align)
        else {
            return;
        };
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
                b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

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
        let Some(fmt) = self.device.get_text_format(size, weight, 0, false, false) else {
            return 0.0;
        };
        let utf16: Vec<u16> = value.encode_utf16().collect();
        let Ok(layout) = (unsafe {
            self.device
                .dwrite
                .CreateTextLayout(&utf16, &fmt, 2000.0, 100.0)
        }) else {
            return 0.0;
        };
        let mut metrics = Default::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
            metrics.widthIncludingTrailingWhitespace
        } else {
            0.0
        }
    }

    pub fn measure_wrapped_text_height(
        &self,
        value: &str,
        max_w: f32,
        size: f32,
        weight: u16,
    ) -> f32 {
        if value.is_empty() {
            return 0.0;
        }
        let Some(fmt) = self
            .device
            .get_text_format_aligned(size, weight, 0, true, false, true)
        else {
            return 0.0;
        };
        let utf16: Vec<u16> = value.encode_utf16().collect();
        let Ok(layout) = (unsafe {
            self.device
                .dwrite
                .CreateTextLayout(&utf16, &fmt, max_w.max(20.0), 4000.0)
        }) else {
            return 0.0;
        };
        let mut metrics = Default::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
            metrics.height
        } else {
            0.0
        }
    }

    pub fn draw_bgra_bitmap(&self, r: RectF, width: u32, height: u32, bgra: &[u8]) {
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
                self.dc,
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
                self.dc,
                &bmp,
                Some(&dst),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }

    /// Draws a premultiplied BGRA image clipped to crisp hardware-antialiased rounded corners.
    pub fn draw_rounded_bgra_bitmap(
        &self,
        r: RectF,
        radius: f32,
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
        let Ok(bmp) = (unsafe {
            ID2D1RenderTarget::CreateBitmap(
                self.dc,
                D2D_SIZE_U { width, height },
                Some(bgra.as_ptr() as *const _),
                width * 4,
                &props,
            )
        }) else {
            return;
        };

        // Cover-fit crop/scale so non-square thumbnails fill cleanly without distortion
        let src_aspect = width as f32 / height as f32;
        let dst_aspect = (r.w / r.h.max(1.0)).max(0.01);
        let (sx, sy, tx, ty) = if src_aspect > dst_aspect {
            let s = r.h / height as f32;
            let scaled_w = width as f32 * s;
            (s, s, r.x + (r.w - scaled_w) * 0.5, r.y)
        } else {
            let s = r.w / width as f32;
            let scaled_h = height as f32 * s;
            (s, s, r.x, r.y + (r.h - scaled_h) * 0.5)
        };

        let bmp_props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
        };
        let brush_props = D2D1_BRUSH_PROPERTIES {
            opacity: self.alpha_mul,
            transform: Matrix3x2 {
                M11: sx,
                M12: 0.0,
                M21: 0.0,
                M22: sy,
                M31: tx,
                M32: ty,
            },
        };
        if let Ok(brush) = unsafe {
            self.dc
                .CreateBitmapBrush(&bmp, Some(&bmp_props), Some(&brush_props))
        } {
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
                self.dc.FillRoundedRectangle(&rr, &brush);
            }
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
                5.0,
                5.0,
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
            self.dc
                .PushAxisAlignedClip(&rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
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
        let hov = self.is_hovered(action);
        let radius = r.h * 0.5;
        let fill = if hov {
            Rgba {
                r: (bg.r + 0.08).min(1.0),
                g: (bg.g + 0.08).min(1.0),
                b: (bg.b + 0.08).min(1.0),
                a: (bg.a + 0.08).min(1.0),
            }
        } else {
            bg
        };
        self.fill_round_rect(r, radius, fill);
        if let Some(bc) = border {
            self.stroke_round_rect(
                r,
                radius,
                1.0,
                if hov {
                    bc.with_alpha((bc.a + 0.14).min(1.0))
                } else {
                    bc
                },
            );
        }
        self.text(r, label, 11.5, 550, fg, TextAlign::Center);
        self.hit(r, action);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn icon_button(
        &mut self,
        r: RectF,
        radius: f32,
        bg: Rgba,
        hover_bg: Rgba,
        border: Option<Rgba>,
        action: Action,
        draw_icon: impl FnOnce(&Painter, RectF, bool),
    ) {
        let hov = self.is_hovered(action);
        self.fill_round_rect(r, radius, if hov { hover_bg } else { bg });
        if let Some(bc) = border {
            self.stroke_round_rect(
                r,
                radius,
                1.0,
                if hov {
                    bc.with_alpha((bc.a + 0.14).min(1.0))
                } else {
                    bc
                },
            );
        }
        draw_icon(self, r, hov);
        self.hit(r, action);
    }
}
