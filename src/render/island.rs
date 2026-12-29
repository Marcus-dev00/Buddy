//! 180Hz GPU-native `Windows.UI.Composition` visual tree for Buddy's Dynamic Island.
//!
//! Visual hierarchy:
//!   DesktopWindowTarget
//!     └── root (ContainerVisual)
//!           ├── shadow_visual (SpriteVisual: 9-grid Gaussian floating pill shadow)
//!           └── shell (ContainerVisual, clipped to `clip_geom`)
//!                 ├── backdrop (SpriteVisual: real GaussianBlur Acrylic or None)
//!                 ├── tint_visual (SpriteVisual: adaptive tint brush)
//!                 ├── tab_pill_visual (SpriteVisual: GPU-animated liquid active tab pill)
//!                 ├── content_visual (SpriteVisual: Direct2D drawing surface)
//!                 ├── eyes_layer (ContainerVisual: 180Hz GPU Buddy Eyes!)
//!                 │     ├── left_aura, right_aura (2D Gaussian bloom sprite)
//!                 │     └── left_eye, right_eye (subpixel SDF capsule sprite)
//!                 └── border_visual (ShapeVisual: curved vertical-gradient specular rim)
//!
//! Every morph, shadow resize, rounded border update, tab-pill glide, OSD shake,
//! and Buddy Eyes look/blink/rhythm animation executes inside `dwm.exe` on the
//! GPU at native refresh rate (180Hz) with ZERO per-frame Direct2D redraws.

use windows::Foundation::TimeSpan;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBitmapInterpolationMode, CompositionBrush, CompositionColorBrush,
    CompositionColorGradientStop, CompositionDrawingSurface, CompositionGeometricClip,
    CompositionLinearGradientBrush, CompositionMappingMode, CompositionNineGridBrush,
    CompositionObject, CompositionRoundedRectangleGeometry, CompositionStretch,
    CompositionSurfaceBrush, Compositor, ContainerVisual, ShapeVisual, SpriteVisual,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows_core::{h, Interface, Result};
use windows_numerics::{Vector2, Vector3};

use crate::anim::{sample_morph_keyframes, sample_shake_keyframes, sample_tab_pill_keyframes};
use crate::config::{MotionProfile, Rgba, Theme};
use crate::presence::{IslandMode, IslandShape, RectF, CANVAS_W};
use crate::render::acrylic::create_frosted_backdrop_brush;
use crate::render::device::{to_winrt_color, RenderDevice};

const SHADOW_TEX: u32 = 128;
const SHADOW_PAD_DIP: f32 = 24.0;
const SHADOW_INSET_PX: f32 = 44.0;

const AURA_TEX_W: u32 = 96;
const AURA_TEX_H: u32 = 112;
const EYE_TEX_W: u32 = 48;
const EYE_TEX_H: u32 = 68;

const EYE_BASE_W_DIP: f32 = 8.4;
const EYE_BASE_H_DIP: f32 = 13.4;
const AURA_BASE_W_DIP: f32 = 28.0;
const AURA_BASE_H_DIP: f32 = 33.0;
const EYE_GAP_DIP: f32 = 13.5;

fn ts_ms(ms: u32) -> TimeSpan {
    TimeSpan {
        Duration: (ms.max(1) as i64) * 10_000,
    }
}

/// Immediately sets a Composition `Vector2` property so no stale spring overrides it.
fn at_once_v2(c: &Compositor, target: &CompositionObject, prop: &windows_core::HSTRING, val: Vector2) -> Result<()> {
    let kf = c.CreateVector2KeyFrameAnimation()?;
    kf.SetDuration(ts_ms(1))?;
    kf.InsertKeyFrame(1.0, val)?;
    target.StartAnimation(prop, &kf)
}

/// Immediately sets a Composition `Vector3` property so no stale spring overrides it.
fn at_once_v3(c: &Compositor, target: &CompositionObject, prop: &windows_core::HSTRING, val: Vector3) -> Result<()> {
    let kf = c.CreateVector3KeyFrameAnimation()?;
    kf.SetDuration(ts_ms(1))?;
    kf.InsertKeyFrame(1.0, val)?;
    target.StartAnimation(prop, &kf)
}

/// Immediately sets a Composition scalar property so no stale spring overrides it.
fn at_once_scalar(c: &Compositor, target: &CompositionObject, prop: &windows_core::HSTRING, val: f32) -> Result<()> {
    let kf = c.CreateScalarKeyFrameAnimation()?;
    kf.SetDuration(ts_ms(1))?;
    kf.InsertKeyFrame(1.0, val)?;
    target.StartAnimation(prop, &kf)
}

/// Generates a 128×128 premultiplied black SDF rounded-box Gaussian shadow texture.
fn build_shadow_bgra() -> Vec<u8> {
    let mut px = vec![0u8; (SHADOW_TEX * SHADOW_TEX * 4) as usize];
    let half = SHADOW_TEX as f32 * 0.5;
    let bx = half - 24.0 - 20.0;
    let by = bx;
    let r = 20.0f32;
    let sigma = 9.5f32;
    let inv_2s2 = 1.0 / (2.0 * sigma * sigma);
    let peak = 0.62f32;

    for y in 0..SHADOW_TEX {
        for x in 0..SHADOW_TEX {
            let fx = (x as f32 + 0.5 - half).abs() - bx;
            let fy = (y as f32 + 0.5 - half).abs() - by;
            let ox = fx.max(0.0);
            let oy = fy.max(0.0);
            let d = (ox * ox + oy * oy).sqrt() + fx.max(fy).min(0.0) - r;
            let a = if d <= 0.0 {
                peak
            } else {
                peak * (-d * d * inv_2s2).exp()
            };
            let ab = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
            let idx = ((y * SHADOW_TEX + x) * 4) as usize;
            px[idx + 3] = ab;
        }
    }
    px
}

/// Generates a smooth continuous 2D Gaussian bloom texture premultiplied with `accent`.
fn build_aura_bgra(accent: Rgba) -> Vec<u8> {
    let mut px = vec![0u8; (AURA_TEX_W * AURA_TEX_H * 4) as usize];
    let cx = AURA_TEX_W as f32 * 0.5;
    let cy = AURA_TEX_H as f32 * 0.5;
    let sx = 18.0f32;
    let sy = 22.0f32;
    let peak = 0.48f32;

    for y in 0..AURA_TEX_H {
        for x in 0..AURA_TEX_W {
            let dx = (x as f32 + 0.5 - cx) / sx;
            let dy = (y as f32 + 0.5 - cy) / sy;
            let g = (-(dx * dx + dy * dy)).exp();
            // Smooth edge feathering so texture boundary is always exact zero
            let ex = (1.0 - ((x as f32 + 0.5 - cx).abs() / cx)).clamp(0.0, 1.0);
            let ey = (1.0 - ((y as f32 + 0.5 - cy).abs() / cy)).clamp(0.0, 1.0);
            let feather = (ex * 3.0).min(1.0) * (ey * 3.0).min(1.0);
            let a = (peak * g * feather).clamp(0.0, 1.0);
            let idx = ((y * AURA_TEX_W + x) * 4) as usize;
            px[idx] = (accent.b * a * 255.0).round() as u8;
            px[idx + 1] = (accent.g * a * 255.0).round() as u8;
            px[idx + 2] = (accent.r * a * 255.0).round() as u8;
            px[idx + 3] = (a * 255.0).round() as u8;
        }
    }
    px
}

/// Generates a subpixel-antialiased SDF rounded capsule eye sprite (no detached dot).
fn build_eye_core_bgra() -> Vec<u8> {
    let mut px = vec![0u8; (EYE_TEX_W * EYE_TEX_H * 4) as usize];
    let cx = EYE_TEX_W as f32 * 0.5;
    let cy = EYE_TEX_H as f32 * 0.5;
    let half_w = 17.0f32;
    let half_h = 26.0f32;
    let r = 17.0f32;
    let bx = half_w - r;
    let by = half_h - r;

    for y in 0..EYE_TEX_H {
        let v = (y as f32 / (EYE_TEX_H as f32 - 1.0)).clamp(0.0, 1.0);
        // Subtle luminous vertical sheen: warm pure white top -> crisp cool white bottom
        let cr = 1.0 - v * 0.08;
        let cg = 1.0 - v * 0.04;
        let cb = 1.0;

        for x in 0..EYE_TEX_W {
            let fx = (x as f32 + 0.5 - cx).abs() - bx;
            let fy = (y as f32 + 0.5 - cy).abs() - by;
            let ox = fx.max(0.0);
            let oy = fy.max(0.0);
            let d = (ox * ox + oy * oy).sqrt() + fx.max(fy).min(0.0) - r;
            let a = (0.5 - d / 1.35).clamp(0.0, 1.0);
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
    shadow_visual: SpriteVisual,
    shadow_brush: CompositionNineGridBrush,
    shell: ContainerVisual,
    clip_geom: CompositionRoundedRectangleGeometry,
    backdrop: SpriteVisual,
    tint_brush: CompositionColorBrush,
    border_visual: ShapeVisual,
    border_top_stop: CompositionColorGradientStop,
    border_mid_stop: CompositionColorGradientStop,
    border_bot_stop: CompositionColorGradientStop,
    tab_pill_visual: SpriteVisual,
    tab_pill_geom: CompositionRoundedRectangleGeometry,
    tab_pill_brush: CompositionColorBrush,
    tab_pill_border_geom: CompositionRoundedRectangleGeometry,
    tab_pill_border_visual: ShapeVisual,
    tab_pill_border_brush: CompositionColorBrush,
    content_visual: SpriteVisual,
    content_brush: CompositionSurfaceBrush,
    pub surface: CompositionDrawingSurface,

    // 180Hz GPU Buddy Eyes rig
    eyes_layer: ContainerVisual,
    left_aura: SpriteVisual,
    right_aura: SpriteVisual,
    left_eye: SpriteVisual,
    right_eye: SpriteVisual,
    aura_surface: CompositionDrawingSurface,
    eye_surface: CompositionDrawingSurface,
    shadow_surface: CompositionDrawingSurface,
    cached_accent: (u8, u8, u8),
    cached_blur: bool,
    shadow_opacity_base: f32,

    current_shape: IslandShape,
    current_scale: f32,
    surface_w_dip: f32,
    surface_h_dip: f32,
    last_eyes_visible: bool,
    last_tab_rect: Option<RectF>,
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
        root.SetSize(Vector2 {
            X: canvas_w_dip * scale,
            Y: canvas_h_dip * scale,
        })?;
        target.SetRoot(&root)?;

        // Soft 9-grid Gaussian floating pill shadow (behind shell)
        let shadow_surface = device.create_surface(SHADOW_TEX as f32, SHADOW_TEX as f32)?;
        let _ = device.upload_bgra_surface(&shadow_surface, SHADOW_TEX, SHADOW_TEX, &build_shadow_bgra());
        let shadow_surf_brush = c.CreateSurfaceBrushWithSurface(&shadow_surface)?;
        shadow_surf_brush.SetStretch(CompositionStretch::Fill)?;
        shadow_surf_brush.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::Linear)?;
        let shadow_brush = c.CreateNineGridBrush()?;
        shadow_brush.SetSource(&shadow_surf_brush)?;
        shadow_brush.SetInsets(SHADOW_INSET_PX)?;
        shadow_brush.SetInsetScales(scale * 0.55)?;
        let shadow_visual = c.CreateSpriteVisual()?;
        shadow_visual.SetBrush(&shadow_brush)?;

        // Clipped island shell
        let shell = c.CreateContainerVisual()?;
        let clip_geom = c.CreateRoundedRectangleGeometry()?;
        let clip: CompositionGeometricClip = c.CreateGeometricClip()?;
        clip.SetGeometry(&clip_geom)?;
        shell.SetClip(&clip)?;

        let full = Vector2 { X: 1.0, Y: 1.0 };

        let backdrop = c.CreateSpriteVisual()?;
        backdrop.SetRelativeSizeAdjustment(full)?;

        let tint_brush = c.CreateColorBrush()?;
        let tint_visual = c.CreateSpriteVisual()?;
        tint_visual.SetRelativeSizeAdjustment(full)?;
        tint_visual.SetBrush(&tint_brush)?;

        // GPU-animated active tab highlight pill (inside shell, behind content text)
        let tab_pill_geom = c.CreateRoundedRectangleGeometry()?;
        let tab_pill_clip = c.CreateGeometricClip()?;
        tab_pill_clip.SetGeometry(&tab_pill_geom)?;
        let tab_pill_brush = c.CreateColorBrush()?;
        let tab_pill_visual = c.CreateSpriteVisual()?;
        tab_pill_visual.SetClip(&tab_pill_clip)?;
        tab_pill_visual.SetBrush(&tab_pill_brush)?;
        tab_pill_visual.SetIsVisible(false)?;

        let tab_pill_border_geom = c.CreateRoundedRectangleGeometry()?;
        let tab_pill_border_brush = c.CreateColorBrush()?;
        let tab_pill_border_shape = c.CreateSpriteShapeWithGeometry(&tab_pill_border_geom)?;
        tab_pill_border_shape.SetStrokeThickness((2.0 * scale).max(1.5))?;
        tab_pill_border_shape.SetStrokeBrush(&tab_pill_border_brush)?;
        let tab_pill_border_visual = c.CreateShapeVisual()?;
        tab_pill_border_visual.Shapes()?.Append(&tab_pill_border_shape)?;
        tab_pill_border_visual.SetClip(&tab_pill_clip)?;
        tab_pill_border_visual.SetIsVisible(false)?;

        // Direct2D content surface
        let surface = device.create_surface(canvas_w_dip * scale, canvas_h_dip * scale)?;
        let content_brush = c.CreateSurfaceBrushWithSurface(&surface)?;
        content_brush.SetStretch(CompositionStretch::Fill)?;
        content_brush.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::Linear)?;
        let content_visual = c.CreateSpriteVisual()?;
        content_visual.SetSize(Vector2 {
            X: canvas_w_dip * scale,
            Y: canvas_h_dip * scale,
        })?;
        content_visual.SetBrush(&content_brush)?;

        // 180Hz GPU Buddy Eyes rig
        let eyes_layer = c.CreateContainerVisual()?;
        eyes_layer.SetRelativeSizeAdjustment(full)?;
        eyes_layer.SetIsVisible(false)?;

        let aura_surface = device.create_surface(AURA_TEX_W as f32, AURA_TEX_H as f32)?;
        let _ = device.upload_bgra_surface(
            &aura_surface,
            AURA_TEX_W,
            AURA_TEX_H,
            &build_aura_bgra(theme.accent),
        );
        let aura_brush = c.CreateSurfaceBrushWithSurface(&aura_surface)?;
        aura_brush.SetStretch(CompositionStretch::Fill)?;
        aura_brush.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::Linear)?;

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

        let make_eye_sprite = |brush: &CompositionSurfaceBrush, w_dip: f32, h_dip: f32| -> Result<SpriteVisual> {
            let v = c.CreateSpriteVisual()?;
            let w = w_dip * scale;
            let h = h_dip * scale;
            v.SetSize(Vector2 { X: w, Y: h })?;
            v.SetCenterPoint(Vector3 {
                X: w * 0.5,
                Y: h * 0.5,
                Z: 0.0,
            })?;
            v.SetBrush(brush)?;
            Ok(v)
        };

        let left_aura = make_eye_sprite(&aura_brush, AURA_BASE_W_DIP, AURA_BASE_H_DIP)?;
        let right_aura = make_eye_sprite(&aura_brush, AURA_BASE_W_DIP, AURA_BASE_H_DIP)?;
        left_aura.SetOpacity(0.68)?;
        right_aura.SetOpacity(0.68)?;
        let left_eye = make_eye_sprite(&eye_brush, EYE_BASE_W_DIP, EYE_BASE_H_DIP)?;
        let right_eye = make_eye_sprite(&eye_brush, EYE_BASE_W_DIP, EYE_BASE_H_DIP)?;

        let eye_kids = eyes_layer.Children()?;
        eye_kids.InsertAtTop(&left_aura)?;
        eye_kids.InsertAtTop(&right_aura)?;
        eye_kids.InsertAtTop(&left_eye)?;
        eye_kids.InsertAtTop(&right_eye)?;

        // Curved vertical-gradient specular rim sharing `clip_geom`
        let border_grad: CompositionLinearGradientBrush = c.CreateLinearGradientBrush()?;
        border_grad.SetMappingMode(CompositionMappingMode::Relative)?;
        border_grad.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        border_grad.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        let border_top_stop =
            c.CreateColorGradientStopWithOffsetAndColor(0.0, to_winrt_color(theme.border_top))?;
        let border_mid_stop =
            c.CreateColorGradientStopWithOffsetAndColor(0.42, to_winrt_color(theme.border))?;
        let border_bot_stop =
            c.CreateColorGradientStopWithOffsetAndColor(1.0, to_winrt_color(theme.border_bottom))?;
        let stops = border_grad.ColorStops()?;
        stops.Append(&border_top_stop)?;
        stops.Append(&border_mid_stop)?;
        stops.Append(&border_bot_stop)?;

        let border_shape = c.CreateSpriteShapeWithGeometry(&clip_geom)?;
        border_shape.SetStrokeThickness((2.0 * scale).max(1.5))?;
        border_shape.SetStrokeBrush(&border_grad)?;
        let border_visual = c.CreateShapeVisual()?;
        border_visual.SetRelativeSizeAdjustment(full)?;
        border_visual.Shapes()?.Append(&border_shape)?;

        let shell_children = shell.Children()?;
        shell_children.InsertAtTop(&backdrop)?;
        shell_children.InsertAtTop(&tint_visual)?;
        shell_children.InsertAtTop(&tab_pill_visual)?;
        shell_children.InsertAtTop(&tab_pill_border_visual)?;
        shell_children.InsertAtTop(&content_visual)?;
        shell_children.InsertAtTop(&eyes_layer)?;
        shell_children.InsertAtTop(&border_visual)?;

        let root_children = root.Children()?;
        root_children.InsertAtTop(&shadow_visual)?;
        root_children.InsertAtTop(&shell)?;

        let accent_key = (
            (theme.accent.r * 255.0).round() as u8,
            (theme.accent.g * 255.0).round() as u8,
            (theme.accent.b * 255.0).round() as u8,
        );

        let mut vis = Self {
            _target: target,
            _root: root,
            shadow_visual,
            shadow_brush,
            shell,
            clip_geom,
            backdrop,
            tint_brush,
            border_visual,
            border_top_stop,
            border_mid_stop,
            border_bot_stop,
            tab_pill_visual,
            tab_pill_geom,
            tab_pill_brush,
            tab_pill_border_geom,
            tab_pill_border_visual,
            tab_pill_border_brush,
            content_visual,
            content_brush,
            surface,
            eyes_layer,
            left_aura,
            right_aura,
            left_eye,
            right_eye,
            aura_surface,
            eye_surface,
            shadow_surface,
            cached_accent: accent_key,
            cached_blur: false,
            shadow_opacity_base: theme.shadow_opacity,
            current_shape: initial_shape,
            current_scale: scale,
            surface_w_dip: canvas_w_dip,
            surface_h_dip: canvas_h_dip,
            last_eyes_visible: false,
            last_tab_rect: None,
        };
        vis.apply_theme(device, theme)?;
        vis.set_shape_immediate(device, initial_shape, scale)?;
        Ok(vis)
    }

    pub fn recreate_surface(&mut self, device: &RenderDevice, scale: f32) -> Result<()> {
        self.current_scale = scale;
        let w_px = (self.surface_w_dip * scale).round().max(1.0);
        let h_px = (self.surface_h_dip * scale).round().max(1.0);
        self._root.SetSize(Vector2 { X: w_px, Y: h_px })?;
        self.surface = device.create_surface(w_px, h_px)?;
        self.content_brush.SetSurface(&self.surface)?;
        self.content_visual.SetSize(Vector2 { X: w_px, Y: h_px })?;
        self.shadow_brush.SetInsetScales(scale * 0.55)?;
        let _ = device.upload_bgra_surface(
            &self.shadow_surface,
            SHADOW_TEX,
            SHADOW_TEX,
            &build_shadow_bgra(),
        );
        let _ = device.upload_bgra_surface(
            &self.eye_surface,
            EYE_TEX_W,
            EYE_TEX_H,
            &build_eye_core_bgra(),
        );
        // Resize eye sprites for new DPI
        for (v, wd, hd) in [
            (&self.left_aura, AURA_BASE_W_DIP, AURA_BASE_H_DIP),
            (&self.right_aura, AURA_BASE_W_DIP, AURA_BASE_H_DIP),
            (&self.left_eye, EYE_BASE_W_DIP, EYE_BASE_H_DIP),
            (&self.right_eye, EYE_BASE_W_DIP, EYE_BASE_H_DIP),
        ] {
            let w = wd * scale;
            let h = hd * scale;
            let _ = v.SetSize(Vector2 { X: w, Y: h });
            let _ = v.SetCenterPoint(Vector3 {
                X: w * 0.5,
                Y: h * 0.5,
                Z: 0.0,
            });
        }
        self.set_shape_immediate(device, self.current_shape, scale)?;
        self.position_eyes_neutral(self.current_shape, scale);
        Ok(())
    }

    pub fn apply_theme(&mut self, device: &RenderDevice, theme: &Theme) -> Result<()> {
        if theme.use_host_blur {
            if !self.cached_blur {
                let frosted: CompositionBrush =
                    create_frosted_backdrop_brush(&device.compositor, 26.0)?;
                self.backdrop.SetBrush(&frosted)?;
                self.cached_blur = true;
            }
        } else if self.cached_blur {
            self.backdrop.SetBrush(None::<&CompositionBrush>)?;
            self.cached_blur = false;
        }
        self.tint_brush.SetColor(to_winrt_color(theme.tint))?;
        self.border_top_stop
            .SetColor(to_winrt_color(theme.border_top))?;
        self.border_mid_stop
            .SetColor(to_winrt_color(theme.border))?;
        self.border_bot_stop
            .SetColor(to_winrt_color(theme.border_bottom))?;
        self.tab_pill_brush
            .SetColor(to_winrt_color(theme.pill_active))?;
        self.tab_pill_border_brush
            .SetColor(to_winrt_color(theme.accent.with_alpha(0.38)))?;
        self.shadow_opacity_base = theme.shadow_opacity;

        let new_accent = (
            (theme.accent.r * 255.0).round() as u8,
            (theme.accent.g * 255.0).round() as u8,
            (theme.accent.b * 255.0).round() as u8,
        );
        if new_accent != self.cached_accent {
            self.cached_accent = new_accent;
            let _ = device.upload_bgra_surface(
                &self.aura_surface,
                AURA_TEX_W,
                AURA_TEX_H,
                &build_aura_bgra(theme.accent),
            );
        }
        Ok(())
    }

    fn shadow_bounds(shape: IslandShape, scale: f32) -> (Vector3, Vector2) {
        let pad = SHADOW_PAD_DIP * scale;
        let off = Vector3 {
            X: shape.rect.x * scale - pad,
            Y: shape.rect.y * scale - pad + 4.0 * scale,
            Z: 0.0,
        };
        let sz = Vector2 {
            X: shape.rect.w * scale + pad * 2.0,
            Y: shape.rect.h * scale + pad * 2.0,
        };
        (off, sz)
    }

    fn shadow_opacity_for_mode(&self, mode: IslandMode) -> f32 {
        match mode {
            IslandMode::Hidden | IslandMode::Slim => 0.0,
            IslandMode::Collapsed | IslandMode::Osd => self.shadow_opacity_base * 0.85,
            IslandMode::Expanded => self.shadow_opacity_base,
        }
    }

    pub fn set_shape_immediate(
        &mut self,
        device: &RenderDevice,
        shape: IslandShape,
        scale: f32,
    ) -> Result<()> {
        self.current_shape = shape;
        self.current_scale = scale;
        let c = &device.compositor;

        let target_offset = Vector3 {
            X: shape.rect.x * scale,
            Y: shape.rect.y * scale,
            Z: 0.0,
        };
        let target_size = Vector2 {
            X: shape.rect.w * scale,
            Y: shape.rect.h * scale,
        };
        let target_radius = Vector2 {
            X: shape.radius * scale,
            Y: shape.radius * scale,
        };
        let content_offset = Vector3 {
            X: -shape.rect.x * scale,
            Y: -shape.rect.y * scale,
            Z: 0.0,
        };
        let (sh_off, sh_sz) = Self::shadow_bounds(shape, scale);

        let _ = at_once_v3(c, &self.shell.cast()?, h!("Offset"), target_offset);
        let _ = at_once_v2(c, &self.shell.cast()?, h!("Size"), target_size);
        let _ = at_once_v2(c, &self.clip_geom.cast()?, h!("Size"), target_size);
        let _ = at_once_v2(c, &self.clip_geom.cast()?, h!("CornerRadius"), target_radius);
        let _ = at_once_v3(c, &self.content_visual.cast()?, h!("Offset"), content_offset);
        let _ = at_once_v3(c, &self.shadow_visual.cast()?, h!("Offset"), sh_off);
        let _ = at_once_v2(c, &self.shadow_visual.cast()?, h!("Size"), sh_sz);

        self.shell.SetOffset(target_offset)?;
        self.shell.SetSize(target_size)?;
        self.clip_geom.SetSize(target_size)?;
        self.clip_geom.SetCornerRadius(target_radius)?;
        self.border_visual.SetSize(target_size)?;
        self.content_visual.SetOffset(content_offset)?;
        self.shadow_visual.SetOffset(sh_off)?;
        self.shadow_visual.SetSize(sh_sz)?;
        Ok(())
    }

    /// Launches GPU-native 180Hz keyframe morph animations inside `dwm.exe`.
    /// Zero CPU work per frame after this call returns.
    #[allow(clippy::too_many_arguments)]
    pub fn animate_to_shape(
        &mut self,
        device: &RenderDevice,
        to: IslandShape,
        mode: IslandMode,
        scale: f32,
        profile: MotionProfile,
        animate: bool,
        is_osd_pop: bool,
        entering_expanded: bool,
        collapsing_from_expanded: bool,
    ) -> Result<()> {
        let from = self.current_shape;
        self.current_shape = to;
        self.current_scale = scale;

        let target_sh_alpha = self.shadow_opacity_for_mode(mode);

        if !animate || profile == MotionProfile::Reduced {
            self.set_shape_immediate(device, to, scale)?;
            let c = &device.compositor;
            let _ = at_once_scalar(c, &self.shadow_visual.cast()?, h!("Opacity"), target_sh_alpha);
            self.shadow_visual.SetOpacity(target_sh_alpha)?;
            let _ = at_once_scalar(c, &self.content_visual.cast()?, h!("Opacity"), 1.0);
            self.content_visual.SetOpacity(1.0)?;
            let _ = at_once_v3(
                c,
                &self.content_visual.cast()?,
                h!("Scale"),
                Vector3 { X: 1.0, Y: 1.0, Z: 1.0 },
            );
            self.content_visual.SetScale(Vector3 { X: 1.0, Y: 1.0, Z: 1.0 })?;
            return Ok(());
        }

        let (dur_ms, samples) = sample_morph_keyframes(from, to, CANVAS_W, profile, is_osd_pop);
        let c = &device.compositor;
        let lin = c.CreateLinearEasingFunction()?;
        let dur = ts_ms(dur_ms);

        let shell_off_anim = c.CreateVector3KeyFrameAnimation()?;
        let shell_sz_anim = c.CreateVector2KeyFrameAnimation()?;
        let clip_sz_anim = c.CreateVector2KeyFrameAnimation()?;
        let clip_rad_anim = c.CreateVector2KeyFrameAnimation()?;
        let sh_off_anim = c.CreateVector3KeyFrameAnimation()?;
        let sh_sz_anim = c.CreateVector2KeyFrameAnimation()?;
        let content_off_anim = c.CreateVector3KeyFrameAnimation()?;

        for anim in [
            &shell_off_anim,
            &sh_off_anim,
            &content_off_anim,
        ] {
            anim.SetDuration(dur)?;
        }
        for anim in [&shell_sz_anim, &clip_sz_anim, &clip_rad_anim, &sh_sz_anim] {
            anim.SetDuration(dur)?;
        }

        for s in &samples {
            let off = Vector3 {
                X: s.shape.rect.x * scale,
                Y: s.shape.rect.y * scale,
                Z: 0.0,
            };
            let sz = Vector2 {
                X: s.shape.rect.w * scale,
                Y: s.shape.rect.h * scale,
            };
            let rad = Vector2 {
                X: s.shape.radius * scale,
                Y: s.shape.radius * scale,
            };
            let (sh_off, sh_sz) = Self::shadow_bounds(s.shape, scale);
            let c_off = Vector3 {
                X: -s.shape.rect.x * scale,
                Y: -s.shape.rect.y * scale,
                Z: 0.0,
            };

            shell_off_anim.InsertKeyFrameWithEasingFunction(s.t, off, &lin)?;
            shell_sz_anim.InsertKeyFrameWithEasingFunction(s.t, sz, &lin)?;
            clip_sz_anim.InsertKeyFrameWithEasingFunction(s.t, sz, &lin)?;
            clip_rad_anim.InsertKeyFrameWithEasingFunction(s.t, rad, &lin)?;
            sh_off_anim.InsertKeyFrameWithEasingFunction(s.t, sh_off, &lin)?;
            sh_sz_anim.InsertKeyFrameWithEasingFunction(s.t, sh_sz, &lin)?;
            content_off_anim.InsertKeyFrameWithEasingFunction(s.t, c_off, &lin)?;
        }

        let end_off = Vector3 {
            X: to.rect.x * scale,
            Y: to.rect.y * scale,
            Z: 0.0,
        };
        let end_sz = Vector2 {
            X: to.rect.w * scale,
            Y: to.rect.h * scale,
        };
        let end_rad = Vector2 {
            X: to.radius * scale,
            Y: to.radius * scale,
        };
        let (end_sh_off, end_sh_sz) = Self::shadow_bounds(to, scale);
        let end_c_off = Vector3 {
            X: -to.rect.x * scale,
            Y: -to.rect.y * scale,
            Z: 0.0,
        };

        self.shell.SetOffset(end_off)?;
        self.shell.SetSize(end_sz)?;
        self.clip_geom.SetSize(end_sz)?;
        self.clip_geom.SetCornerRadius(end_rad)?;
        self.border_visual.SetSize(end_sz)?;
        self.shadow_visual.SetOffset(end_sh_off)?;
        self.shadow_visual.SetSize(end_sh_sz)?;
        self.content_visual.SetOffset(end_c_off)?;

        self.shell.StartAnimation(h!("Offset"), &shell_off_anim)?;
        self.shell.StartAnimation(h!("Size"), &shell_sz_anim)?;
        self.clip_geom.StartAnimation(h!("Size"), &clip_sz_anim)?;
        self.clip_geom
            .StartAnimation(h!("CornerRadius"), &clip_rad_anim)?;
        self.shadow_visual.StartAnimation(h!("Offset"), &sh_off_anim)?;
        self.shadow_visual.StartAnimation(h!("Size"), &sh_sz_anim)?;

        // Smooth shadow opacity fade
        let sh_op = c.CreateScalarKeyFrameAnimation()?;
        sh_op.SetDuration(ts_ms(220))?;
        sh_op.InsertKeyFrame(1.0, target_sh_alpha)?;
        self.shadow_visual.SetOpacity(target_sh_alpha)?;
        self.shadow_visual.StartAnimation(h!("Opacity"), &sh_op)?;

        // 03 Staging + 05 Follow Through on content_visual
        let pivot = Vector3 {
            X: (to.rect.x + to.rect.w * 0.5) * scale,
            Y: (to.rect.y + to.rect.h * 0.5) * scale,
            Z: 0.0,
        };
        self.content_visual.SetCenterPoint(pivot)?;

        if entering_expanded {
            let ease_out = c.CreateCubicBezierEasingFunction(
                Vector2 { X: 0.16, Y: 1.0 },
                Vector2 { X: 0.30, Y: 1.0 },
            )?;
            let op_anim = c.CreateScalarKeyFrameAnimation()?;
            op_anim.SetDuration(ts_ms(240))?;
            op_anim.SetDelayTime(ts_ms(35))?;
            op_anim.InsertKeyFrame(0.0, 0.0)?;
            op_anim.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease_out)?;
            self.content_visual.SetOpacity(1.0)?;
            self.content_visual.StartAnimation(h!("Opacity"), &op_anim)?;

            let sc_anim = c.CreateVector3KeyFrameAnimation()?;
            sc_anim.SetDuration(ts_ms(300))?;
            sc_anim.SetDelayTime(ts_ms(25))?;
            sc_anim.InsertKeyFrame(0.0, Vector3 { X: 0.96, Y: 0.96, Z: 1.0 })?;
            sc_anim.InsertKeyFrameWithEasingFunction(
                1.0,
                Vector3 { X: 1.0, Y: 1.0, Z: 1.0 },
                &ease_out,
            )?;
            self.content_visual
                .SetScale(Vector3 { X: 1.0, Y: 1.0, Z: 1.0 })?;
            self.content_visual.StartAnimation(h!("Scale"), &sc_anim)?;

            let dy_anim = c.CreateVector3KeyFrameAnimation()?;
            dy_anim.SetDuration(ts_ms(280))?;
            dy_anim.SetDelayTime(ts_ms(20))?;
            dy_anim.InsertKeyFrame(
                0.0,
                Vector3 {
                    X: end_c_off.X,
                    Y: end_c_off.Y - 10.0 * scale,
                    Z: 0.0,
                },
            )?;
            dy_anim.InsertKeyFrameWithEasingFunction(1.0, end_c_off, &ease_out)?;
            self.content_visual.StartAnimation(h!("Offset"), &dy_anim)?;
        } else if collapsing_from_expanded {
            let op_anim = c.CreateScalarKeyFrameAnimation()?;
            op_anim.SetDuration(ts_ms(180))?;
            op_anim.InsertKeyFrame(0.0, 0.0)?;
            op_anim.InsertKeyFrame(0.45, 0.0)?;
            op_anim.InsertKeyFrame(1.0, 1.0)?;
            self.content_visual.SetOpacity(1.0)?;
            self.content_visual.StartAnimation(h!("Opacity"), &op_anim)?;
            self.content_visual.StartAnimation(h!("Offset"), &content_off_anim)?;
            let _ = at_once_v3(
                c,
                &self.content_visual.cast()?,
                h!("Scale"),
                Vector3 { X: 1.0, Y: 1.0, Z: 1.0 },
            );
        } else {
            self.content_visual.StartAnimation(h!("Offset"), &content_off_anim)?;
            let _ = at_once_scalar(c, &self.content_visual.cast()?, h!("Opacity"), 1.0);
            let _ = at_once_v3(
                c,
                &self.content_visual.cast()?,
                h!("Scale"),
                Vector3 { X: 1.0, Y: 1.0, Z: 1.0 },
            );
        }

        if self.last_eyes_visible {
            self.position_eyes_neutral(to, scale);
        }
        Ok(())
    }

    /// Shows/hides and GPU-animates the liquid active tab pill inside the expanded header.
    /// `from_r` and `to_r` are in **shell-local DIP coordinates** (relative to expanded `r.x, r.y`).
    #[allow(clippy::too_many_arguments)]
    pub fn set_tab_pill(
        &mut self,
        device: &RenderDevice,
        visible: bool,
        to_r: RectF,
        scale: f32,
        profile: MotionProfile,
        animate: bool,
    ) -> Result<()> {
        self.tab_pill_visual.SetIsVisible(visible)?;
        self.tab_pill_border_visual.SetIsVisible(visible)?;
        if !visible {
            self.last_tab_rect = None;
            return Ok(());
        }

        let prev_r = self.last_tab_rect.unwrap_or(to_r);
        self.last_tab_rect = Some(to_r);
        let c = &device.compositor;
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

        if !animate || profile == MotionProfile::Reduced || (prev_r.x - to_r.x).abs() < 0.5 {
            let _ = at_once_v3(c, &self.tab_pill_visual.cast()?, h!("Offset"), end_off);
            let _ = at_once_v2(c, &self.tab_pill_visual.cast()?, h!("Size"), end_sz);
            let _ = at_once_v2(c, &self.tab_pill_geom.cast()?, h!("Size"), end_sz);
            let _ = at_once_v2(
                c,
                &self.tab_pill_geom.cast()?,
                h!("CornerRadius"),
                Vector2 { X: rad, Y: rad },
            );
            let _ = at_once_v3(c, &self.tab_pill_border_visual.cast()?, h!("Offset"), end_off);
            let _ = at_once_v2(c, &self.tab_pill_border_visual.cast()?, h!("Size"), end_sz);
            let _ = at_once_v2(c, &self.tab_pill_border_geom.cast()?, h!("Size"), end_sz);
            let _ = at_once_v2(
                c,
                &self.tab_pill_border_geom.cast()?,
                h!("CornerRadius"),
                Vector2 { X: rad, Y: rad },
            );
            self.tab_pill_visual.SetOffset(end_off)?;
            self.tab_pill_visual.SetSize(end_sz)?;
            self.tab_pill_geom.SetSize(end_sz)?;
            self.tab_pill_geom.SetCornerRadius(Vector2 { X: rad, Y: rad })?;
            self.tab_pill_border_visual.SetOffset(end_off)?;
            self.tab_pill_border_visual.SetSize(end_sz)?;
            self.tab_pill_border_geom.SetSize(end_sz)?;
            self.tab_pill_border_geom.SetCornerRadius(Vector2 { X: rad, Y: rad })?;
            return Ok(());
        }

        let (dur_ms, samples) =
            sample_tab_pill_keyframes(prev_r.x, to_r.x, to_r.w, profile);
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

        self.tab_pill_geom.SetCornerRadius(Vector2 { X: rad, Y: rad })?;
        self.tab_pill_border_geom
            .SetCornerRadius(Vector2 { X: rad, Y: rad })?;
        self.tab_pill_visual.SetOffset(end_off)?;
        self.tab_pill_visual.SetSize(end_sz)?;
        self.tab_pill_geom.SetSize(end_sz)?;
        self.tab_pill_border_visual.SetOffset(end_off)?;
        self.tab_pill_border_visual.SetSize(end_sz)?;
        self.tab_pill_border_geom.SetSize(end_sz)?;

        self.tab_pill_visual.StartAnimation(h!("Offset"), &off_anim)?;
        self.tab_pill_visual.StartAnimation(h!("Size"), &sz_anim)?;
        self.tab_pill_geom.StartAnimation(h!("Size"), &sz_anim)?;
        self.tab_pill_border_visual
            .StartAnimation(h!("Offset"), &off_anim)?;
        self.tab_pill_border_visual
            .StartAnimation(h!("Size"), &sz_anim)?;
        self.tab_pill_border_geom.StartAnimation(h!("Size"), &sz_anim)?;
        Ok(())
    }

    pub fn set_eyes_visible(&mut self, visible: bool, shape: IslandShape, scale: f32) {
        let was = self.last_eyes_visible;
        self.last_eyes_visible = visible;
        let _ = self.eyes_layer.SetIsVisible(visible);
        if visible && !was {
            self.position_eyes_neutral(shape, scale);
        }
    }

    fn position_eyes_neutral(&self, shape: IslandShape, scale: f32) {
        let cx = shape.rect.w * 0.5 * scale;
        let cy = shape.rect.h * 0.5 * scale;
        let gap = EYE_GAP_DIP * scale;
        for (v, x_off, wd, hd) in [
            (&self.left_aura, -gap, AURA_BASE_W_DIP, AURA_BASE_H_DIP),
            (&self.right_aura, gap, AURA_BASE_W_DIP, AURA_BASE_H_DIP),
            (&self.left_eye, -gap, EYE_BASE_W_DIP, EYE_BASE_H_DIP),
            (&self.right_eye, gap, EYE_BASE_W_DIP, EYE_BASE_H_DIP),
        ] {
            let _ = v.SetOffset(Vector3 {
                X: cx + x_off - wd * 0.5 * scale,
                Y: cy - hd * 0.5 * scale,
                Z: 0.0,
            });
        }
    }

    /// 180Hz GPU parallax eye tracking with curved orbital arc and lagging aura follow-through.
    #[allow(clippy::too_many_arguments)]
    pub fn animate_eyes_look(
        &self,
        device: &RenderDevice,
        dx: f32,
        dy: f32,
        hovered: bool,
        excited: bool,
        shape: IslandShape,
        scale: f32,
        profile: MotionProfile,
    ) {
        if !self.last_eyes_visible {
            return;
        }
        let cx = shape.rect.w * 0.5 * scale;
        let cy = shape.rect.h * 0.5 * scale;
        let gap = EYE_GAP_DIP * scale;
        // 07 Arcs: subtle curved orbital path
        let look_x = dx * 8.0 * scale;
        let look_y = (dy * 2.6 + dx * dx * 1.6) * scale;
        let aura_x = dx * 6.4 * scale;
        let aura_y = (dy * 2.1 + dx * dx * 1.3) * scale;

        let c = &device.compositor;
        let eye_ms = if profile == MotionProfile::Reduced { 1 } else { 150 };
        let aura_ms = if profile == MotionProfile::Reduced { 1 } else { 290 };
        let ease = c
            .CreateCubicBezierEasingFunction(
                Vector2 { X: 0.22, Y: 1.0 },
                Vector2 { X: 0.36, Y: 1.0 },
            )
            .ok();

        let move_sprite = |v: &SpriteVisual, tx: f32, ty: f32, ms: u32| {
            let end = Vector3 { X: tx, Y: ty, Z: 0.0 };
            if let Ok(kf) = c.CreateVector3KeyFrameAnimation() {
                let _ = kf.SetDuration(ts_ms(ms));
                if let Some(e) = &ease {
                    let _ = kf.InsertKeyFrameWithEasingFunction(1.0, end, e);
                } else {
                    let _ = kf.InsertKeyFrame(1.0, end);
                }
                let _ = v.StartAnimation(h!("Offset"), &kf);
            }
            let _ = v.SetOffset(end);
        };

        move_sprite(
            &self.left_eye,
            cx - gap + look_x - EYE_BASE_W_DIP * 0.5 * scale,
            cy + look_y - EYE_BASE_H_DIP * 0.5 * scale,
            eye_ms,
        );
        move_sprite(
            &self.right_eye,
            cx + gap + look_x - EYE_BASE_W_DIP * 0.5 * scale,
            cy + look_y - EYE_BASE_H_DIP * 0.5 * scale,
            eye_ms,
        );
        move_sprite(
            &self.left_aura,
            cx - gap + aura_x - AURA_BASE_W_DIP * 0.5 * scale,
            cy + aura_y - AURA_BASE_H_DIP * 0.5 * scale,
            aura_ms,
        );
        move_sprite(
            &self.right_aura,
            cx + gap + aura_x - AURA_BASE_W_DIP * 0.5 * scale,
            cy + aura_y - AURA_BASE_H_DIP * 0.5 * scale,
            aura_ms,
        );

        let aura_op = if excited {
            0.98
        } else if hovered {
            0.90
        } else {
            0.64
        };
        let aura_sc = if excited {
            1.18
        } else if hovered {
            1.08
        } else {
            1.0
        };
        for a in [&self.left_aura, &self.right_aura] {
            if let Ok(op) = c.CreateScalarKeyFrameAnimation() {
                let _ = op.SetDuration(ts_ms(180));
                let _ = op.InsertKeyFrame(1.0, aura_op);
                let _ = a.StartAnimation(h!("Opacity"), &op);
            }
            let _ = a.SetOpacity(aura_op);
            if let Ok(sc) = c.CreateVector3KeyFrameAnimation() {
                let _ = sc.SetDuration(ts_ms(200));
                let _ = sc.InsertKeyFrame(
                    1.0,
                    Vector3 {
                        X: aura_sc,
                        Y: aura_sc,
                        Z: 1.0,
                    },
                );
                let _ = a.StartAnimation(h!("Scale"), &sc);
            }
        }
    }

    /// 180Hz GPU squash-and-stretch blink with anticipation pre-widen and soft rebound.
    pub fn animate_eyes_blink(&self, device: &RenderDevice, profile: MotionProfile) {
        if !self.last_eyes_visible || profile == MotionProfile::Reduced {
            return;
        }
        let c = &device.compositor;
        let dur_ms = if profile == MotionProfile::Bouncy { 280 } else { 190 };
        let Ok(kf) = c.CreateVector3KeyFrameAnimation() else {
            return;
        };
        let _ = kf.SetDuration(ts_ms(dur_ms));
        let _ = kf.InsertKeyFrame(0.0, Vector3 { X: 1.0, Y: 1.0, Z: 1.0 });
        if profile == MotionProfile::Bouncy {
            let _ = kf.InsertKeyFrame(0.12, Vector3 { X: 0.95, Y: 1.08, Z: 1.0 });
            let _ = kf.InsertKeyFrame(0.42, Vector3 { X: 1.24, Y: 0.08, Z: 1.0 });
            let _ = kf.InsertKeyFrame(0.76, Vector3 { X: 0.96, Y: 1.06, Z: 1.0 });
        } else {
            let _ = kf.InsertKeyFrame(0.45, Vector3 { X: 1.10, Y: 0.10, Z: 1.0 });
        }
        let _ = kf.InsertKeyFrame(1.0, Vector3 { X: 1.0, Y: 1.0, Z: 1.0 });

        let _ = self.left_eye.StartAnimation(h!("Scale"), &kf);
        let _ = self.right_eye.StartAnimation(h!("Scale"), &kf);
    }

    /// Short 180Hz GPU volume-preserving rhythm bounce driven by WASAPI peak meter.
    pub fn animate_eyes_rhythm(&self, device: &RenderDevice, level: f32) {
        if !self.last_eyes_visible {
            return;
        }
        let lvl = level.clamp(0.0, 1.0);
        let sy = 1.0 + lvl * 0.28;
        let sx = 1.0 / sy.sqrt();
        let a_sc = 1.0 + lvl * 0.20;
        let c = &device.compositor;

        if let Ok(sc) = c.CreateVector3KeyFrameAnimation() {
            let _ = sc.SetDuration(ts_ms(110));
            let _ = sc.InsertKeyFrame(1.0, Vector3 { X: sx, Y: sy, Z: 1.0 });
            let _ = self.left_eye.StartAnimation(h!("Scale"), &sc);
            let _ = self.right_eye.StartAnimation(h!("Scale"), &sc);
        }
        if let Ok(asc) = c.CreateVector3KeyFrameAnimation() {
            let _ = asc.SetDuration(ts_ms(140));
            let _ = asc.InsertKeyFrame(
                1.0,
                Vector3 {
                    X: a_sc,
                    Y: a_sc,
                    Z: 1.0,
                },
            );
            let _ = self.left_aura.StartAnimation(h!("Scale"), &asc);
            let _ = self.right_aura.StartAnimation(h!("Scale"), &asc);
        }
    }

    /// 180Hz GPU horizontal micro-shake for Mute / Error OSD feedback.
    pub fn trigger_shake(&self, device: &RenderDevice, shape: IslandShape, scale: f32, profile: MotionProfile) {
        if profile == MotionProfile::Reduced {
            return;
        }
        let base_x = shape.rect.x * scale;
        let (dur_ms, samples) = sample_shake_keyframes(base_x, profile);
        let c = &device.compositor;
        let Ok(lin) = c.CreateLinearEasingFunction() else {
            return;
        };
        let pad = SHADOW_PAD_DIP * scale;
        let Ok(sh_anim) = c.CreateVector3KeyFrameAnimation() else {
            return;
        };
        let Ok(sd_anim) = c.CreateVector3KeyFrameAnimation() else {
            return;
        };
        let _ = sh_anim.SetDuration(ts_ms(dur_ms));
        let _ = sd_anim.SetDuration(ts_ms(dur_ms));
        for &(t, x) in &samples {
            let _ = sh_anim.InsertKeyFrameWithEasingFunction(
                t,
                Vector3 {
                    X: x,
                    Y: shape.rect.y * scale,
                    Z: 0.0,
                },
                &lin,
            );
            let _ = sd_anim.InsertKeyFrameWithEasingFunction(
                t,
                Vector3 {
                    X: x - pad,
                    Y: shape.rect.y * scale - pad + 4.0 * scale,
                    Z: 0.0,
                },
                &lin,
            );
        }
        let _ = self.shell.StartAnimation(h!("Offset"), &sh_anim);
        let _ = self.shadow_visual.StartAnimation(h!("Offset"), &sd_anim);
    }
}
