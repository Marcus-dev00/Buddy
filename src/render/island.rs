//! 180Hz GPU-native Apple/macOS Top-Attached Notch (`Windows.UI.Composition`).
//!
//! Visual hierarchy (all in canvas pixel coordinates — zero counter-offset desync!):
//!   DesktopWindowTarget
//!     └── root (ContainerVisual)
//!           └── shell (ContainerVisual, clipped to concave-ear `CompositionPathGeometry`)
//!                 ├── backdrop (SpriteVisual: real GaussianBlur Acrylic, unified across collapsed/OSD/expanded)
//!                 ├── tint_visual (SpriteVisual: adaptive smoked glass tint across collapsed/OSD/expanded; slim bar stays legible)
//!                 ├── tab_pill_visual (SpriteVisual: GPU-sliding soft translucent active tab pill)
//!                 ├── content_visual (SpriteVisual: Direct2D drawing surface, Offset=(0,0))
//!                 ├── eyes_layer (ContainerVisual: pure white SDF capsule eyes, spring-tracked!)
//!                 │     ├── left_eye (SpriteVisual)
//!                 │     └── right_eye (SpriteVisual)
//!                 └── border_visual (ShapeVisual: whisper-thin inner edge across collapsed/OSD/expanded)

use std::time::Instant;
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBitmapInterpolationMode, CompositionBrush, CompositionColorBrush,
    CompositionColorGradientStop, CompositionDrawingSurface, CompositionGeometricClip,
    CompositionGradientExtendMode, CompositionLinearGradientBrush, CompositionMappingMode,
    CompositionPath, CompositionPathGeometry, CompositionRoundedRectangleGeometry,
    CompositionSpriteShape, CompositionStretch, CompositionStrokeCap, CompositionStrokeLineJoin,
    CompositionSurfaceBrush, ContainerVisual, ShapeVisual, SpriteVisual,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
};
use windows::Win32::Graphics::Direct2D::{ID2D1Factory, ID2D1Factory1, ID2D1Geometry};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    IGeometrySource2DInterop, IGeometrySource2DInterop_Impl,
};
use windows_core::{h, implement, Interface, Result};
use windows_numerics::{Vector2, Vector3};

use crate::anim::{
    sample_morph_keyframes, sample_pill_slide_keyframes, sample_shake_keyframes, MorphSample,
};
use crate::config::{IslandSize, MotionProfile, Theme};
use crate::presence::{IslandMode, IslandShape, RectF, CANVAS_W};
use crate::render::acrylic::create_frosted_backdrop_brush;
use crate::render::device::{to_winrt_color, RenderDevice};

const EYE_TEX_W: u32 = 64;
const EYE_TEX_H: u32 = 92;
const EYE_BASE_W_DIP: f32 = 19.2;
const EYE_BASE_H_DIP: f32 = 30.0;
const EYE_GAP_DIP: f32 = 30.0;
const EYE_NOTCH_H_DIP: f32 = 56.0;
const BEZIER_K: f32 = 0.552_284_8;
const EAR_H_HANDLE: f32 = 0.48;
const EAR_V_HANDLE: f32 = 0.46;
const EAR_Y_RATIO: f32 = 1.28;
const BORDER_FADE_END_DIP: f32 = 26.0;

fn uses_glass_surface(mode: IslandMode) -> bool {
    matches!(
        mode,
        IslandMode::Collapsed | IslandMode::Osd | IslandMode::TimerBar | IslandMode::Expanded
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContentTransition {
    None,
    EnterExpanded,
    CollapseToPill,
    CollapseToThin,
    WakeFromThin,
    PopOverlay,
    SlideTab(f32),
}

fn lerp_shape(a: IslandShape, b: IslandShape, t: f32) -> IslandShape {
    let k = t.clamp(0.0, 1.0);
    let lerp = |u: f32, v: f32| u + (v - u) * k;
    IslandShape {
        rect: RectF::new(
            lerp(a.rect.x, b.rect.x),
            lerp(a.rect.y, b.rect.y),
            lerp(a.rect.w, b.rect.w),
            lerp(a.rect.h, b.rect.h),
        ),
        radius: lerp(a.radius, b.radius),
        ear_radius: lerp(a.ear_radius, b.ear_radius),
    }
}

fn sample_active_morph(samples: &[MorphSample], t: f32) -> IslandShape {
    if samples.is_empty() {
        return IslandShape {
            rect: RectF::default(),
            radius: 1.0,
            ear_radius: 0.0,
        };
    }
    if t <= 0.0 {
        return samples[0].shape;
    }
    if t >= 1.0 {
        return samples[samples.len() - 1].shape;
    }
    for w in samples.windows(2) {
        if t >= w[0].t && t <= w[1].t {
            let span = (w[1].t - w[0].t).max(0.0001);
            let local = (t - w[0].t) / span;
            return lerp_shape(w[0].shape, w[1].shape, local);
        }
    }
    samples[samples.len() - 1].shape
}

fn ts_ms(ms: u32) -> TimeSpan {
    TimeSpan {
        Duration: (ms.max(1) as i64) * 10_000,
    }
}

#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct D2DPathSource(ID2D1Geometry);

impl IGeometrySource2D_Impl for D2DPathSource_Impl {}

impl IGeometrySource2DInterop_Impl for D2DPathSource_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        Ok(self.0.clone())
    }

    fn TryGetGeometryUsingFactory(
        &self,
        _factory: windows_core::Ref<ID2D1Factory>,
    ) -> Result<ID2D1Geometry> {
        Ok(self.0.clone())
    }
}

#[derive(Clone, Copy, Debug)]
struct NotchGeometryMetrics {
    x0: f32,
    x_left: f32,
    x_right: f32,
    x1: f32,
    y1: f32,
    r: f32,
    e: f32,
    ey: f32,
}

fn compute_notch_metrics(shape: IslandShape, scale: f32) -> NotchGeometryMetrics {
    let x_left = shape.rect.x * scale;
    let x_right = (shape.rect.x + shape.rect.w) * scale;
    let y1 = (shape.rect.h * scale).max(1.0);
    let r = (shape.radius * scale).clamp(0.5, (y1 * 0.5).min(shape.rect.w * scale * 0.48));
    let avail_y = (y1 - r).max(0.0);
    let e = (shape.ear_radius * scale).clamp(0.0, (y1 * 0.36).min(avail_y));
    let ey = (e * EAR_Y_RATIO).min(avail_y);
    NotchGeometryMetrics {
        x0: x_left - e,
        x_left,
        x_right,
        x1: x_right + e,
        y1,
        r,
        e,
        ey,
    }
}

/// Builds a flush-top macOS notch silhouette with smooth outward concave top ears
/// and large rounded bottom corners. Always emits identical 7-segment topology
/// so `PathKeyFrameAnimation` interpolates seamlessly at 180Hz.
fn build_notch_path_inner(
    factory: &ID2D1Factory1,
    shape: IslandShape,
    scale: f32,
    closed: bool,
) -> Result<CompositionPath> {
    let m = compute_notch_metrics(shape, scale);
    let k = BEZIER_K;

    let path = unsafe { factory.CreatePathGeometry()? };
    let sink = unsafe { path.Open()? };
    unsafe {
        sink.BeginFigure(Vector2 { X: m.x0, Y: 0.0 }, D2D1_FIGURE_BEGIN_FILLED);
        // Top-left concave outward ear (soft glide from top screen edge into vertical wall)
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: Vector2 {
                X: m.x0 + m.e * EAR_H_HANDLE,
                Y: 0.0,
            },
            point2: Vector2 {
                X: m.x_left,
                Y: m.ey * EAR_V_HANDLE,
            },
            point3: Vector2 {
                X: m.x_left,
                Y: m.ey,
            },
        });
        // Left vertical edge
        sink.AddLine(Vector2 {
            X: m.x_left,
            Y: m.y1 - m.r,
        });
        // Bottom-left convex corner
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: Vector2 {
                X: m.x_left,
                Y: m.y1 - m.r * (1.0 - k),
            },
            point2: Vector2 {
                X: m.x_left + m.r * (1.0 - k),
                Y: m.y1,
            },
            point3: Vector2 {
                X: m.x_left + m.r,
                Y: m.y1,
            },
        });
        // Bottom edge
        sink.AddLine(Vector2 {
            X: m.x_right - m.r,
            Y: m.y1,
        });
        // Bottom-right convex corner
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: Vector2 {
                X: m.x_right - m.r * (1.0 - k),
                Y: m.y1,
            },
            point2: Vector2 {
                X: m.x_right,
                Y: m.y1 - m.r * (1.0 - k),
            },
            point3: Vector2 {
                X: m.x_right,
                Y: m.y1 - m.r,
            },
        });
        // Right vertical edge
        sink.AddLine(Vector2 {
            X: m.x_right,
            Y: m.ey,
        });
        // Top-right concave outward ear
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: Vector2 {
                X: m.x_right,
                Y: m.ey * EAR_V_HANDLE,
            },
            point2: Vector2 {
                X: m.x1 - m.e * EAR_H_HANDLE,
                Y: 0.0,
            },
            point3: Vector2 { X: m.x1, Y: 0.0 },
        });
        sink.EndFigure(if closed {
            D2D1_FIGURE_END_CLOSED
        } else {
            D2D1_FIGURE_END_OPEN
        });
        sink.Close()?;
    }

    let geom: ID2D1Geometry = path.cast()?;
    let source: IGeometrySource2D = D2DPathSource(geom).into();
    CompositionPath::Create(&source)
}

fn build_notch_path(factory: &ID2D1Factory1, shape: IslandShape, scale: f32) -> Result<CompositionPath> {
    build_notch_path_inner(factory, shape, scale, true)
}

fn build_notch_border_path(
    factory: &ID2D1Factory1,
    shape: IslandShape,
    scale: f32,
) -> Result<CompositionPath> {
    build_notch_path_inner(factory, shape, scale, false)
}

fn update_border_stops(
    top: &CompositionColorGradientStop,
    ear: &CompositionColorGradientStop,
    mid: &CompositionColorGradientStop,
    bot: &CompositionColorGradientStop,
    col: crate::config::Rgba,
) -> Result<()> {
    top.SetColor(to_winrt_color(col.with_alpha(0.0)))?;
    ear.SetColor(to_winrt_color(col.with_alpha(col.a * 0.06)))?;
    mid.SetColor(to_winrt_color(col.with_alpha(col.a * 0.55)))?;
    bot.SetColor(to_winrt_color(col))?;
    Ok(())
}

/// Generates a pure soft-white subpixel-antialiased SDF capsule eye sprite (zero neon aura!).
fn build_eye_core_bgra() -> Vec<u8> {
    let mut px = vec![0u8; (EYE_TEX_W * EYE_TEX_H * 4) as usize];
    let cx = EYE_TEX_W as f32 * 0.5;
    let cy = EYE_TEX_H as f32 * 0.5;
    let half_w = 24.0f32;
    let half_h = 37.0f32;
    let r = 24.0f32;
    let bx = half_w - r;
    let by = half_h - r;

    for y in 0..EYE_TEX_H {
        let v = (y as f32 / (EYE_TEX_H as f32 - 1.0)).clamp(0.0, 1.0);
        // Subtle Apple soft white vertical tonal finish (#FFFFFF -> #EAEAEF)
        let cr = 0.99 - v * 0.05;
        let cg = 0.99 - v * 0.05;
        let cb = 1.0 - v * 0.03;

        for x in 0..EYE_TEX_W {
            let fx = (x as f32 + 0.5 - cx).abs() - bx;
            let fy = (y as f32 + 0.5 - cy).abs() - by;
            let ox = fx.max(0.0);
            let oy = fy.max(0.0);
            let d = (ox * ox + oy * oy).sqrt() + fx.max(fy).min(0.0) - r;
            let a = (0.5 - d / 1.5).clamp(0.0, 1.0);
            let idx = ((y * EYE_TEX_W + x) * 4) as usize;
            px[idx] = (cb * a * 255.0).round() as u8;
            px[idx + 1] = (cg * a * 255.0).round() as u8;
            px[idx + 2] = (cr * a * 255.0).round() as u8;
            px[idx + 3] = (a * 255.0).round() as u8;
        }
    }
    px
}

pub struct IslandVisual {
    _target: DesktopWindowTarget,
    _root: ContainerVisual,
    shell: ContainerVisual,
    clip: CompositionGeometricClip,
    clip_geom: CompositionPathGeometry,
    backdrop: SpriteVisual,
    tint_brush: CompositionColorBrush,
    border_visual: ShapeVisual,
    border_geom: CompositionPathGeometry,
    border_shape: CompositionSpriteShape,
    border_brush: CompositionLinearGradientBrush,
    border_stop_top: CompositionColorGradientStop,
    border_stop_ear: CompositionColorGradientStop,
    border_stop_mid: CompositionColorGradientStop,
    border_stop_bot: CompositionColorGradientStop,
    tab_pill_visual: SpriteVisual,
    tab_pill_geom: CompositionRoundedRectangleGeometry,
    tab_pill_brush: CompositionColorBrush,
    sub_pill_visual: SpriteVisual,
    sub_pill_geom: CompositionRoundedRectangleGeometry,
    sub_pill_brush: CompositionColorBrush,
    content_visual: SpriteVisual,
    content_brush: CompositionSurfaceBrush,
    pub surface: CompositionDrawingSurface,

    // Pure-white 180Hz GPU Buddy Eyes rig
    eyes_layer: ContainerVisual,
    left_eye: SpriteVisual,
    right_eye: SpriteVisual,
    eye_surface: CompositionDrawingSurface,
    eye_hovered: bool,
    eye_size: IslandSize,
    eye_base_y_px: f32,
    eyes_shown_at: Instant,

    cached_blur: bool,
    slim_tint: windows::UI::Color,
    expanded_tint: windows::UI::Color,
    current_mode: IslandMode,
    current_shape: IslandShape,
    current_scale: f32,
    cur_blur_op: f32,
    cur_border_op: f32,
    cur_tint: windows::UI::Color,
    active_morph: Option<(Instant, u32, Vec<MorphSample>)>,
    surface_w_dip: f32,
    surface_h_dip: f32,
    last_eyes_visible: bool,
    last_tab_rect: Option<RectF>,
    last_sub_rect: Option<RectF>,
}

impl IslandVisual {
    pub fn attach(
        device: &RenderDevice,
        hwnd: HWND,
        canvas_w_dip: f32,
        canvas_h_dip: f32,
        scale: f32,
        initial_shape: IslandShape,
        theme: &Theme,
    ) -> Result<Self> {
        let c = &device.compositor;
        let desktop_interop: ICompositorDesktopInterop = c.cast()?;
        let target = unsafe { desktop_interop.CreateDesktopWindowTarget(hwnd, true)? };

        let root = c.CreateContainerVisual()?;
        let root_sz = Vector2 {
            X: (canvas_w_dip * scale).round(),
            Y: (canvas_h_dip * scale).round(),
        };
        root.SetSize(root_sz)?;
        target.SetRoot(&root)?;

        let full = Vector2 { X: 1.0, Y: 1.0 };

        // Canvas-space notch shell clipped to true concave-ear `CompositionPathGeometry`
        let shell = c.CreateContainerVisual()?;
        shell.SetSize(root_sz)?;
        let init_path = build_notch_path(device.d2d_factory(), initial_shape, scale)?;
        let clip_geom = c.CreatePathGeometryWithPath(&init_path)?;
        let clip: CompositionGeometricClip = c.CreateGeometricClip()?;
        clip.SetGeometry(&clip_geom)?;
        shell.SetClip(&clip)?;

        // Backdrop Acrylic layer (shared across Collapsed, Osd, and Expanded)
        let backdrop = c.CreateSpriteVisual()?;
        backdrop.SetRelativeSizeAdjustment(full)?;
        backdrop.SetOpacity(0.0)?;

        // Adaptive tint layer
        let tint_brush = c.CreateColorBrush()?;
        let tint_visual = c.CreateSpriteVisual()?;
        tint_visual.SetRelativeSizeAdjustment(full)?;
        tint_visual.SetBrush(&tint_brush)?;

        // GPU-sliding subtle translucent active tab pill (canvas coordinates)
        let tab_pill_geom = c.CreateRoundedRectangleGeometry()?;
        let tab_pill_clip = c.CreateGeometricClip()?;
        tab_pill_clip.SetGeometry(&tab_pill_geom)?;
        let tab_pill_brush = c.CreateColorBrush()?;
        let tab_pill_visual = c.CreateSpriteVisual()?;
        tab_pill_visual.SetClip(&tab_pill_clip)?;
        tab_pill_visual.SetBrush(&tab_pill_brush)?;
        tab_pill_visual.SetIsVisible(false)?;

        // GPU-sliding secondary pill (Settings `常规/AI 模型` & Shelf `复制拖出/移动拖出`)
        let sub_pill_geom = c.CreateRoundedRectangleGeometry()?;
        let sub_pill_clip = c.CreateGeometricClip()?;
        sub_pill_clip.SetGeometry(&sub_pill_geom)?;
        let sub_pill_brush = c.CreateColorBrush()?;
        let sub_pill_visual = c.CreateSpriteVisual()?;
        sub_pill_visual.SetClip(&sub_pill_clip)?;
        sub_pill_visual.SetBrush(&sub_pill_brush)?;
        sub_pill_visual.SetIsVisible(false)?;

        // Direct2D content surface (always stays at canvas Offset = (0,0), exact 1:1 pixels!)
        let surface = device.create_surface(root_sz.X, root_sz.Y)?;
        let content_brush = c.CreateSurfaceBrushWithSurface(&surface)?;
        content_brush.SetStretch(CompositionStretch::None)?;
        content_brush.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::NearestNeighbor)?;
        let content_visual = c.CreateSpriteVisual()?;
        content_visual.SetSize(root_sz)?;
        content_visual.SetBrush(&content_brush)?;

        // Pure-white GPU Buddy Eyes rig (no neon cyan aura!)
        let eyes_layer = c.CreateContainerVisual()?;
        let eyes_sz = Vector2 {
            X: root_sz.X,
            Y: (EYE_NOTCH_H_DIP * scale).round(),
        };
        eyes_layer.SetSize(eyes_sz)?;
        eyes_layer.SetCenterPoint(Vector3 {
            X: eyes_sz.X * 0.5,
            Y: eyes_sz.Y * 0.5,
            Z: 0.0,
        })?;
        eyes_layer.SetIsVisible(false)?;
        eyes_layer.SetOpacity(0.0)?;

        let eye_surface = device.create_surface(EYE_TEX_W as f32, EYE_TEX_H as f32)?;
        let _ = device.upload_bgra_surface(
            &eye_surface,
            EYE_TEX_W,
            EYE_TEX_H,
            &build_eye_core_bgra(),
        );
        let eye_brush = c.CreateSurfaceBrushWithSurface(&eye_surface)?;
        eye_brush.SetStretch(CompositionStretch::Fill)?;
        eye_brush.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::Linear)?;

        let make_eye = |x_center_dip: f32| -> Result<SpriteVisual> {
            let v = c.CreateSpriteVisual()?;
            let w = EYE_BASE_W_DIP * scale;
            let h = EYE_BASE_H_DIP * scale;
            v.SetSize(Vector2 { X: w, Y: h })?;
            v.SetCenterPoint(Vector3 {
                X: w * 0.5,
                Y: h * 0.5,
                Z: 0.0,
            })?;
            v.SetOffset(Vector3 {
                X: x_center_dip * scale - w * 0.5,
                Y: (EYE_NOTCH_H_DIP * 0.5) * scale - h * 0.5,
                Z: 0.0,
            })?;
            v.SetBrush(&eye_brush)?;
            Ok(v)
        };
        let cx_dip = canvas_w_dip * 0.5;
        let left_eye = make_eye(cx_dip - EYE_GAP_DIP)?;
        let right_eye = make_eye(cx_dip + EYE_GAP_DIP)?;
        let eye_kids = eyes_layer.Children()?;
        eye_kids.InsertAtTop(&left_eye)?;
        eye_kids.InsertAtTop(&right_eye)?;

        // Whisper-thin open inner rim (dissolves smoothly to alpha 0 at top ear tips!)
        let init_border_path = build_notch_border_path(device.d2d_factory(), initial_shape, scale)?;
        let border_geom = c.CreatePathGeometryWithPath(&init_border_path)?;
        let border_brush = c.CreateLinearGradientBrush()?;
        border_brush.SetMappingMode(CompositionMappingMode::Absolute)?;
        border_brush.SetExtendMode(CompositionGradientExtendMode::Clamp)?;
        border_brush.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        border_brush.SetEndPoint(Vector2 {
            X: 0.0,
            Y: BORDER_FADE_END_DIP * scale,
        })?;
        let border_stop_top = c.CreateColorGradientStopWithOffsetAndColor(
            0.0,
            to_winrt_color(theme.border_bottom.with_alpha(0.0)),
        )?;
        let border_stop_ear = c.CreateColorGradientStopWithOffsetAndColor(
            0.18,
            to_winrt_color(theme.border_bottom.with_alpha(theme.border_bottom.a * 0.06)),
        )?;
        let border_stop_mid = c.CreateColorGradientStopWithOffsetAndColor(
            0.55,
            to_winrt_color(theme.border_bottom.with_alpha(theme.border_bottom.a * 0.55)),
        )?;
        let border_stop_bot = c.CreateColorGradientStopWithOffsetAndColor(
            1.0,
            to_winrt_color(theme.border_bottom),
        )?;
        let stops = border_brush.ColorStops()?;
        stops.Append(&border_stop_top)?;
        stops.Append(&border_stop_ear)?;
        stops.Append(&border_stop_mid)?;
        stops.Append(&border_stop_bot)?;
        let border_shape = c.CreateSpriteShapeWithGeometry(&border_geom)?;
        border_shape.SetStrokeThickness((1.6 * scale).max(1.2))?;
        border_shape.SetStrokeStartCap(CompositionStrokeCap::Flat)?;
        border_shape.SetStrokeEndCap(CompositionStrokeCap::Flat)?;
        border_shape.SetStrokeLineJoin(CompositionStrokeLineJoin::Round)?;
        border_shape.SetStrokeBrush(&border_brush)?;
        let border_visual = c.CreateShapeVisual()?;
        border_visual.SetSize(root_sz)?;
        border_visual.SetOpacity(0.0)?;
        border_visual.Shapes()?.Append(&border_shape)?;

        let shell_children = shell.Children()?;
        shell_children.InsertAtTop(&backdrop)?;
        shell_children.InsertAtTop(&tint_visual)?;
        shell_children.InsertAtTop(&tab_pill_visual)?;
        shell_children.InsertAtTop(&sub_pill_visual)?;
        shell_children.InsertAtTop(&content_visual)?;
        shell_children.InsertAtTop(&eyes_layer)?;
        shell_children.InsertAtTop(&border_visual)?;

        root.Children()?.InsertAtTop(&shell)?;

        let mut vis = Self {
            _target: target,
            _root: root,
            shell,
            clip,
            clip_geom,
            backdrop,
            tint_brush,
            border_visual,
            border_geom,
            border_shape,
            border_brush,
            border_stop_top,
            border_stop_ear,
            border_stop_mid,
            border_stop_bot,
            tab_pill_visual,
            tab_pill_geom,
            tab_pill_brush,
            sub_pill_visual,
            sub_pill_geom,
            sub_pill_brush,
            content_visual,
            content_brush,
            surface,
            eyes_layer,
            left_eye,
            right_eye,
            eye_surface,
            eye_hovered: false,
            eye_size: IslandSize::Normal,
            eye_base_y_px: (EYE_NOTCH_H_DIP * 0.5) * scale - (EYE_BASE_H_DIP * scale) * 0.5,
            eyes_shown_at: Instant::now(),
            cached_blur: false,
            slim_tint: to_winrt_color(theme.slim_tint),
            expanded_tint: to_winrt_color(theme.tint),
            current_mode: IslandMode::Collapsed,
            current_shape: initial_shape,
            current_scale: scale,
            cur_blur_op: 0.0,
            cur_border_op: 0.0,
            cur_tint: to_winrt_color(theme.tint),
            active_morph: None,
            surface_w_dip: canvas_w_dip,
            surface_h_dip: canvas_h_dip,
            last_eyes_visible: false,
            last_tab_rect: None,
            last_sub_rect: None,
        };
        vis.apply_theme(device, theme, IslandMode::Collapsed)?;
        vis.set_shape_immediate(device, initial_shape, scale)?;
        Ok(vis)
    }

    /// Updates GPU Buddy eyes & inner border fade for the active `IslandSize` tier.
    pub fn set_island_size(&mut self, size: IslandSize, scale: f32) {
        self.eye_size = size;
        let (eye_w, eye_h, eye_gap, notch_h, fade_end) = size.eye_metrics();
        let w_px = (self.surface_w_dip * scale).round().max(1.0);
        let _ = self.border_brush.SetEndPoint(Vector2 {
            X: 0.0,
            Y: fade_end * scale,
        });
        let eyes_sz = Vector2 {
            X: w_px,
            Y: (notch_h * scale).round(),
        };
        let _ = self.eyes_layer.SetSize(eyes_sz);
        let _ = self.eyes_layer.SetCenterPoint(Vector3 {
            X: eyes_sz.X * 0.5,
            Y: eyes_sz.Y * 0.5,
            Z: 0.0,
        });
        let cx_dip = self.surface_w_dip * 0.5;
        let base_y_px = (notch_h * 0.5) * scale - (eye_h * scale) * 0.5;
        self.eye_base_y_px = base_y_px;
        for (v, x_dip) in [
            (&self.left_eye, cx_dip - eye_gap),
            (&self.right_eye, cx_dip + eye_gap),
        ] {
            let w = eye_w * scale;
            let h = eye_h * scale;
            let _ = v.StopAnimation(h!("Offset.Y"));
            let _ = v.SetSize(Vector2 { X: w, Y: h });
            let _ = v.SetCenterPoint(Vector3 {
                X: w * 0.5,
                Y: h * 0.5,
                Z: 0.0,
            });
            let _ = v.SetOffset(Vector3 {
                X: x_dip * scale - w * 0.5,
                Y: base_y_px,
                Z: 0.0,
            });
        }
    }

    pub fn recreate_surface(&mut self, device: &RenderDevice, scale: f32) -> Result<()> {
        self.current_scale = scale;
        let w_px = (self.surface_w_dip * scale).round().max(1.0);
        let h_px = (self.surface_h_dip * scale).round().max(1.0);
        let sz = Vector2 { X: w_px, Y: h_px };
        self._root.SetSize(sz)?;
        self.shell.SetSize(sz)?;
        self.border_visual.SetSize(sz)?;
        self.border_shape
            .SetStrokeThickness((1.6 * scale).max(1.2))?;
        self.surface = device.create_surface(w_px, h_px)?;
        self.content_brush.SetSurface(&self.surface)?;
        self.content_visual.SetSize(sz)?;
        let _ = device.upload_bgra_surface(
            &self.eye_surface,
            EYE_TEX_W,
            EYE_TEX_H,
            &build_eye_core_bgra(),
        );
        self.set_island_size(self.eye_size, scale);
        self.set_shape_immediate(device, self.current_shape, scale)?;
        Ok(())
    }

    /// Updates material colors & real Acrylic blur immediately (zero disk write / zero morph jump).
    pub fn apply_theme(&mut self, device: &RenderDevice, theme: &Theme, mode: IslandMode) -> Result<()> {
        if theme.use_host_blur {
            if !self.cached_blur {
                let frosted: CompositionBrush =
                    create_frosted_backdrop_brush(&device.compositor, 28.0)?;
                self.backdrop.SetBrush(&frosted)?;
                self.cached_blur = true;
            }
        } else if self.cached_blur {
            self.backdrop.SetBrush(None::<&CompositionBrush>)?;
            self.cached_blur = false;
        }

        self.slim_tint = to_winrt_color(theme.slim_tint);
        self.expanded_tint = to_winrt_color(theme.tint);
        self.current_mode = mode;

        let has_glass = uses_glass_surface(mode);
        let blur_op = if has_glass && theme.use_host_blur { 1.0 } else { 0.0 };
        let border_op = if has_glass { 1.0 } else { 0.0 };
        let tint_col = if has_glass {
            self.expanded_tint
        } else {
            self.slim_tint
        };
        self.cur_blur_op = blur_op;
        self.cur_border_op = border_op;
        self.cur_tint = tint_col;
        let _ = self.tint_brush.StopAnimation(h!("Color"));
        self.tint_brush.SetColor(tint_col)?;
        let _ = self.backdrop.StopAnimation(h!("Opacity"));
        self.backdrop.SetOpacity(blur_op)?;
        let _ = self.border_visual.StopAnimation(h!("Opacity"));
        self.border_visual.SetOpacity(border_op)?;
        update_border_stops(
            &self.border_stop_top,
            &self.border_stop_ear,
            &self.border_stop_mid,
            &self.border_stop_bot,
            theme.border_bottom,
        )?;
        self.tab_pill_brush
            .SetColor(to_winrt_color(theme.pill_active))?;
        self.sub_pill_brush
            .SetColor(to_winrt_color(theme.pill_active))?;
        Ok(())
    }

    pub fn live_shape(&self) -> IslandShape {
        if let Some((start, dur_ms, ref samples)) = self.active_morph {
            let elapsed_ms = start.elapsed().as_secs_f32() * 1000.0;
            if elapsed_ms < dur_ms as f32 {
                let t = (elapsed_ms / dur_ms.max(1) as f32).clamp(0.0, 1.0);
                return sample_active_morph(samples, t);
            }
        }
        self.current_shape
    }

    pub fn set_shape_immediate(
        &mut self,
        device: &RenderDevice,
        shape: IslandShape,
        scale: f32,
    ) -> Result<()> {
        self.current_shape = shape;
        self.current_scale = scale;
        self.active_morph = None;
        let path = build_notch_path(device.d2d_factory(), shape, scale)?;
        let border_path = build_notch_border_path(device.d2d_factory(), shape, scale)?;
        let new_clip_geom = device.compositor.CreatePathGeometryWithPath(&path)?;
        let new_border_geom = device.compositor.CreatePathGeometryWithPath(&border_path)?;
        self.clip.SetGeometry(&new_clip_geom)?;
        self.border_shape.SetGeometry(&new_border_geom)?;
        self.clip_geom = new_clip_geom;
        self.border_geom = new_border_geom;
        Ok(())
    }

    /// Smoothly morphs the true concave-ear notch silhouette (starting from live in-flight shape!),
    /// material transition (frosted glass <-> slim bar), and choreographed content follow-through at 180Hz.
    #[allow(clippy::too_many_arguments)]
    pub fn animate_to_shape(
        &mut self,
        device: &RenderDevice,
        to: IslandShape,
        mode: IslandMode,
        theme: &Theme,
        scale: f32,
        profile: MotionProfile,
        animate: bool,
        is_osd_pop: bool,
        transition: ContentTransition,
    ) -> Result<()> {
        let from = self.live_shape();
        let prev_blur_op = self.cur_blur_op;
        let prev_border_op = self.cur_border_op;
        let prev_tint = self.cur_tint;

        self.current_shape = to;
        self.current_mode = mode;
        self.current_scale = scale;
        self.slim_tint = to_winrt_color(theme.slim_tint);
        self.expanded_tint = to_winrt_color(theme.tint);

        let has_glass = uses_glass_surface(mode);
        let target_blur_op = if has_glass && theme.use_host_blur { 1.0 } else { 0.0 };
        let target_border_op = if has_glass { 1.0 } else { 0.0 };
        let target_tint = if has_glass {
            self.expanded_tint
        } else {
            self.slim_tint
        };
        let target_content_op = if matches!(mode, IslandMode::Slim | IslandMode::Hidden) {
            0.0
        } else {
            1.0
        };

        self.cur_blur_op = target_blur_op;
        self.cur_border_op = target_border_op;
        self.cur_tint = target_tint;

        if !animate || profile == MotionProfile::Reduced {
            self.set_shape_immediate(device, to, scale)?;
            let _ = self.backdrop.StopAnimation(h!("Opacity"));
            self.backdrop.SetOpacity(target_blur_op)?;
            let _ = self.border_visual.StopAnimation(h!("Opacity"));
            self.border_visual.SetOpacity(target_border_op)?;
            let _ = self.tint_brush.StopAnimation(h!("Color"));
            self.tint_brush.SetColor(target_tint)?;
            let _ = self.content_visual.StopAnimation(h!("Opacity"));
            self.content_visual.SetOpacity(target_content_op)?;
            let _ = self.content_visual.StopAnimation(h!("Offset"));
            self.content_visual
                .SetOffset(Vector3 { X: 0.0, Y: 0.0, Z: 0.0 })?;
            return Ok(());
        }

        let (dur_ms, samples) = sample_morph_keyframes(from, to, CANVAS_W, profile, is_osd_pop);
        let c = &device.compositor;
        let lin = c.CreateLinearEasingFunction()?;
        let ease_out = c.CreateCubicBezierEasingFunction(
            Vector2 { X: 0.22, Y: 1.0 },
            Vector2 { X: 0.36, Y: 1.0 },
        )?;
        let path_anim = c.CreatePathKeyFrameAnimation()?;
        let border_path_anim = c.CreatePathKeyFrameAnimation()?;
        path_anim.SetDuration(ts_ms(dur_ms))?;
        border_path_anim.SetDuration(ts_ms(dur_ms))?;

        for s in &samples {
            let p = build_notch_path(device.d2d_factory(), s.shape, scale)?;
            let bp = build_notch_border_path(device.d2d_factory(), s.shape, scale)?;
            path_anim.InsertKeyFrameWithEasingFunction(s.t, &p, &lin)?;
            border_path_anim.InsertKeyFrameWithEasingFunction(s.t, &bp, &lin)?;
        }

        let end_path = build_notch_path(device.d2d_factory(), to, scale)?;
        let end_border_path = build_notch_border_path(device.d2d_factory(), to, scale)?;
        self.clip_geom.SetPath(&end_path)?;
        self.border_geom.SetPath(&end_border_path)?;
        self.clip_geom.StartAnimation(h!("Path"), &path_anim)?;
        self.border_geom.StartAnimation(h!("Path"), &border_path_anim)?;
        self.active_morph = Some((Instant::now(), dur_ms, samples));

        // Smooth GPU material transitions: ALWAYS set final value BEFORE StartAnimation so it never cancels!
        let mat_ms = dur_ms.clamp(160, 260);
        self.backdrop.SetOpacity(target_blur_op)?;
        if (prev_blur_op - target_blur_op).abs() > 0.001 {
            if let Ok(op_anim) = c.CreateScalarKeyFrameAnimation() {
                let _ = op_anim.SetDuration(ts_ms(mat_ms));
                let _ = op_anim.InsertKeyFrame(0.0, prev_blur_op);
                let _ = op_anim.InsertKeyFrameWithEasingFunction(1.0, target_blur_op, &ease_out);
                let _ = self.backdrop.StartAnimation(h!("Opacity"), &op_anim);
            }
        }

        self.border_visual.SetOpacity(target_border_op)?;
        if (prev_border_op - target_border_op).abs() > 0.001 {
            if let Ok(b_anim) = c.CreateScalarKeyFrameAnimation() {
                let _ = b_anim.SetDuration(ts_ms(mat_ms));
                let _ = b_anim.InsertKeyFrame(0.0, prev_border_op);
                let _ = b_anim.InsertKeyFrameWithEasingFunction(1.0, target_border_op, &ease_out);
                let _ = self.border_visual.StartAnimation(h!("Opacity"), &b_anim);
            }
        }

        self.tint_brush.SetColor(target_tint)?;
        if prev_tint != target_tint {
            if let Ok(col_anim) = c.CreateColorKeyFrameAnimation() {
                let _ = col_anim.SetDuration(ts_ms(mat_ms));
                let _ = col_anim.InsertKeyFrame(0.0, prev_tint);
                let _ = col_anim.InsertKeyFrameWithEasingFunction(1.0, target_tint, &ease_out);
                let _ = self.tint_brush.StartAnimation(h!("Color"), &col_anim);
            }
        }

        // Choreographed follow-through on content (always settles at Offset=(0,0,0) for crisp 125% DPI text!)
        let zero = Vector3 { X: 0.0, Y: 0.0, Z: 0.0 };
        let soft_ease = c.CreateCubicBezierEasingFunction(
            Vector2 { X: 0.16, Y: 1.0 },
            Vector2 { X: 0.30, Y: 1.0 },
        )?;
        match transition {
            ContentTransition::EnterExpanded => {
                let op_anim = c.CreateScalarKeyFrameAnimation()?;
                op_anim.SetDuration(ts_ms(220))?;
                op_anim.SetDelayTime(ts_ms(30))?;
                op_anim.InsertKeyFrame(0.0, 0.0)?;
                op_anim.InsertKeyFrameWithEasingFunction(1.0, 1.0, &soft_ease)?;
                self.content_visual.SetOpacity(1.0)?;
                self.content_visual.StartAnimation(h!("Opacity"), &op_anim)?;

                let dy_anim = c.CreateVector3KeyFrameAnimation()?;
                dy_anim.SetDuration(ts_ms(250))?;
                dy_anim.SetDelayTime(ts_ms(20))?;
                dy_anim.InsertKeyFrame(0.0, Vector3 { X: 0.0, Y: -8.0 * scale, Z: 0.0 })?;
                dy_anim.InsertKeyFrameWithEasingFunction(1.0, zero, &soft_ease)?;
                self.content_visual.SetOffset(zero)?;
                self.content_visual.StartAnimation(h!("Offset"), &dy_anim)?;
            }
            ContentTransition::CollapseToPill => {
                let op_anim = c.CreateScalarKeyFrameAnimation()?;
                op_anim.SetDuration(ts_ms(220))?;
                op_anim.InsertKeyFrame(0.0, 0.0)?;
                op_anim.InsertKeyFrame(0.38, 0.0)?;
                op_anim.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease_out)?;
                self.content_visual.SetOpacity(1.0)?;
                self.content_visual.StartAnimation(h!("Opacity"), &op_anim)?;

                let dy_anim = c.CreateVector3KeyFrameAnimation()?;
                dy_anim.SetDuration(ts_ms(220))?;
                dy_anim.SetDelayTime(ts_ms(60))?;
                dy_anim.InsertKeyFrame(0.0, Vector3 { X: 0.0, Y: -5.0 * scale, Z: 0.0 })?;
                dy_anim.InsertKeyFrameWithEasingFunction(1.0, zero, &ease_out)?;
                self.content_visual.SetOffset(zero)?;
                self.content_visual.StartAnimation(h!("Offset"), &dy_anim)?;
            }
            ContentTransition::CollapseToThin => {
                let op_anim = c.CreateScalarKeyFrameAnimation()?;
                op_anim.SetDuration(ts_ms(120))?;
                op_anim.InsertKeyFrameWithEasingFunction(1.0, 0.0, &ease_out)?;
                self.content_visual.SetOpacity(0.0)?;
                self.content_visual.StartAnimation(h!("Opacity"), &op_anim)?;
                let _ = self.content_visual.StopAnimation(h!("Offset"));
                self.content_visual.SetOffset(zero)?;
            }
            ContentTransition::WakeFromThin => {
                let op_anim = c.CreateScalarKeyFrameAnimation()?;
                op_anim.SetDuration(ts_ms(200))?;
                op_anim.SetDelayTime(ts_ms(45))?;
                op_anim.InsertKeyFrame(0.0, 0.0)?;
                op_anim.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease_out)?;
                self.content_visual.SetOpacity(1.0)?;
                self.content_visual.StartAnimation(h!("Opacity"), &op_anim)?;

                let dy_anim = c.CreateVector3KeyFrameAnimation()?;
                dy_anim.SetDuration(ts_ms(210))?;
                dy_anim.SetDelayTime(ts_ms(35))?;
                dy_anim.InsertKeyFrame(0.0, Vector3 { X: 0.0, Y: -4.0 * scale, Z: 0.0 })?;
                dy_anim.InsertKeyFrameWithEasingFunction(1.0, zero, &ease_out)?;
                self.content_visual.SetOffset(zero)?;
                self.content_visual.StartAnimation(h!("Offset"), &dy_anim)?;
            }
            ContentTransition::PopOverlay => {
                let op_anim = c.CreateScalarKeyFrameAnimation()?;
                op_anim.SetDuration(ts_ms(180))?;
                op_anim.InsertKeyFrame(0.0, 0.0)?;
                op_anim.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease_out)?;
                self.content_visual.SetOpacity(1.0)?;
                self.content_visual.StartAnimation(h!("Opacity"), &op_anim)?;

                let dy_anim = c.CreateVector3KeyFrameAnimation()?;
                dy_anim.SetDuration(ts_ms(200))?;
                dy_anim.InsertKeyFrame(0.0, Vector3 { X: 0.0, Y: -5.0 * scale, Z: 0.0 })?;
                dy_anim.InsertKeyFrameWithEasingFunction(1.0, zero, &ease_out)?;
                self.content_visual.SetOffset(zero)?;
                self.content_visual.StartAnimation(h!("Offset"), &dy_anim)?;
            }
            ContentTransition::SlideTab(dir) => {
                let op_anim = c.CreateScalarKeyFrameAnimation()?;
                op_anim.SetDuration(ts_ms(180))?;
                op_anim.InsertKeyFrame(0.0, 0.0)?;
                op_anim.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease_out)?;
                self.content_visual.SetOpacity(1.0)?;
                self.content_visual.StartAnimation(h!("Opacity"), &op_anim)?;

                let dx_anim = c.CreateVector3KeyFrameAnimation()?;
                dx_anim.SetDuration(ts_ms(210))?;
                dx_anim.InsertKeyFrame(0.0, Vector3 { X: dir * 16.0 * scale, Y: 0.0, Z: 0.0 })?;
                dx_anim.InsertKeyFrameWithEasingFunction(1.0, zero, &ease_out)?;
                self.content_visual.SetOffset(zero)?;
                self.content_visual.StartAnimation(h!("Offset"), &dx_anim)?;
            }
            ContentTransition::None => {
                let _ = self.content_visual.StopAnimation(h!("Opacity"));
                self.content_visual.SetOpacity(target_content_op)?;
                let _ = self.content_visual.StopAnimation(h!("Offset"));
                self.content_visual.SetOffset(zero)?;
            }
        }
        Ok(())
    }

    /// Shows/hides and GPU-glides the subtle translucent active tab pill in **canvas DIPs**.
    /// Always inserts an explicit `0.0` keyframe (`prev_r`) so there is ZERO jump.
    pub fn set_tab_pill(
        &mut self,
        device: &RenderDevice,
        visible: bool,
        to_r: RectF,
        scale: f32,
        profile: MotionProfile,
        animate: bool,
    ) -> Result<()> {
        let was_visible = self.last_tab_rect.is_some();
        self.tab_pill_visual.SetIsVisible(visible)?;
        if !visible {
            let _ = self.tab_pill_visual.StopAnimation(h!("Opacity"));
            let _ = self.tab_pill_visual.SetOpacity(0.0);
            self.last_tab_rect = None;
            return Ok(());
        }

        let c = &device.compositor;
        if !was_visible {
            self.tab_pill_visual.SetOpacity(1.0)?;
            if profile != MotionProfile::Reduced {
                if let (Ok(ease), Ok(op_anim)) = (
                    c.CreateCubicBezierEasingFunction(
                        Vector2 { X: 0.22, Y: 1.0 },
                        Vector2 { X: 0.36, Y: 1.0 },
                    ),
                    c.CreateScalarKeyFrameAnimation(),
                ) {
                    let _ = op_anim.SetDuration(ts_ms(180));
                    let _ = op_anim.SetDelayTime(ts_ms(25));
                    let _ = op_anim.InsertKeyFrame(0.0, 0.0);
                    let _ = op_anim.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease);
                    let _ = self.tab_pill_visual.StartAnimation(h!("Opacity"), &op_anim);
                }
            }
        }

        let prev_r = self.last_tab_rect.unwrap_or(to_r);
        self.last_tab_rect = Some(to_r);
        let rad = to_r.h * 0.5 * scale;

        let end_off = Vector3 {
            X: to_r.x * scale,
            Y: to_r.y * scale,
            Z: 0.0,
        };
        let end_sz = Vector2 {
            X: to_r.w * scale,
            Y: to_r.h * scale,
        };

        if !animate
            || profile == MotionProfile::Reduced
            || ((prev_r.x - to_r.x).abs() < 0.5 && (prev_r.w - to_r.w).abs() < 0.5)
        {
            let _ = self.tab_pill_visual.StopAnimation(h!("Offset"));
            let _ = self.tab_pill_visual.StopAnimation(h!("Size"));
            let _ = self.tab_pill_geom.StopAnimation(h!("Size"));
            self.tab_pill_visual.SetOffset(end_off)?;
            self.tab_pill_visual.SetSize(end_sz)?;
            self.tab_pill_geom.SetSize(end_sz)?;
            self.tab_pill_geom
                .SetCornerRadius(Vector2 { X: rad, Y: rad })?;
            return Ok(());
        }

        let (dur_ms, samples) =
            sample_pill_slide_keyframes(prev_r.x, prev_r.w, to_r.x, to_r.w, profile);
        let lin = c.CreateLinearEasingFunction()?;
        let dur = ts_ms(dur_ms);
        let off_anim = c.CreateVector3KeyFrameAnimation()?;
        let sz_anim = c.CreateVector2KeyFrameAnimation()?;
        off_anim.SetDuration(dur)?;
        sz_anim.SetDuration(dur)?;

        for &(t, x, w) in &samples {
            off_anim.InsertKeyFrameWithEasingFunction(
                t,
                Vector3 {
                    X: x * scale,
                    Y: to_r.y * scale,
                    Z: 0.0,
                },
                &lin,
            )?;
            sz_anim.InsertKeyFrameWithEasingFunction(
                t,
                Vector2 {
                    X: w * scale,
                    Y: to_r.h * scale,
                },
                &lin,
            )?;
        }

        self.tab_pill_geom
            .SetCornerRadius(Vector2 { X: rad, Y: rad })?;
        self.tab_pill_visual.SetOffset(end_off)?;
        self.tab_pill_visual.SetSize(end_sz)?;
        self.tab_pill_geom.SetSize(end_sz)?;

        self.tab_pill_visual.StartAnimation(h!("Offset"), &off_anim)?;
        self.tab_pill_visual.StartAnimation(h!("Size"), &sz_anim)?;
        self.tab_pill_geom.StartAnimation(h!("Size"), &sz_anim)?;
        Ok(())
    }

    /// Shows/hides and 180Hz-GPU-glides the secondary pill (Settings sub-tabs & Shelf Copy/Move).
    pub fn set_sub_pill(
        &mut self,
        device: &RenderDevice,
        visible: bool,
        to_r: RectF,
        scale: f32,
        profile: MotionProfile,
        animate: bool,
    ) -> Result<()> {
        let was_visible = self.last_sub_rect.is_some();
        self.sub_pill_visual.SetIsVisible(visible)?;
        if !visible {
            let _ = self.sub_pill_visual.StopAnimation(h!("Opacity"));
            let _ = self.sub_pill_visual.SetOpacity(0.0);
            self.last_sub_rect = None;
            return Ok(());
        }

        let c = &device.compositor;
        if !was_visible {
            self.sub_pill_visual.SetOpacity(1.0)?;
            if profile != MotionProfile::Reduced {
                if let (Ok(ease), Ok(op_anim)) = (
                    c.CreateCubicBezierEasingFunction(
                        Vector2 { X: 0.22, Y: 1.0 },
                        Vector2 { X: 0.36, Y: 1.0 },
                    ),
                    c.CreateScalarKeyFrameAnimation(),
                ) {
                    let _ = op_anim.SetDuration(ts_ms(180));
                    let _ = op_anim.SetDelayTime(ts_ms(25));
                    let _ = op_anim.InsertKeyFrame(0.0, 0.0);
                    let _ = op_anim.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease);
                    let _ = self.sub_pill_visual.StartAnimation(h!("Opacity"), &op_anim);
                }
            }
        }

        let prev_r = self.last_sub_rect.unwrap_or(to_r);
        self.last_sub_rect = Some(to_r);
        let rad = to_r.h * 0.5 * scale;

        let end_off = Vector3 {
            X: to_r.x * scale,
            Y: to_r.y * scale,
            Z: 0.0,
        };
        let end_sz = Vector2 {
            X: to_r.w * scale,
            Y: to_r.h * scale,
        };

        if !animate
            || profile == MotionProfile::Reduced
            || (prev_r.y - to_r.y).abs() > 1.0
            || ((prev_r.x - to_r.x).abs() < 0.5 && (prev_r.w - to_r.w).abs() < 0.5)
        {
            let _ = self.sub_pill_visual.StopAnimation(h!("Offset"));
            let _ = self.sub_pill_visual.StopAnimation(h!("Size"));
            let _ = self.sub_pill_geom.StopAnimation(h!("Size"));
            self.sub_pill_visual.SetOffset(end_off)?;
            self.sub_pill_visual.SetSize(end_sz)?;
            self.sub_pill_geom.SetSize(end_sz)?;
            self.sub_pill_geom
                .SetCornerRadius(Vector2 { X: rad, Y: rad })?;
            return Ok(());
        }

        let (dur_ms, samples) =
            sample_pill_slide_keyframes(prev_r.x, prev_r.w, to_r.x, to_r.w, profile);
        let lin = c.CreateLinearEasingFunction()?;
        let dur = ts_ms(dur_ms);
        let off_anim = c.CreateVector3KeyFrameAnimation()?;
        let sz_anim = c.CreateVector2KeyFrameAnimation()?;
        off_anim.SetDuration(dur)?;
        sz_anim.SetDuration(dur)?;

        for &(t, x, w) in &samples {
            off_anim.InsertKeyFrameWithEasingFunction(
                t,
                Vector3 {
                    X: x * scale,
                    Y: to_r.y * scale,
                    Z: 0.0,
                },
                &lin,
            )?;
            sz_anim.InsertKeyFrameWithEasingFunction(
                t,
                Vector2 {
                    X: w * scale,
                    Y: to_r.h * scale,
                },
                &lin,
            )?;
        }

        self.sub_pill_geom
            .SetCornerRadius(Vector2 { X: rad, Y: rad })?;
        self.sub_pill_visual.SetOffset(end_off)?;
        self.sub_pill_visual.SetSize(end_sz)?;
        self.sub_pill_geom.SetSize(end_sz)?;

        self.sub_pill_visual.StartAnimation(h!("Offset"), &off_anim)?;
        self.sub_pill_visual.StartAnimation(h!("Size"), &sz_anim)?;
        self.sub_pill_geom.StartAnimation(h!("Size"), &sz_anim)?;
        Ok(())
    }

    pub fn set_eyes_visible(
        &mut self,
        device: &RenderDevice,
        visible: bool,
        profile: MotionProfile,
        delayed_enter: bool,
    ) {
        let was = self.last_eyes_visible;
        if visible == was {
            return;
        }
        self.last_eyes_visible = visible;
        let c = &device.compositor;
        if visible {
            self.eyes_shown_at = Instant::now();
            let _ = self.eyes_layer.SetIsVisible(true);
            self.eye_hovered = false;
            self.spring_eyes_offset(device, 0.0, 0.0, MotionProfile::Reduced);
            let _ = self.eyes_layer.StopAnimation(h!("Opacity"));
            let _ = self.eyes_layer.StopAnimation(h!("Scale"));
            let _ = self.eyes_layer.StopAnimation(h!("Scale.X"));
            let _ = self.eyes_layer.StopAnimation(h!("Scale.Y"));
            let _ = self.eyes_layer.SetOpacity(1.0);
            let _ = self.eyes_layer.SetScale(Vector3 { X: 1.0, Y: 1.0, Z: 1.0 });
            if profile != MotionProfile::Reduced {
                let delay = if delayed_enter { 70 } else { 0 };
                if let (Ok(ease), Ok(op), Ok(sc)) = (
                    c.CreateCubicBezierEasingFunction(
                        Vector2 { X: 0.22, Y: 1.0 },
                        Vector2 { X: 0.36, Y: 1.0 },
                    ),
                    c.CreateScalarKeyFrameAnimation(),
                    c.CreateVector3KeyFrameAnimation(),
                ) {
                    let _ = op.SetDuration(ts_ms(180));
                    let _ = op.SetDelayTime(ts_ms(delay));
                    let _ = op.InsertKeyFrame(0.0, 0.0);
                    let _ = op.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease);
                    let _ = self.eyes_layer.StartAnimation(h!("Opacity"), &op);

                    let _ = sc.SetDuration(ts_ms(if profile == MotionProfile::Bouncy { 240 } else { 190 }));
                    let _ = sc.SetDelayTime(ts_ms(delay));
                    if profile == MotionProfile::Bouncy {
                        let _ = sc.InsertKeyFrame(0.0, Vector3 { X: 0.72, Y: 0.72, Z: 1.0 });
                        let _ = sc.InsertKeyFrameWithEasingFunction(
                            0.68,
                            Vector3 { X: 1.04, Y: 1.04, Z: 1.0 },
                            &ease,
                        );
                    } else {
                        let _ = sc.InsertKeyFrame(0.0, Vector3 { X: 0.82, Y: 0.82, Z: 1.0 });
                    }
                    let _ = sc.InsertKeyFrameWithEasingFunction(
                        1.0,
                        Vector3 { X: 1.0, Y: 1.0, Z: 1.0 },
                        &ease,
                    );
                    let _ = self.eyes_layer.StartAnimation(h!("Scale"), &sc);
                }
            }
        } else {
            let _ = self.eyes_layer.StopAnimation(h!("Opacity"));
            let _ = self.eyes_layer.StopAnimation(h!("Scale"));
            let _ = self.eyes_layer.StopAnimation(h!("Scale.X"));
            let _ = self.eyes_layer.StopAnimation(h!("Scale.Y"));
            let _ = self.left_eye.StopAnimation(h!("Offset.Y"));
            let _ = self.right_eye.StopAnimation(h!("Offset.Y"));
            let lo = self.left_eye.Offset().unwrap_or_default();
            let ro = self.right_eye.Offset().unwrap_or_default();
            let _ = self.left_eye.SetOffset(Vector3 {
                X: lo.X,
                Y: self.eye_base_y_px,
                Z: 0.0,
            });
            let _ = self.right_eye.SetOffset(Vector3 {
                X: ro.X,
                Y: self.eye_base_y_px,
                Z: 0.0,
            });
            if profile == MotionProfile::Reduced {
                let _ = self.eyes_layer.SetOpacity(0.0);
                let _ = self.eyes_layer.SetIsVisible(false);
            } else {
                let _ = self.eyes_layer.SetOpacity(0.0);
                let _ = self.eyes_layer.SetScale(Vector3 { X: 0.78, Y: 0.78, Z: 1.0 });
                if let (Ok(ease), Ok(op), Ok(sc)) = (
                    c.CreateCubicBezierEasingFunction(
                        Vector2 { X: 0.22, Y: 1.0 },
                        Vector2 { X: 0.36, Y: 1.0 },
                    ),
                    c.CreateScalarKeyFrameAnimation(),
                    c.CreateVector3KeyFrameAnimation(),
                ) {
                    let _ = op.SetDuration(ts_ms(100));
                    let _ = op.InsertKeyFrame(0.0, 1.0);
                    let _ = op.InsertKeyFrameWithEasingFunction(1.0, 0.0, &ease);
                    let _ = self.eyes_layer.StartAnimation(h!("Opacity"), &op);

                    let _ = sc.SetDuration(ts_ms(100));
                    let _ = sc.InsertKeyFrame(0.0, Vector3 { X: 1.0, Y: 1.0, Z: 1.0 });
                    let _ = sc.InsertKeyFrameWithEasingFunction(
                        1.0,
                        Vector3 { X: 0.78, Y: 0.78, Z: 1.0 },
                        &ease,
                    );
                    let _ = self.eyes_layer.StartAnimation(h!("Scale"), &sc);
                }
            }
        }
    }

    fn spring_eyes_offset(&self, device: &RenderDevice, tx: f32, ty: f32, profile: MotionProfile) {
        if profile == MotionProfile::Reduced {
            let _ = self.eyes_layer.StopAnimation(h!("Offset.X"));
            let _ = self.eyes_layer.StopAnimation(h!("Offset.Y"));
            let _ = self.eyes_layer.SetOffset(Vector3 {
                X: tx,
                Y: ty,
                Z: 0.0,
            });
            return;
        }
        let c = &device.compositor;
        let start_axis = |prop: &windows_core::HSTRING, val: f32| {
            if let Ok(sp) = c.CreateSpringScalarAnimation() {
                let _ = sp.SetDampingRatio(0.76);
                let _ = sp.SetPeriod(ts_ms(95));
                if let Ok(boxed) = PropertyValue::CreateSingle(val) {
                    if let Ok(iref) = boxed.cast::<IReference<f32>>() {
                        let _ = sp.SetFinalValue(&iref);
                        let _ = self.eyes_layer.StartAnimation(prop, &sp);
                    }
                }
            }
        };
        start_axis(h!("Offset.X"), tx);
        start_axis(h!("Offset.Y"), ty);
    }

    /// Continuous 180Hz native spring look tracking (preserves live velocity — ZERO teleport!).
    pub fn animate_eyes_look(
        &mut self,
        device: &RenderDevice,
        dx: f32,
        dy: f32,
        hovered: bool,
        scale: f32,
        profile: MotionProfile,
    ) {
        if !self.last_eyes_visible {
            return;
        }
        // Subtle curved arc within the 248×48 pitch-black notch
        let tx = dx.clamp(-1.0, 1.0) * 22.0 * scale;
        let ty = (dy.clamp(-1.0, 1.0) * 4.2 + dx * dx * 2.0) * scale;
        self.spring_eyes_offset(device, tx, ty, profile);

        if hovered != self.eye_hovered {
            self.eye_hovered = hovered;
            let s = if hovered { 1.10 } else { 1.0 };
            let target = Vector3 { X: s, Y: s, Z: 1.0 };
            let _ = self.left_eye.SetScale(target);
            let _ = self.right_eye.SetScale(target);
            if profile != MotionProfile::Reduced {
                if let (Ok(ease), Ok(sc)) = (
                    device.compositor.CreateCubicBezierEasingFunction(
                        Vector2 { X: 0.22, Y: 1.0 },
                        Vector2 { X: 0.36, Y: 1.0 },
                    ),
                    device.compositor.CreateVector3KeyFrameAnimation(),
                ) {
                    let _ = sc.SetDuration(ts_ms(160));
                    let _ = sc.InsertKeyFrameWithEasingFunction(1.0, target, &ease);
                    let _ = self.left_eye.StartAnimation(h!("Scale"), &sc);
                    let _ = self.right_eye.StartAnimation(h!("Scale"), &sc);
                }
            }
        }
    }

    /// Organic 180Hz GPU squash-and-stretch blink with gentle anticipation.
    pub fn animate_eyes_blink(&self, device: &RenderDevice, profile: MotionProfile) {
        if !self.last_eyes_visible || profile == MotionProfile::Reduced {
            return;
        }
        let dur_ms = if profile == MotionProfile::Bouncy { 260 } else { 180 };
        let Ok(kf) = device.compositor.CreateVector3KeyFrameAnimation() else {
            return;
        };
        let _ = kf.SetDuration(ts_ms(dur_ms));
        let _ = kf.InsertKeyFrame(0.0, Vector3 { X: 1.0, Y: 1.0, Z: 1.0 });
        if profile == MotionProfile::Bouncy {
            let _ = kf.InsertKeyFrame(0.14, Vector3 { X: 0.96, Y: 1.06, Z: 1.0 });
            let _ = kf.InsertKeyFrame(0.42, Vector3 { X: 1.18, Y: 0.08, Z: 1.0 });
            let _ = kf.InsertKeyFrame(0.76, Vector3 { X: 0.96, Y: 1.05, Z: 1.0 });
        } else {
            let _ = kf.InsertKeyFrame(0.45, Vector3 { X: 1.08, Y: 0.10, Z: 1.0 });
        }
        let _ = kf.InsertKeyFrame(1.0, Vector3 { X: 1.0, Y: 1.0, Z: 1.0 });
        let _ = self.left_eye.StartAnimation(h!("Scale"), &kf);
        let _ = self.right_eye.StartAnimation(h!("Scale"), &kf);
    }

    /// Natural, upright 180Hz GPU music rhythm: uniform breathing scale on `eyes_layer`
    /// plus a subtle synchronized vertical nod on `left_eye`/`right_eye` (zero distortion,
    /// zero seesaw tilt, and zero collision with per-eye blinks or cursor look tracking).
    pub fn animate_eyes_rhythm(
        &self,
        device: &RenderDevice,
        level: f32,
        phase: f32,
        playing: bool,
        profile: MotionProfile,
    ) {
        if !self.last_eyes_visible || self.eyes_shown_at.elapsed().as_millis() < 260 {
            return;
        }
        let c = &device.compositor;
        if profile == MotionProfile::Reduced {
            let _ = self.eyes_layer.StopAnimation(h!("Scale.X"));
            let _ = self.eyes_layer.StopAnimation(h!("Scale.Y"));
            let _ = self.eyes_layer.SetScale(Vector3 { X: 1.0, Y: 1.0, Z: 1.0 });
            let _ = self.left_eye.StopAnimation(h!("Offset.Y"));
            let _ = self.right_eye.StopAnimation(h!("Offset.Y"));
            let lo = self.left_eye.Offset().unwrap_or_default();
            let ro = self.right_eye.Offset().unwrap_or_default();
            let _ = self.left_eye.SetOffset(Vector3 {
                X: lo.X,
                Y: self.eye_base_y_px,
                Z: 0.0,
            });
            let _ = self.right_eye.SetOffset(Vector3 {
                X: ro.X,
                Y: self.eye_base_y_px,
                Z: 0.0,
            });
            return;
        }

        let damping = if profile == MotionProfile::Bouncy {
            0.74
        } else {
            0.90
        };
        let make_spring = |target: f32| {
            let sp = c.CreateSpringScalarAnimation().ok()?;
            let _ = sp.SetDampingRatio(damping);
            let _ = sp.SetPeriod(ts_ms(90));
            let boxed = PropertyValue::CreateSingle(target).ok()?;
            let iref = boxed.cast::<IReference<f32>>().ok()?;
            let _ = sp.SetFinalValue(&iref);
            Some(sp)
        };

        let (target_scale, target_y) = if !playing {
            (1.0, self.eye_base_y_px)
        } else {
            let lvl = level.clamp(0.0, 1.0);
            let breath = ((phase * 2.8).sin() * 0.5 + 0.5) * 0.025;
            let amp = if profile == MotionProfile::Bouncy {
                0.11
            } else {
                0.07
            };
            let s = 1.0 + lvl * amp + breath;
            let nod_px = lvl
                * if profile == MotionProfile::Bouncy {
                    2.8
                } else {
                    1.6
                }
                * self.current_scale;
            (s, self.eye_base_y_px + nod_px)
        };

        if let Some(sp) = make_spring(target_scale) {
            let _ = self.eyes_layer.StartAnimation(h!("Scale.X"), &sp);
            let _ = self.eyes_layer.StartAnimation(h!("Scale.Y"), &sp);
        }
        if let Some(sp) = make_spring(target_y) {
            let _ = self.left_eye.StartAnimation(h!("Offset.Y"), &sp);
            let _ = self.right_eye.StartAnimation(h!("Offset.Y"), &sp);
        }
    }

    /// Crisp damped horizontal micro-shake on Mute / Error OSD feedback.
    pub fn trigger_shake(&self, device: &RenderDevice, scale: f32, profile: MotionProfile) {
        if profile == MotionProfile::Reduced {
            return;
        }
        let (dur_ms, samples) = sample_shake_keyframes(profile);
        let c = &device.compositor;
        let Ok(lin) = c.CreateLinearEasingFunction() else {
            return;
        };
        let Ok(sh_anim) = c.CreateVector3KeyFrameAnimation() else {
            return;
        };
        let _ = sh_anim.SetDuration(ts_ms(dur_ms));
        for &(t, dx) in &samples {
            let _ = sh_anim.InsertKeyFrameWithEasingFunction(
                t,
                Vector3 {
                    X: dx * scale,
                    Y: 0.0,
                    Z: 0.0,
                },
                &lin,
            );
        }
        let _ = self.shell.StartAnimation(h!("Offset"), &sh_anim);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{IdleFace, PillWidget};
    use crate::panels::SettingsTab;
    use crate::presence::target_shape;
    use crate::ui::PanelId;

    #[test]
    fn uses_glass_surface_covers_collapsed_osd_and_expanded() {
        assert!(uses_glass_surface(IslandMode::Collapsed));
        assert!(uses_glass_surface(IslandMode::Osd));
        assert!(uses_glass_surface(IslandMode::TimerBar));
        assert!(uses_glass_surface(IslandMode::Expanded));
        assert!(!uses_glass_surface(IslandMode::Slim));
        assert!(!uses_glass_surface(IslandMode::Hidden));
    }

    #[test]
    fn notch_geometry_metrics_never_invert_across_all_modes() {
        let shapes = [
            target_shape(IslandMode::Hidden, IdleFace::Tool, false, false, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W),
            target_shape(IslandMode::Slim, IdleFace::Tool, false, false, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W),
            target_shape(IslandMode::Collapsed, IdleFace::Tool, true, false, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W),
            target_shape(IslandMode::Collapsed, IdleFace::Tool, false, false, PillWidget::None, true, false, PanelId::Home, None, true, false, 0, 0, IslandSize::Normal, CANVAS_W),
            target_shape(IslandMode::Collapsed, IdleFace::Tool, false, false, PillWidget::None, true, true, PanelId::Home, None, true, false, 0, 0, IslandSize::Large, CANVAS_W),
            target_shape(IslandMode::TimerBar, IdleFace::Tool, false, false, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W),
            target_shape(IslandMode::Osd, IdleFace::Tool, false, false, PillWidget::None, false, false, PanelId::Home, None, false, false, 0, 0, IslandSize::Normal, CANVAS_W),
            target_shape(IslandMode::Expanded, IdleFace::Tool, false, false, PillWidget::None, false, false, PanelId::Home, None, true, true, 2, 0, IslandSize::Large, CANVAS_W),
            target_shape(IslandMode::Expanded, IdleFace::Tool, false, false, PillWidget::None, false, false, PanelId::Home, Some(SettingsTab::General), false, false, 0, 0, IslandSize::Compact, CANVAS_W),
        ];
        for scale in [1.0f32, 1.25f32] {
            for shape in shapes {
                let m = compute_notch_metrics(shape, scale);
                assert!(m.x0 <= m.x_left);
                assert!(m.x1 >= m.x_right);
                assert!(m.e >= 0.0);
                assert!(m.ey >= 0.0);
                assert!(m.ey <= m.y1 - m.r + 0.001);
                assert!(m.r > 0.0);
            }
        }
    }
}
