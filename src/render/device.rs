//! Shared Direct3D11, Direct2D, DirectWrite, and Windows.UI.Composition device.
//!
//! Creates a single GPU device (with WARP fallback), renders crisp DIP-scaled
//! content onto `CompositionDrawingSurface`s, and trims idle driver memory via
//! `IDXGIDevice3::Trim()` when the island rests.

use windows::Foundation::Size;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::UI::Composition::{
    CompositionDrawingSurface, CompositionGraphicsDevice, Compositor,
};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    D2D1_FACTORY_TYPE_SINGLE_THREADED,
};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0,
    D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIDevice3, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
};
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorInterop,
};
use windows_core::{Interface, Result};
use windows_numerics::Matrix3x2;

use crate::config::Rgba;

pub fn to_d2d_color(c: Rgba) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}

pub fn to_winrt_color(c: Rgba) -> windows::UI::Color {
    windows::UI::Color {
        A: (c.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        R: (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        G: (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        B: (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    }
}

#[derive(Clone)]
pub struct RenderDevice {
    pub compositor: Compositor,
    pub dwrite: IDWriteFactory,
    pub graphics: CompositionGraphicsDevice,
    dxgi_device: IDXGIDevice,
    _d3d_device: ID3D11Device,
    _d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
}

impl RenderDevice {
    pub fn new() -> Result<Self> {
        let compositor = Compositor::new()?;
        let d3d_device = create_d3d11_device()?;
        let dxgi_device: IDXGIDevice = d3d_device.cast()?;

        let d2d_factory: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi_device)? };
        let dwrite: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let interop: ICompositorInterop = compositor.cast()?;
        let graphics = unsafe { interop.CreateGraphicsDevice(&d2d_device)? };

        Ok(Self {
            compositor,
            dwrite,
            graphics,
            dxgi_device,
            _d3d_device: d3d_device,
            _d2d_factory: d2d_factory,
            _d2d_device: d2d_device,
        })
    }

    pub fn create_surface(&self, width_px: f32, height_px: f32) -> Result<CompositionDrawingSurface> {
        self.graphics.CreateDrawingSurface(
            Size {
                Width: width_px.max(1.0),
                Height: height_px.max(1.0),
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )
    }

    /// Draws onto a composition surface in DIPs (`dpi` = monitor effective DPI, e.g. 96/120/144).
    /// Always pairs `BeginDraw` with `EndDraw` even if the draw closure returns early.
    pub fn draw_surface<F>(
        &self,
        surface: &CompositionDrawingSurface,
        dpi: f32,
        draw: F,
    ) -> Result<()>
    where
        F: FnOnce(&ID2D1DeviceContext, &IDWriteFactory),
    {
        let interop: ICompositionDrawingSurfaceInterop = surface.cast()?;
        let mut offset = POINT::default();
        let dc: ID2D1DeviceContext = unsafe { interop.BeginDraw(None, &mut offset)? };

        let scale = (dpi / 96.0).max(1.0);
        unsafe {
            dc.SetDpi(dpi, dpi);
            dc.SetTransform(&Matrix3x2 {
                M11: 1.0,
                M12: 0.0,
                M21: 0.0,
                M22: 1.0,
                M31: offset.x as f32 / scale,
                M32: offset.y as f32 / scale,
            });
            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }

        draw(&dc, &self.dwrite);

        let end_res = unsafe { interop.EndDraw() };
        if let Err(err) = end_res {
            return Err(err);
        }
        Ok(())
    }

    /// Hands back temporary GPU/driver memory when the island has been idle.
    pub fn rest(&self) {
        if let Ok(dxgi3) = self.dxgi_device.cast::<IDXGIDevice3>() {
            unsafe {
                dxgi3.Trim();
            }
        }
    }

    pub fn is_device_lost(err: &windows_core::Error) -> bool {
        err.code() == DXGI_ERROR_DEVICE_REMOVED || err.code() == DXGI_ERROR_DEVICE_RESET
    }
}

fn create_d3d11_device() -> Result<ID3D11Device> {
    let levels = [
        D3D_FEATURE_LEVEL_11_1,
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
    ];
    let mut device: Option<ID3D11Device> = None;
    let hw_res = unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            windows::Win32::Foundation::HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )
    };
    if hw_res.is_ok() {
        if let Some(dev) = device {
            return Ok(dev);
        }
    }

    let mut warp_device: Option<ID3D11Device> = None;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            windows::Win32::Foundation::HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut warp_device),
            None,
            None,
        )?;
    }
    warp_device.ok_or_else(|| windows_core::Error::from_hresult(windows_core::HRESULT(-1)))
}
