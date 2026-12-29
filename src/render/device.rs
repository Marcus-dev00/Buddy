//! Shared Direct3D11, Direct2D, DirectWrite, and Windows.UI.Composition device.
//!
//! Creates a single GPU device (with WARP fallback), caches `IDWriteTextFormat`s
//! and rounded/dashed `ID2D1StrokeStyle`s to eliminate per-draw-call COM churn,
//! renders crisp DIP-scaled content onto `CompositionDrawingSurface`s with
//! grayscale antialiasing, and trims idle driver memory via `IDXGIDevice3::Trim()`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use windows::Foundation::Size;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::UI::Composition::{
    CompositionDrawingSurface, CompositionGraphicsDevice, Compositor,
};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Device, ID2D1DeviceContext, ID2D1Factory, ID2D1Factory1,
    ID2D1StrokeStyle, D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_DASH, D2D1_DASH_STYLE_SOLID,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_LINE_JOIN_ROUND, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0,
    D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFactory2, IDWriteRenderingParams,
    IDWriteTextFormat, IDWriteTypography, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE,
    DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STRETCH_SEMI_CONDENSED, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_LIGHT, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_GRID_FIT_MODE_ENABLED,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_PIXEL_GEOMETRY_FLAT,
    DWRITE_READING_DIRECTION_LEFT_TO_RIGHT, DWRITE_RENDERING_MODE_NATURAL,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIDevice3, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
};
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorInterop,
};
use windows_core::{w, Interface, Result};
use windows_numerics::Matrix3x2;

use crate::config::{ClockFont, Rgba};
use crate::winver;

type TextFormatKey = (u16, u16, u8, bool, bool, bool, bool);
type ClockFormatKey = (u8, u16, u16, u8);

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
    d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    round_stroke: ID2D1StrokeStyle,
    dashed_stroke: ID2D1StrokeStyle,
    text_formats: Rc<RefCell<HashMap<TextFormatKey, IDWriteTextFormat>>>,
    clock_formats: Rc<RefCell<HashMap<ClockFormatKey, IDWriteTextFormat>>>,
    icon_formats: Rc<RefCell<HashMap<u16, IDWriteTextFormat>>>,
    tabular_typography: Option<IDWriteTypography>,
    text_rendering_params: Option<IDWriteRenderingParams>,
    font_family_is_win11: bool,
}

impl RenderDevice {
    pub fn new() -> Result<Self> {
        let compositor = Compositor::new()?;
        let d3d_device = create_d3d11_device()?;
        let dxgi_device: IDXGIDevice = d3d_device.cast()?;

        let d2d_factory: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi_device)? };
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let round_props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 4.0,
            dashStyle: D2D1_DASH_STYLE_SOLID,
            dashOffset: 0.0,
        };
        let round_stroke =
            unsafe { ID2D1Factory::CreateStrokeStyle(&d2d_factory, &round_props, None)? };

        let dashed_props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 4.0,
            dashStyle: D2D1_DASH_STYLE_DASH,
            dashOffset: 0.0,
        };
        let dashed_stroke =
            unsafe { ID2D1Factory::CreateStrokeStyle(&d2d_factory, &dashed_props, None)? };

        let interop: ICompositorInterop = compositor.cast()?;
        let graphics = unsafe { interop.CreateGraphicsDevice(&d2d_device)? };

        let tabular_typography = unsafe {
            dwrite.CreateTypography().ok().inspect(|t| {
                let _ = t.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                });
            })
        };

        // Crisp grayscale antialiasing tuned for dark HUD glass (grid-fitted, enhanced contrast).
        let text_rendering_params = create_custom_rendering_params(&dwrite);

        Ok(Self {
            compositor,
            dwrite,
            graphics,
            dxgi_device,
            _d3d_device: d3d_device,
            d2d_factory,
            _d2d_device: d2d_device,
            round_stroke,
            dashed_stroke,
            text_formats: Rc::new(RefCell::new(HashMap::with_capacity(32))),
            clock_formats: Rc::new(RefCell::new(HashMap::with_capacity(16))),
            icon_formats: Rc::new(RefCell::new(HashMap::with_capacity(16))),
            tabular_typography,
            text_rendering_params,
            font_family_is_win11: winver::is_win11(),
        })
    }

    pub fn d2d_factory(&self) -> &ID2D1Factory1 {
        &self.d2d_factory
    }

    pub fn round_stroke(&self) -> &ID2D1StrokeStyle {
        &self.round_stroke
    }

    pub fn dashed_stroke(&self) -> &ID2D1StrokeStyle {
        &self.dashed_stroke
    }

    /// Returns a cached `IDWriteTextFormat` keyed by `(size*10, weight_bucket, align, wrap, mono, top_align)`.
    pub fn get_text_format(
        &self,
        size: f32,
        weight: u16,
        align: u8,
        wrap: bool,
        mono: bool,
    ) -> Option<IDWriteTextFormat> {
        self.get_text_format_aligned(size, weight, align, wrap, mono, mono)
    }

    /// Returns a cached `IDWriteTextFormat` with explicit paragraph alignment and ellipsis trimming
    /// for single-line (`!wrap`) text.
    pub fn get_text_format_aligned(
        &self,
        size: f32,
        weight: u16,
        align: u8,
        wrap: bool,
        mono: bool,
        top_align: bool,
    ) -> Option<IDWriteTextFormat> {
        self.get_text_format_full(size, weight, align, wrap, mono, top_align, !wrap)
    }

    /// Returns a single-line untrimmed `IDWriteTextFormat` for smooth horizontal marquee scrolling.
    pub fn get_text_format_untrimmed(
        &self,
        size: f32,
        weight: u16,
        align: u8,
    ) -> Option<IDWriteTextFormat> {
        self.get_text_format_full(size, weight, align, false, false, false, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn get_text_format_full(
        &self,
        size: f32,
        weight: u16,
        align: u8,
        wrap: bool,
        mono: bool,
        top_align: bool,
        trim: bool,
    ) -> Option<IDWriteTextFormat> {
        let size_key = (size.max(6.0) * 10.0).round() as u16;
        let w_bucket = match weight {
            600.. => 600,
            480..=599 => 500,
            _ => 400,
        };
        let key: TextFormatKey = (size_key, w_bucket, align, wrap, mono, top_align, trim);
        if let Some(cached) = self.text_formats.borrow().get(&key) {
            return Some(cached.clone());
        }

        let family = if mono {
            w!("Consolas")
        } else if self.font_family_is_win11 {
            w!("Segoe UI Variable Text")
        } else {
            w!("Segoe UI")
        };
        let w_enum = match w_bucket {
            600 => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            500 => DWRITE_FONT_WEIGHT_MEDIUM,
            _ => DWRITE_FONT_WEIGHT_NORMAL,
        };

        let fmt: IDWriteTextFormat = unsafe {
            self.dwrite
                .CreateTextFormat(
                    family,
                    None,
                    w_enum,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size_key as f32 / 10.0,
                    w!("zh-CN"),
                )
                .ok()?
        };
        unsafe {
            let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
            let _ = fmt.SetTextAlignment(match align {
                1 => DWRITE_TEXT_ALIGNMENT_CENTER,
                2 => DWRITE_TEXT_ALIGNMENT_TRAILING,
                _ => DWRITE_TEXT_ALIGNMENT_LEADING,
            });
            let _ = fmt.SetParagraphAlignment(if top_align || mono {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            });
            let _ = fmt.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            });
            if trim && !wrap {
                let trim_opts = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                if let Ok(sign) = self.dwrite.CreateEllipsisTrimmingSign(&fmt) {
                    let _ = fmt.SetTrimming(&trim_opts, Some(&sign));
                }
            }
        }
        self.text_formats.borrow_mut().insert(key, fmt.clone());
        Some(fmt)
    }

    pub fn tabular_typography(&self) -> Option<&IDWriteTypography> {
        self.tabular_typography.as_ref()
    }

    /// Returns a cached display `IDWriteTextFormat` for hero clocks & numeric telemetry.
    pub fn get_clock_format(
        &self,
        font: ClockFont,
        size: f32,
        weight: u16,
        align: u8,
    ) -> Option<IDWriteTextFormat> {
        let size_key = (size.max(6.0) * 10.0).round() as u16;
        let w_bucket = match weight {
            650.. => 700,
            550..=649 => 600,
            450..=549 => 500,
            350..=449 => 400,
            _ => 300,
        };
        let key: ClockFormatKey = (font.code(), size_key, w_bucket, align);
        if let Some(cached) = self.clock_formats.borrow().get(&key) {
            return Some(cached.clone());
        }

        let (family, stretch) = match font {
            ClockFont::Modern => (
                if self.font_family_is_win11 {
                    w!("Segoe UI Variable Display")
                } else {
                    w!("Segoe UI")
                },
                DWRITE_FONT_STRETCH_NORMAL,
            ),
            ClockFont::Geometric => (w!("Bahnschrift"), DWRITE_FONT_STRETCH_SEMI_CONDENSED),
            ClockFont::Mono => (
                if self.font_family_is_win11 {
                    w!("Cascadia Mono")
                } else {
                    w!("Consolas")
                },
                DWRITE_FONT_STRETCH_NORMAL,
            ),
            ClockFont::Serif => (
                if self.font_family_is_win11 {
                    w!("Sitka Display")
                } else {
                    w!("Georgia")
                },
                DWRITE_FONT_STRETCH_NORMAL,
            ),
        };
        let w_enum = match w_bucket {
            700 => DWRITE_FONT_WEIGHT_BOLD,
            600 => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            500 => DWRITE_FONT_WEIGHT_MEDIUM,
            300 => DWRITE_FONT_WEIGHT_LIGHT,
            _ => DWRITE_FONT_WEIGHT_NORMAL,
        };
        let fmt: IDWriteTextFormat = unsafe {
            self.dwrite
                .CreateTextFormat(
                    family,
                    None,
                    w_enum,
                    DWRITE_FONT_STYLE_NORMAL,
                    stretch,
                    size_key as f32 / 10.0,
                    w!("zh-CN"),
                )
                .ok()?
        };
        unsafe {
            let _ = fmt.SetReadingDirection(DWRITE_READING_DIRECTION_LEFT_TO_RIGHT);
            let _ = fmt.SetTextAlignment(match align {
                1 => DWRITE_TEXT_ALIGNMENT_CENTER,
                2 => DWRITE_TEXT_ALIGNMENT_TRAILING,
                _ => DWRITE_TEXT_ALIGNMENT_LEADING,
            });
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        }
        self.clock_formats.borrow_mut().insert(key, fmt.clone());
        Some(fmt)
    }

    /// Returns a cached native icon font (`Segoe Fluent Icons` on Win11, `Segoe MDL2 Assets` on Win10).
    pub fn get_icon_format(&self, size: f32) -> Option<IDWriteTextFormat> {
        let size_key = (size.max(8.0) * 10.0).round() as u16;
        if let Some(cached) = self.icon_formats.borrow().get(&size_key) {
            return Some(cached.clone());
        }
        let family = if self.font_family_is_win11 {
            w!("Segoe Fluent Icons")
        } else {
            w!("Segoe MDL2 Assets")
        };
        let fmt: IDWriteTextFormat = unsafe {
            self.dwrite
                .CreateTextFormat(
                    family,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size_key as f32 / 10.0,
                    w!(""),
                )
                .ok()?
        };
        unsafe {
            let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        }
        self.icon_formats.borrow_mut().insert(size_key, fmt.clone());
        Some(fmt)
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
            // IMPORTANT: Keep SetDpi(96.0, 96.0) + matrix scale so Composition atlas `offset`
            // stays an exact integer physical pixel (dividing by 1.25 multiplies by repeating
            // binary 0.8 and makes snapped baselines jump ±1px between frames!). Direct2D
            // still supplies effective `pixelsPerDip = scale` and `text_rendering_params` to DirectWrite.
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            if let Some(params) = &self.text_rendering_params {
                dc.SetTextRenderingParams(params);
            }
            dc.SetTransform(&Matrix3x2 {
                M11: scale,
                M12: 0.0,
                M21: 0.0,
                M22: scale,
                M31: offset.x as f32,
                M32: offset.y as f32,
            });
            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }

        draw(&dc, &self.dwrite);

        unsafe { interop.EndDraw() }
    }

    /// Uploads a raw premultiplied BGRA pixel buffer directly to a Composition surface at 96 DPI.
    pub fn upload_bgra_surface(
        &self,
        surface: &CompositionDrawingSurface,
        width: u32,
        height: u32,
        bgra: &[u8],
    ) -> Result<()> {
        use windows::Win32::Graphics::Direct2D::Common::{
            D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
        };
        use windows::Win32::Graphics::Direct2D::{
            ID2D1RenderTarget, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES,
        };
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

        self.draw_surface(surface, 96.0, |dc, _| {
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
            if let Ok(bmp) = unsafe {
                ID2D1RenderTarget::CreateBitmap(
                    dc,
                    size,
                    Some(bgra.as_ptr() as *const _),
                    pitch,
                    &props,
                )
            } {
                let dst = D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: width as f32,
                    bottom: height as f32,
                };
                unsafe {
                    ID2D1RenderTarget::DrawBitmap(
                        dc,
                        &bmp,
                        Some(&dst),
                        1.0,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
            }
        })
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use windows::Win32::Graphics::DirectWrite::{
        IDWriteFont, IDWriteTextAnalysisSource, IDWriteTextAnalysisSource_Impl,
        DWRITE_READING_DIRECTION,
    };
    use windows_core::{implement, PCWSTR};

    #[implement(IDWriteTextAnalysisSource)]
    struct TestAnalysisSource {
        text: Vec<u16>,
        locale: Vec<u16>,
    }

    impl IDWriteTextAnalysisSource_Impl for TestAnalysisSource_Impl {
        fn GetTextAtPosition(
            &self,
            textposition: u32,
            textstring: *mut *mut u16,
            textlength: *mut u32,
        ) -> Result<()> {
            let pos = textposition as usize;
            unsafe {
                if pos >= self.text.len() {
                    *textstring = std::ptr::null_mut();
                    *textlength = 0;
                } else {
                    *textstring = self.text[pos..].as_ptr() as *mut u16;
                    *textlength = (self.text.len() - pos) as u32;
                }
            }
            Ok(())
        }

        fn GetTextBeforePosition(
            &self,
            textposition: u32,
            textstring: *mut *mut u16,
            textlength: *mut u32,
        ) -> Result<()> {
            let pos = (textposition as usize).min(self.text.len());
            unsafe {
                if pos == 0 {
                    *textstring = std::ptr::null_mut();
                    *textlength = 0;
                } else {
                    *textstring = self.text.as_ptr() as *mut u16;
                    *textlength = pos as u32;
                }
            }
            Ok(())
        }

        fn GetParagraphReadingDirection(&self) -> DWRITE_READING_DIRECTION {
            DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
        }

        fn GetLocaleName(
            &self,
            _textposition: u32,
            textlength: *mut u32,
            localename: *mut *mut u16,
        ) -> Result<()> {
            unsafe {
                *textlength = self.text.len() as u32;
                *localename = self.locale.as_ptr() as *mut u16;
            }
            Ok(())
        }

        fn GetNumberSubstitution(
            &self,
            _textposition: u32,
            textlength: *mut u32,
            numbersubstitution: windows_core::OutRef<
                windows::Win32::Graphics::DirectWrite::IDWriteNumberSubstitution,
            >,
        ) -> Result<()> {
            unsafe {
                *textlength = self.text.len() as u32;
                let _ = numbersubstitution.write(None);
            }
            Ok(())
        }
    }

    #[test]
    fn custom_rendering_params_and_uniform_zh_cn_fallback() {
        let dwrite: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).expect("DWrite factory") };
        assert!(create_custom_rendering_params(&dwrite).is_some());

        let f2: IDWriteFactory2 = dwrite.cast().expect("IDWriteFactory2");
        let fallback = unsafe { f2.GetSystemFontFallback().expect("system font fallback") };
        let sample = "烂奇迹不小心惹了上帝嚴重似情侶講分手";
        let utf16: Vec<u16> = sample.encode_utf16().collect();
        let mut locale: Vec<u16> = "zh-CN".encode_utf16().collect();
        locale.push(0);
        let src: IDWriteTextAnalysisSource = TestAnalysisSource {
            text: utf16.clone(),
            locale,
        }
        .into();

        let mut families = HashSet::new();
        let mut pos = 0u32;
        while pos < utf16.len() as u32 {
            let mut mapped_len = 0u32;
            let mut font: Option<IDWriteFont> = None;
            let mut scale = 1.0f32;
            unsafe {
                fallback
                    .MapCharacters(
                        &src,
                        pos,
                        utf16.len() as u32 - pos,
                        None,
                        PCWSTR::from_raw(w!("Segoe UI Variable Text").as_ptr()),
                        DWRITE_FONT_WEIGHT_MEDIUM,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        &mut mapped_len,
                        &mut font,
                        &mut scale,
                    )
                    .expect("MapCharacters");
            }
            assert!(mapped_len > 0);
            if let Some(f) = font {
                let fam = unsafe { f.GetFontFamily().unwrap() };
                let names = unsafe { fam.GetFamilyNames().unwrap() };
                let len = unsafe { names.GetStringLength(0).unwrap() };
                let mut buf = vec![0u16; (len + 1) as usize];
                unsafe { names.GetString(0, &mut buf).unwrap() };
                let name = String::from_utf16_lossy(&buf[..len as usize]);
                assert!(
                    !name.contains("Yu Gothic"),
                    "unexpected Yu Gothic split fallback: {name}"
                );
                families.insert(name);
            }
            pos += mapped_len;
        }
        assert_eq!(
            families.len(),
            1,
            "all Hanzi should resolve to one unified font family, got {families:?}"
        );
    }
}
