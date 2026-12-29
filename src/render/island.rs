//! `Windows.UI.Composition` visual tree for Buddy's Dynamic Island (and reusable for popups/settings).
//!
//! Visual hierarchy:
//!   DesktopWindowTarget
//!     └── root (ContainerVisual)
//!           └── shell (ContainerVisual, clipped to CompositionRoundedRectangleGeometry)
//!                 ├── backdrop (SpriteVisual: HostBackdrop Acrylic blur or none)
//!                 ├── tint     (SpriteVisual: theme tint brush)
//!                 ├── border   (ShapeVisual? no — drawn crisply inside content surface!)
//!                 └── content  (SpriteVisual: CompositionDrawingSurface rendered via Direct2D)

use std::time::Duration;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBitmapInterpolationMode, CompositionBrush, CompositionColorBrush,
    CompositionDrawingSurface, CompositionGeometricClip, CompositionRoundedRectangleGeometry,
    CompositionStretch, CompositionSurfaceBrush, ContainerVisual, SpriteVisual,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows_core::{h, Interface, Result};
use windows_numerics::{Vector2, Vector3};

use crate::config::Theme;
use crate::presence::IslandShape;
use crate::render::device::{to_winrt_color, RenderDevice};

pub struct IslandVisual {
    _target: DesktopWindowTarget,
    _root: ContainerVisual,
    shell: ContainerVisual,
    clip_geom: CompositionRoundedRectangleGeometry,
    backdrop: SpriteVisual,
    tint_brush: CompositionColorBrush,
    content_visual: SpriteVisual,
    content_brush: CompositionSurfaceBrush,
    pub surface: CompositionDrawingSurface,
    current_shape: IslandShape,
    current_scale: f32,
    surface_w_dip: f32,
    surface_h_dip: f32,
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

        let shell_children = shell.Children()?;
        shell_children.InsertAtTop(&backdrop)?;
        shell_children.InsertAtTop(&tint_visual)?;
        shell_children.InsertAtTop(&content_visual)?;

        root.Children()?.InsertAtTop(&shell)?;

        let mut vis = Self {
            _target: target,
            _root: root,
            shell,
            clip_geom,
            backdrop,
            tint_brush,
            content_visual,
            content_brush,
            surface,
            current_shape: initial_shape,
            current_scale: scale,
            surface_w_dip: canvas_w_dip,
            surface_h_dip: canvas_h_dip,
        };
        vis.apply_theme(device, theme)?;
        vis.set_shape(device, initial_shape, scale, false)?;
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
        self.set_shape(device, self.current_shape, scale, false)?;
        Ok(())
    }

    pub fn apply_theme(&self, device: &RenderDevice, theme: &Theme) -> Result<()> {
        if theme.use_host_blur {
            let host_brush: CompositionBrush = device.compositor.CreateHostBackdropBrush()?.cast()?;
            self.backdrop.SetBrush(&host_brush)?;
        } else {
            self.backdrop.SetBrush(None::<&CompositionBrush>)?;
        }
        self.tint_brush.SetColor(to_winrt_color(theme.tint))?;
        Ok(())
    }

    pub fn set_shape(
        &mut self,
        device: &RenderDevice,
        shape: IslandShape,
        scale: f32,
        animate: bool,
    ) -> Result<()> {
        self.current_shape = shape;
        self.current_scale = scale;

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

        if !animate {
            let _ = self.shell.StopAnimation(h!("Offset"));
            let _ = self.shell.StopAnimation(h!("Size"));
            let _ = self.clip_geom.StopAnimation(h!("Size"));
            let _ = self.clip_geom.StopAnimation(h!("CornerRadius"));
            let _ = self.content_visual.StopAnimation(h!("Offset"));

            self.shell.SetOffset(target_offset)?;
            self.shell.SetSize(target_size)?;
            self.clip_geom.SetSize(target_size)?;
            self.clip_geom.SetCornerRadius(target_radius)?;
            self.content_visual.SetOffset(content_offset)?;
            return Ok(());
        }

        let c = &device.compositor;
        let duration = Duration::from_millis(240);
        // Smooth Dynamic-Island spring-like deceleration curve (gentle settle, zero jitter).
        let ease = c.CreateCubicBezierEasingFunction(
            Vector2 { X: 0.22, Y: 1.0 },
            Vector2 { X: 0.36, Y: 1.0 },
        )?;

        self.shell.SetOffset(target_offset)?;
        let anim_offset = c.CreateVector3KeyFrameAnimation()?;
        anim_offset.SetDuration(duration.into())?;
        anim_offset.InsertKeyFrameWithEasingFunction(1.0, target_offset, &ease)?;
        self.shell.StartAnimation(h!("Offset"), &anim_offset)?;

        self.shell.SetSize(target_size)?;
        let anim_size = c.CreateVector2KeyFrameAnimation()?;
        anim_size.SetDuration(duration.into())?;
        anim_size.InsertKeyFrameWithEasingFunction(1.0, target_size, &ease)?;
        self.shell.StartAnimation(h!("Size"), &anim_size)?;

        self.clip_geom.SetSize(target_size)?;
        let anim_clip_size = c.CreateVector2KeyFrameAnimation()?;
        anim_clip_size.SetDuration(duration.into())?;
        anim_clip_size.InsertKeyFrameWithEasingFunction(1.0, target_size, &ease)?;
        self.clip_geom.StartAnimation(h!("Size"), &anim_clip_size)?;

        self.clip_geom.SetCornerRadius(target_radius)?;
        let anim_radius = c.CreateVector2KeyFrameAnimation()?;
        anim_radius.SetDuration(duration.into())?;
        anim_radius.InsertKeyFrameWithEasingFunction(1.0, target_radius, &ease)?;
        self.clip_geom.StartAnimation(h!("CornerRadius"), &anim_radius)?;

        self.content_visual.SetOffset(content_offset)?;
        let anim_content = c.CreateVector3KeyFrameAnimation()?;
        anim_content.SetDuration(duration.into())?;
        anim_content.InsertKeyFrameWithEasingFunction(1.0, content_offset, &ease)?;
        self.content_visual.StartAnimation(h!("Offset"), &anim_content)?;

        Ok(())
    }
}
