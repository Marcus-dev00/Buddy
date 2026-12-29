//! Real GPU-accelerated frosted Acrylic blur via `CLSID_D2D1GaussianBlur`
//! and `Windows.UI.Composition` `CompositionEffectFactory`.
//!
//! Pure `CreateHostBackdropBrush()` only gives an unblurred desktop copy; wrapping
//! it in a Direct2D GaussianBlur effect graph inside `dwm.exe` produces genuine
//! Windows 11 frosted glass with zero per-frame CPU cost.

use std::cell::RefCell;

use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl};
use windows::UI::Composition::{
    CompositionBrush, CompositionEffectSourceParameter, Compositor,
};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::Common::D2D1_BORDER_MODE_HARD;
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
    GRAPHICS_EFFECT_PROPERTY_MAPPING, GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT,
};
use windows_core::{h, implement, Interface, Result, GUID, HSTRING, PCWSTR};

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct GaussianBlurEffect {
    name: RefCell<HSTRING>,
    blur_amount: f32,
    source: IGraphicsEffectSource,
}

impl IGraphicsEffectSource_Impl for GaussianBlurEffect_Impl {}

impl IGraphicsEffect_Impl for GaussianBlurEffect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(self.name.borrow().clone())
    }

    fn SetName(&self, name: &HSTRING) -> Result<()> {
        *self.name.borrow_mut() = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for GaussianBlurEffect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(CLSID_D2D1GaussianBlur)
    }

    fn GetNamedPropertyMapping(
        &self,
        name: &PCWSTR,
        index: *mut u32,
        mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        let s = unsafe { name.to_string().unwrap_or_default() };
        let idx = match s.as_str() {
            "BlurAmount" => 0,
            "Optimization" => 1,
            "BorderMode" => 2,
            _ => return Err(E_INVALIDARG.into()),
        };
        unsafe {
            if !index.is_null() {
                *index = idx;
            }
            if !mapping.is_null() {
                *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
            }
        }
        Ok(())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(3)
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        match index {
            0 => PropertyValue::CreateSingle(self.blur_amount)?.cast(),
            1 => PropertyValue::CreateUInt32(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32)?.cast(),
            2 => PropertyValue::CreateUInt32(D2D1_BORDER_MODE_HARD.0 as u32)?.cast(),
            _ => Err(E_INVALIDARG.into()),
        }
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index == 0 {
            Ok(self.source.clone())
        } else {
            Err(E_INVALIDARG.into())
        }
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

/// Creates a frosted Gaussian-blurred `HostBackdropBrush` for `Windows.UI.Composition`.
/// Falls back cleanly to a plain `HostBackdropBrush` if the OS rejects the effect graph.
pub fn create_frosted_backdrop_brush(
    compositor: &Compositor,
    blur_amount: f32,
) -> Result<CompositionBrush> {
    let host = compositor.CreateHostBackdropBrush()?;
    let built: Result<CompositionBrush> = (|| {
        let src: IGraphicsEffectSource =
            CompositionEffectSourceParameter::Create(h!("Backdrop"))?.cast()?;
        let effect: IGraphicsEffect = GaussianBlurEffect {
            name: RefCell::new(HSTRING::from("AcrylicBlur")),
            blur_amount: blur_amount.clamp(0.0, 64.0),
            source: src,
        }
        .into();
        let factory = compositor.CreateEffectFactory(&effect)?;
        let brush = factory.CreateBrush()?;
        brush.SetSourceParameter(h!("Backdrop"), &host)?;
        brush.cast()
    })();

    match built {
        Ok(b) => Ok(b),
        Err(_) => host.cast(),
    }
}
