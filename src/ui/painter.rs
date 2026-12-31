//! Direct2D + DirectWrite immediate-mode painter with zero per-call brush/format
//! allocations, rounded bitmap brushes, dashed strokes, and hover-aware hit regions.

use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Brush, ID2D1DeviceContext, ID2D1Factory1, ID2D1Layer, ID2D1RenderTarget,
    ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_BRUSH_PROPERTIES1,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_BRUSH_PROPERTIES,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NO_SNAP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteTextLayout, DWRITE_FONT_WEIGHT_BOLD, DWRITE_HIT_TEST_METRICS,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_RANGE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows_core::{w, Interface};
use windows_numerics::{Matrix3x2, Vector2};

use crate::ai::{InlineStyle, StyledText};

use crate::config::{
    AccentMode, AiProvider, Backdrop, ClockFont, IdleFace, IslandSize, Lang, MotionProfile,
    OpenTrigger, PillWidget, Rgba,
};
use crate::presence::RectF;
use crate::render::device::{to_d2d_color, RenderDevice};
use crate::ui::PanelId;
use crate::vitals::WeatherKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Action {
    None,
    OpenIsland,
    CollapseIsland,
    SwitchTab(PanelId),
    ToggleIdleFace,
    SetIdleFace(IdleFace),
    SetIslandSize(IslandSize),
    SetBackdrop(Backdrop),
    SetAccent(AccentMode),
    SetOpacity(u8),
    SetOpenTrigger(OpenTrigger),
    SetMotion(MotionProfile),
    SetLang(Lang),
    SetClockFont(ClockFont),
    SetPillWidget(PillWidget),
    ToggleShowDate,
    ToggleShowSeconds,
    SettingsWeatherCityFocus,
    SettingsWeatherCityApply,
    ToggleOledHide,
    ToggleSlimOnMax,
    ToggleHideInGames,
    ToggleSyncedLyrics,
    ToggleClosedLyrics,
    ToggleMusicRhythm,
    ToggleOsdPopups,
    ToggleNotifTakeover,
    ToggleNotifSound,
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
    SettingsAiOpenPrompts,
    SettingsAiPreset(u8),
    SettingsAiOpenKeyUrl,
    SettingsAiDetectOllama,
    SettingsCheckUpdate,
    SettingsInstallUpdate,
    SettingsOpenReleases,
    FocusAiInput,
    ExportBackup,
    OpenDataFolder,
    // Music
    MusicPlayPause,
    MusicPrev,
    MusicNext,
    MusicSelectSession(usize),
    MusicSeekStart,
    ToggleMusicLyricsStage,
    // Controls
    MasterVolStart,
    ToggleMasterMute,
    ToggleMicMute,
    ToggleAudioPicker(u8),
    SelectOutputDevice(usize),
    SelectInputDevice(usize),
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
    // Notifications
    DismissOsdBanner,
    ActivateOsdNotification(i64),
    OpenNotificationsTab,
    NotifRefresh,
    NotifClearAll,
    NotifOpen(i64),
    NotifCopy(i64),
    NotifDismiss(i64),
    NotifToggleStack(usize),
    NotifDismissApp(usize),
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
    AiQuickPickPreset(u8),
    AiQuickConnectOllama,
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
    AiCopyCodeBlock(usize, usize),
    AiPickSlash(usize),
    // Live Activities Focus Timer
    TimerStartPreset(u32),
    TimerStartBreak(u32),
    TimerStartCustom,
    TimerCustomStep(i8),
    TimerTogglePause,
    TimerAddMinute,
    TimerCancel,
    TimerDismiss,
    TimerRestartLast,
    CloseTimerBar,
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

    pub fn draw_slim_scrollbar(
        &self,
        track_right_x: f32,
        viewport_y: f32,
        viewport_h: f32,
        content_h: f32,
        scroll_offset: f32,
    ) {
        if content_h <= viewport_h + 2.0 || viewport_h <= 1.0 {
            return;
        }
        let thumb_h = (viewport_h * (viewport_h / content_h)).clamp(28.0, viewport_h);
        let max_off = (content_h - viewport_h).max(1.0);
        let frac = (scroll_offset / max_off).clamp(0.0, 1.0);
        let thumb_y = viewport_y + (viewport_h - thumb_h) * frac;
        self.fill_round_rect(
            RectF::new(track_right_x - 4.0, thumb_y, 3.0, thumb_h),
            1.5,
            Rgba::rgba8(255, 255, 255, 0.22),
        );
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

    /// Draws 5 vibrant rounded equalizer bars for the enlarged collapsed live media pill.
    pub fn equalizer_bars_5(&self, r: RectF, phase: f32, level: f32, color: Rgba) {
        let gap = 2.5;
        let bar_w = ((r.w - gap * 4.0) / 5.0).max(2.8);
        let amp = (0.48 + level * 0.52).clamp(0.48, 1.0);
        let profile = [0.76f32, 0.98, 1.0, 0.92, 0.72];
        let speeds = [5.1f32, 6.4, 5.7, 7.0, 4.8];
        let offsets = [0.0f32, 1.15, 2.35, 3.4, 4.5];
        for i in 0..5 {
            let s1 = (phase * speeds[i] + offsets[i]).sin() * 0.5 + 0.5;
            let s2 = (phase * (speeds[i] * 0.47) + offsets[i] * 1.7).cos() * 0.5 + 0.5;
            let wave = (s1 * 0.65 + s2 * 0.35) * 0.78 + 0.22;
            let bh = (r.h * wave * amp * profile[i]).max(5.0).min(r.h);
            let bx = r.x + i as f32 * (bar_w + gap);
            let by = r.y + (r.h - bh) * 0.5;
            self.fill_round_rect(RectF::new(bx, by, bar_w, bh), bar_w * 0.5, color);
        }
    }

    /// Draws a bespoke D2D vector celestial icon reflecting the time of day.
    pub fn celestial_icon(&self, cx: f32, cy: f32, hour: u32) {
        match hour {
            6..=8 | 17..=19 => {
                // Dawn / Dusk warm amber sun rising/setting across a subtle horizon line.
                let col = Rgba::rgba8(251, 191, 120, 0.95);
                self.radial_soft_glow(cx, cy + 1.0, 14.0, 14.0, col.with_alpha(0.20));
                self.fill_ellipse(cx, cy + 1.0, 4.8, 4.8, col);
                self.fill_round_rect(RectF::new(cx - 8.0, cy + 2.5, 16.0, 5.5), 1.0, Rgba::rgba8(2, 3, 5, 1.0));
                self.line(cx - 7.0, cy + 2.5, cx + 7.0, cy + 2.5, 1.3, col.with_alpha(0.85));
                for deg in [-140.0f32, -90.0, -40.0] {
                    let rad = deg.to_radians();
                    let (sx, sy) = (cx + rad.cos() * 6.8, cy + 1.0 + rad.sin() * 6.8);
                    let (ex, ey) = (cx + rad.cos() * 8.9, cy + 1.0 + rad.sin() * 8.9);
                    self.line(sx, sy, ex, ey, 1.2, col.with_alpha(0.85));
                }
            }
            9..=16 => {
                // Crisp sunlit amber disc with 8 short radial rays.
                let col = Rgba::rgba8(253, 214, 118, 0.96);
                self.radial_soft_glow(cx, cy, 14.0, 14.0, col.with_alpha(0.20));
                self.fill_ellipse(cx, cy, 4.2, 4.2, col);
                for i in 0..8 {
                    let rad = (i as f32 * 45.0).to_radians();
                    let (sx, sy) = (cx + rad.cos() * 6.2, cy + rad.sin() * 6.2);
                    let (ex, ey) = (cx + rad.cos() * 8.2, cy + rad.sin() * 8.2);
                    self.line(sx, sy, ex, ey, 1.25, col.with_alpha(0.90));
                }
            }
            _ => {
                // Cool silver crescent moon with a tiny companion star.
                let moon = Rgba::rgba8(216, 224, 248, 0.94);
                self.radial_soft_glow(cx, cy, 14.0, 14.0, Rgba::rgba8(147, 197, 253, 0.20));
                self.fill_ellipse(cx - 0.5, cy, 6.2, 6.2, moon);
                self.fill_ellipse(cx + 2.5, cy - 1.8, 5.2, 5.2, Rgba::rgba8(2, 3, 5, 1.0));
                self.fill_ellipse(cx + 5.6, cy - 4.2, 1.15, 1.15, Rgba::rgba8(254, 249, 195, 0.92));
            }
        }
    }

    /// Draws a crisp bespoke D2D vector weather icon matching `WeatherKind`.
    pub fn weather_icon(&self, cx: f32, cy: f32, kind: WeatherKind) {
        let cloud = Rgba::rgba8(226, 232, 240, 0.92);
        let sun = Rgba::rgba8(253, 214, 118, 0.96);
        match kind {
            WeatherKind::ClearDay => self.celestial_icon(cx, cy, 12),
            WeatherKind::ClearNight => self.celestial_icon(cx, cy, 23),
            WeatherKind::PartlyCloudy => {
                self.radial_soft_glow(cx + 2.0, cy - 2.0, 12.0, 12.0, sun.with_alpha(0.18));
                self.fill_ellipse(cx + 3.0, cy - 2.5, 4.0, 4.0, sun);
                self.fill_round_rect(RectF::new(cx - 7.5, cy - 0.5, 13.5, 6.5), 3.25, cloud);
                self.fill_ellipse(cx - 2.5, cy - 0.2, 4.0, 4.0, cloud);
                self.fill_ellipse(cx + 2.0, cy + 0.8, 3.0, 3.0, cloud);
            }
            WeatherKind::Cloudy => {
                self.radial_soft_glow(cx, cy, 12.0, 10.0, cloud.with_alpha(0.14));
                self.fill_round_rect(RectF::new(cx - 7.5, cy, 15.0, 6.5), 3.25, cloud);
                self.fill_ellipse(cx - 2.0, cy - 0.5, 4.5, 4.5, cloud);
                self.fill_ellipse(cx + 3.0, cy + 0.5, 3.3, 3.3, cloud);
            }
            WeatherKind::Fog => {
                let fog = Rgba::rgba8(203, 213, 225, 0.84);
                self.line(cx - 6.5, cy - 3.5, cx + 6.5, cy - 3.5, 1.5, fog);
                self.line(cx - 4.5, cy, cx + 7.0, cy, 1.5, fog.with_alpha(0.72));
                self.line(cx - 6.0, cy + 3.5, cx + 4.5, cy + 3.5, 1.5, fog.with_alpha(0.55));
            }
            WeatherKind::Rain => {
                let drop = Rgba::rgba8(96, 165, 250, 0.95);
                self.fill_round_rect(RectF::new(cx - 7.0, cy - 3.5, 14.0, 5.5), 2.75, cloud);
                self.fill_ellipse(cx - 1.5, cy - 3.8, 3.8, 3.8, cloud);
                for dx in [-4.0f32, 0.0, 4.0] {
                    self.line(cx + dx, cy + 4.0, cx + dx - 1.2, cy + 7.2, 1.3, drop);
                }
            }
            WeatherKind::Snow => {
                let snow = Rgba::rgba8(224, 242, 254, 0.96);
                self.fill_round_rect(RectF::new(cx - 7.0, cy - 3.5, 14.0, 5.5), 2.75, cloud);
                self.fill_ellipse(cx - 1.5, cy - 3.8, 3.8, 3.8, cloud);
                for (dx, dy) in [(-4.0f32, 5.0), (0.0, 6.2), (4.0, 5.0)] {
                    self.fill_ellipse(cx + dx, cy + dy, 1.3, 1.3, snow);
                }
            }
            WeatherKind::Thunder => {
                let bolt = Rgba::rgba8(250, 204, 21, 0.96);
                self.fill_round_rect(RectF::new(cx - 7.0, cy - 4.0, 14.0, 5.5), 2.75, cloud.with_alpha(0.84));
                self.fill_ellipse(cx - 1.5, cy - 4.2, 3.8, 3.8, cloud.with_alpha(0.84));
                self.stroke_polyline(
                    &[(cx + 1.0, cy + 1.0), (cx - 2.0, cy + 4.5), (cx + 1.2, cy + 4.5), (cx - 1.2, cy + 8.0)],
                    1.4,
                    bolt,
                    false,
                );
            }
        }
    }

    /// Draws a sleek rounded battery icon with fill level and charging bolt (or AC dot).
    pub fn battery_icon(&self, r: RectF, pct: Option<u8>, charging: bool) {
        let body = RectF::new(r.x, r.y, r.w - 3.0, r.h);
        let fill_col = match (pct, charging) {
            (_, true) => Rgba::rgba8(52, 211, 153, 0.96),
            (Some(p), false) if p <= 20 => Rgba::rgba8(251, 146, 60, 0.96),
            _ => Rgba::rgba8(245, 245, 247, 0.92),
        };
        let outline = Rgba::rgba8(245, 245, 247, 0.45);
        self.stroke_round_rect(body, 3.5, 1.2, outline);
        self.fill_round_rect(
            RectF::new(body.x + body.w + 1.0, body.y + body.h * 0.5 - 2.2, 2.0, 4.4),
            1.0,
            outline,
        );
        if let Some(p) = pct {
            let frac = (p.min(100) as f32) / 100.0;
            let inner_max = (body.w - 4.0).max(0.0);
            let fw = (inner_max * frac).max(if p > 0 { 2.0 } else { 0.0 });
            if fw > 0.5 {
                self.fill_round_rect(
                    RectF::new(body.x + 2.0, body.y + 2.0, fw, body.h - 4.0),
                    1.8,
                    fill_col,
                );
            }
        } else {
            self.fill_ellipse(
                body.x + body.w * 0.5,
                body.y + body.h * 0.5,
                2.5,
                2.5,
                Rgba::rgba8(52, 211, 153, 0.95),
            );
        }
        if charging && pct.is_some() {
            let cx = body.x + body.w * 0.5;
            let cy = body.y + body.h * 0.5;
            self.stroke_polyline(
                &[
                    (cx + 1.0, cy - 3.6),
                    (cx - 1.5, cy + 0.3),
                    (cx + 0.6, cy + 0.3),
                    (cx - 1.0, cy + 3.6),
                ],
                1.4,
                Rgba::rgba8(2, 3, 5, 0.95),
                false,
            );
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

    /// Draws `draw_fn` through a true alpha-gradient Direct2D layer mask so horizontal
    /// scrolling lyrics fade cleanly into frosted glass (never painting opaque black boxes).
    pub fn with_horizontal_fade_mask(
        &self,
        r: RectF,
        fade_left: bool,
        fade_right: bool,
        draw_fn: impl FnOnce(),
    ) {
        if (!fade_left && !fade_right) || r.w <= 4.0 || r.h <= 1.0 {
            draw_fn();
            return;
        }
        let s_in = (2.5 / r.w).clamp(0.005, 0.06);
        let f_in = (22.0 / r.w).clamp(s_in + 0.01, 0.24);
        let mut stops = Vec::with_capacity(6);
        let white = |a: f32| D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a,
        };
        if fade_left {
            stops.push(D2D1_GRADIENT_STOP { position: 0.0, color: white(0.0) });
            stops.push(D2D1_GRADIENT_STOP { position: s_in, color: white(0.0) });
            stops.push(D2D1_GRADIENT_STOP { position: f_in, color: white(1.0) });
        } else {
            stops.push(D2D1_GRADIENT_STOP { position: 0.0, color: white(1.0) });
        }
        if fade_right {
            stops.push(D2D1_GRADIENT_STOP { position: 1.0 - f_in, color: white(1.0) });
            stops.push(D2D1_GRADIENT_STOP { position: 1.0 - s_in, color: white(0.0) });
            stops.push(D2D1_GRADIENT_STOP { position: 1.0, color: white(0.0) });
        } else {
            stops.push(D2D1_GRADIENT_STOP { position: 1.0, color: white(1.0) });
        }
        let Ok(stop_col) = (unsafe {
            ID2D1RenderTarget::CreateGradientStopCollection(
                self.dc,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )
        }) else {
            draw_fn();
            return;
        };
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: r.x, Y: r.y },
            endPoint: Vector2 {
                X: r.x + r.w,
                Y: r.y,
            },
        };
        let Ok(grad_brush) = (unsafe {
            ID2D1RenderTarget::CreateLinearGradientBrush(self.dc, &props, None, &stop_col)
        }) else {
            draw_fn();
            return;
        };
        let Ok(opacity_brush): windows_core::Result<ID2D1Brush> = grad_brush.cast() else {
            draw_fn();
            return;
        };
        let mut params = D2D1_LAYER_PARAMETERS1 {
            contentBounds: D2D_RECT_F {
                left: r.x,
                top: r.y,
                right: r.x + r.w,
                bottom: r.y + r.h,
            },
            geometricMask: ManuallyDrop::new(None),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2 {
                M11: 1.0,
                M12: 0.0,
                M21: 0.0,
                M22: 1.0,
                M31: 0.0,
                M32: 0.0,
            },
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(Some(opacity_brush)),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        unsafe {
            self.dc.PushLayer(&params, None::<&ID2D1Layer>);
            ManuallyDrop::drop(&mut params.opacityBrush);
        }
        draw_fn();
        unsafe {
            self.dc.PopLayer();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text_untrimmed(
        &self,
        rect: RectF,
        value: &str,
        size: f32,
        weight: u16,
        color: Rgba,
        align: TextAlign,
        smooth_motion: bool,
    ) {
        if value.is_empty() || color.a <= 0.001 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
        let Some(fmt) = self
            .device
            .get_text_format_untrimmed(size, weight, align.code())
        else {
            return;
        };
        let utf16: Vec<u16> = value.encode_utf16().collect();
        let (d2d_rect, opts) = if smooth_motion {
            (
                D2D_RECT_F {
                    left: rect.x,
                    top: rect.y,
                    right: rect.x + rect.w,
                    bottom: rect.y + rect.h,
                },
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
            )
        } else {
            (
                D2D_RECT_F {
                    left: self.snap(rect.x),
                    top: self.snap(rect.y),
                    right: self.snap(rect.x + rect.w),
                    bottom: self.snap(rect.y + rect.h),
                },
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            )
        };
        unsafe {
            self.dc.DrawText(
                &utf16,
                &fmt,
                &d2d_rect,
                b,
                opts,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text_smooth(
        &self,
        rect: RectF,
        value: &str,
        size: f32,
        weight: u16,
        color: Rgba,
        align: TextAlign,
        smooth_motion: bool,
    ) {
        if value.is_empty() || color.a <= 0.001 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
        let Some(fmt) = self
            .device
            .get_text_format_aligned(size, weight, align.code(), false, false, false)
        else {
            return;
        };
        let utf16: Vec<u16> = value.encode_utf16().collect();
        let (d2d_rect, opts) = if smooth_motion {
            (
                D2D_RECT_F {
                    left: rect.x,
                    top: rect.y,
                    right: rect.x + rect.w,
                    bottom: rect.y + rect.h,
                },
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
            )
        } else {
            (
                D2D_RECT_F {
                    left: self.snap(rect.x),
                    top: self.snap(rect.y),
                    right: self.snap(rect.x + rect.w),
                    bottom: self.snap(rect.y + rect.h),
                },
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            )
        };
        unsafe {
            self.dc.DrawText(
                &utf16,
                &fmt,
                &d2d_rect,
                b,
                opts,
                DWRITE_MEASURING_MODE_NATURAL,
            );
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

    #[allow(clippy::too_many_arguments)]
    pub fn clock_text(
        &self,
        rect: RectF,
        value: &str,
        font: ClockFont,
        size: f32,
        weight: u16,
        color: Rgba,
        align: TextAlign,
    ) {
        if value.is_empty() || color.a <= 0.001 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let Some(b) = self.set_brush(color) else {
            return;
        };
        let Some(fmt) = self
            .device
            .get_clock_format(font, size, weight, align.code())
        else {
            return;
        };
        let utf16: Vec<u16> = value.encode_utf16().collect();
        let Ok(layout) = (unsafe {
            self.device
                .dwrite
                .CreateTextLayout(&utf16, &fmt, rect.w.max(1.0), rect.h.max(1.0))
        }) else {
            return;
        };
        if let Some(typo) = self.device.tabular_typography() {
            unsafe {
                let _ = layout.SetTypography(
                    typo,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: utf16.len() as u32,
                    },
                );
            }
        }
        unsafe {
            self.dc.DrawTextLayout(
                Vector2 {
                    X: self.snap(rect.x),
                    Y: self.snap(rect.y),
                },
                &layout,
                b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }

    pub fn measure_clock_text_width(
        &self,
        value: &str,
        font: ClockFont,
        size: f32,
        weight: u16,
    ) -> f32 {
        if value.is_empty() {
            return 0.0;
        }
        let Some(fmt) = self.device.get_clock_format(font, size, weight, 0) else {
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
        if let Some(typo) = self.device.tabular_typography() {
            unsafe {
                let _ = layout.SetTypography(
                    typo,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: utf16.len() as u32,
                    },
                );
            }
        }
        let mut metrics = Default::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
            metrics.widthIncludingTrailingWhitespace
        } else {
            0.0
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

    pub fn measure_mono_wrapped_height(&self, value: &str, max_w: f32, size: f32) -> f32 {
        if value.is_empty() {
            return size * 1.35;
        }
        let Some(fmt) = self
            .device
            .get_text_format_aligned(size, 400, 0, true, true, true)
        else {
            return size * 1.35;
        };
        let utf16: Vec<u16> = value.encode_utf16().collect();
        let Ok(layout) = (unsafe {
            self.device
                .dwrite
                .CreateTextLayout(&utf16, &fmt, max_w.max(20.0), 8000.0)
        }) else {
            return size * 1.35;
        };
        let mut metrics = Default::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
            metrics.height.max(size * 1.35)
        } else {
            size * 1.35
        }
    }

    pub fn text_mono_wrap_top(&self, rect: RectF, value: &str, size: f32, color: Rgba) {
        self.text_inner_aligned(rect, value, size, 400, color, TextAlign::Left, true, true, true);
    }

    fn build_styled_layout(
        &self,
        styled: &StyledText,
        max_w: f32,
        max_h: f32,
        size: f32,
        base_weight: u16,
    ) -> Option<IDWriteTextLayout> {
        let fmt = self
            .device
            .get_text_format_aligned(size, base_weight, 0, true, false, true)?;
        let utf16: Vec<u16> = styled.plain.encode_utf16().collect();
        let layout = unsafe {
            self.device
                .dwrite
                .CreateTextLayout(&utf16, &fmt, max_w.max(20.0), max_h.max(20.0))
                .ok()?
        };
        let code_size = (size * 0.92).max(9.0);
        for span in &styled.spans {
            if span.len_utf16 == 0 {
                continue;
            }
            let range = DWRITE_TEXT_RANGE {
                startPosition: span.start_utf16,
                length: span.len_utf16,
            };
            unsafe {
                match span.style {
                    InlineStyle::Bold => {
                        let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range);
                    }
                    InlineStyle::Code => {
                        let _ = layout.SetFontFamilyName(w!("Consolas"), range);
                        let _ = layout.SetFontSize(code_size, range);
                    }
                }
            }
        }
        Some(layout)
    }

    pub fn measure_styled_text_height(
        &self,
        styled: &StyledText,
        max_w: f32,
        size: f32,
        base_weight: u16,
    ) -> f32 {
        if styled.plain.is_empty() {
            return 0.0;
        }
        let Some(layout) = self.build_styled_layout(styled, max_w, 8000.0, size, base_weight)
        else {
            return size * 1.4;
        };
        let mut metrics = Default::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
            metrics.height.max(size * 1.35)
        } else {
            size * 1.4
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_styled_text(
        &self,
        rect: RectF,
        styled: &StyledText,
        size: f32,
        base_weight: u16,
        color: Rgba,
        code_bg: Rgba,
    ) {
        if styled.plain.is_empty() || color.a <= 0.001 || rect.w <= 1.0 || rect.h <= 1.0 {
            return;
        }
        let Some(layout) = self.build_styled_layout(styled, rect.w, rect.h, size, base_weight)
        else {
            return;
        };
        let ox = self.snap(rect.x);
        let oy = self.snap(rect.y);

        // Draw subtle rounded background pills behind inline `code` spans before rendering text
        for span in &styled.spans {
            if span.style != InlineStyle::Code || span.len_utf16 == 0 {
                continue;
            }
            let mut stack_buf = [DWRITE_HIT_TEST_METRICS::default(); 8];
            let mut actual = 0u32;
            let ok = unsafe {
                layout.HitTestTextRange(
                    span.start_utf16,
                    span.len_utf16,
                    ox,
                    oy,
                    Some(&mut stack_buf),
                    &mut actual,
                )
            };
            if ok.is_ok() {
                for m in &stack_buf[..(actual as usize).min(stack_buf.len())] {
                    if m.width > 0.5 && m.height > 0.5 {
                        self.fill_round_rect(
                            RectF::new(m.left - 2.0, m.top + 0.5, m.width + 4.0, (m.height - 1.0).max(4.0)),
                            4.0,
                            code_bg,
                        );
                    }
                }
            } else if actual > stack_buf.len() as u32 {
                let mut heap_buf = vec![DWRITE_HIT_TEST_METRICS::default(); actual as usize];
                let mut actual2 = 0u32;
                if unsafe {
                    layout.HitTestTextRange(
                        span.start_utf16,
                        span.len_utf16,
                        ox,
                        oy,
                        Some(&mut heap_buf),
                        &mut actual2,
                    )
                }
                .is_ok()
                {
                    for m in &heap_buf[..(actual2 as usize).min(heap_buf.len())] {
                        if m.width > 0.5 && m.height > 0.5 {
                            self.fill_round_rect(
                                RectF::new(m.left - 2.0, m.top + 0.5, m.width + 4.0, (m.height - 1.0).max(4.0)),
                                4.0,
                                code_bg,
                            );
                        }
                    }
                }
            }
        }

        let Some(b) = self.set_brush(color) else {
            return;
        };
        unsafe {
            self.dc
                .DrawTextLayout(Vector2 { X: ox, Y: oy }, &layout, b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn progress_ring(
        &self,
        cx: f32,
        cy: f32,
        radius: f32,
        stroke_w: f32,
        fraction: f32,
        track_col: Rgba,
        arc_col: Rgba,
    ) {
        if radius <= 1.0 {
            return;
        }
        self.stroke_ellipse(cx, cy, radius, radius, stroke_w, track_col);
        let f = fraction.clamp(0.0, 1.0);
        if f <= 0.005 || arc_col.a <= 0.001 {
            return;
        }
        if f >= 0.998 {
            self.stroke_ellipse(cx, cy, radius, radius, stroke_w, arc_col);
            return;
        }
        let Ok(path) = (unsafe { self.device.d2d_factory().CreatePathGeometry() }) else {
            return;
        };
        let Ok(sink) = (unsafe { path.Open() }) else {
            return;
        };
        let start_a = -std::f32::consts::FRAC_PI_2;
        let end_a = start_a + f * std::f32::consts::TAU;
        let sx = cx + radius * start_a.cos();
        let sy = cy + radius * start_a.sin();
        let ex = cx + radius * end_a.cos();
        let ey = cy + radius * end_a.sin();
        unsafe {
            sink.BeginFigure(Vector2 { X: sx, Y: sy }, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: Vector2 { X: ex, Y: ey },
                size: D2D_SIZE_F {
                    width: radius,
                    height: radius,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if f > 0.5 {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_err() {
                return;
            }
        }
        let Some(b) = self.set_brush(arc_col) else {
            return;
        };
        unsafe {
            self.dc
                .DrawGeometry(&path, b, stroke_w, Some(self.device.round_stroke()));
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
