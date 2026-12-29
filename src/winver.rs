//! Windows version, transparency, accent color, wallpaper sampling, and UI locale detection.

use std::ffi::c_void;
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmapScaler, IWICImagingFactory,
    WICBitmapInterpolationModeFant, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    KEY_READ, REG_DWORD, REG_SZ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SPI_GETDESKWALLPAPER,
};
use windows::core::{w, PCWSTR};

/// Returns the Windows NT build number from Registry (`CurrentBuildNumber`).
/// Never inspects `ProductName`, which still says "Windows 10" on Windows 11.
pub fn build_number() -> u32 {
    read_reg_string(
        HKEY_LOCAL_MACHINE,
        w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
        w!("CurrentBuildNumber"),
    )
    .and_then(|s| s.trim().parse::<u32>().ok())
    .unwrap_or(0)
}

/// True on Windows 11 (build 22000 or newer).
pub fn is_win11() -> bool {
    build_number() >= 22000
}

/// True when Windows "Transparency effects" toggle is enabled (defaults to true if absent).
pub fn transparency_enabled() -> bool {
    read_reg_dword(
        HKEY_CURRENT_USER,
        w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
        w!("EnableTransparency"),
    )
    .map(|v| v != 0)
    .unwrap_or(true)
}

/// True when host backdrop Acrylic blur is available and enabled.
pub fn blur_behind() -> bool {
    is_win11() && transparency_enabled()
}

/// True when Windows client-area animations are enabled (defaults to true).
pub fn animations_enabled() -> bool {
    let mut enabled: i32 = 1;
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut enabled as *mut i32 as *mut c_void),
            Default::default(),
        )
        .is_ok()
    };
    if ok { enabled != 0 } else { true }
}

/// True when the system UI language defaults to Chinese (primary lang ID 0x04).
pub fn system_prefers_zh() -> bool {
    unsafe { (GetUserDefaultUILanguage() & 0x03FF) == 0x0004 }
}

/// Returns the user's Windows accent color, falling back to Buddy Cyan.
pub fn windows_accent_rgb() -> (u8, u8, u8) {
    if let Ok(settings) = UISettings::new() {
        if let Ok(c) = settings.GetColorValue(UIColorType::Accent) {
            return (c.R, c.G, c.B);
        }
    }
    (56, 189, 248)
}

/// Extracts a pleasant accent color from the current desktop wallpaper via WIC.
pub fn wallpaper_accent_rgb() -> Option<(u8, u8, u8)> {
    let mut path_buf = [0u16; 520];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path_buf.len() as u32,
            Some(path_buf.as_mut_ptr() as *mut c_void),
            Default::default(),
        )
        .is_ok()
    };
    if !ok {
        return None;
    }
    let len = path_buf.iter().position(|&c| c == 0).unwrap_or(path_buf.len());
    if len == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&path_buf[..len]);
    sample_image_accent(&path)
}

fn sample_image_accent(path: &str) -> Option<(u8, u8, u8)> {
    let mut wide: Vec<u16> = path.encode_utf16().collect();
    wide.push(0);

    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                windows::Win32::Foundation::GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;

        let scaler: IWICBitmapScaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, 32, 32, WICBitmapInterpolationModeFant)
            .ok()?;

        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppBGRA,
                windows::Win32::Graphics::Imaging::WICBitmapDitherTypeNone,
                None,
                0.0,
                windows::Win32::Graphics::Imaging::WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let mut pixels = [0u8; 32 * 32 * 4];
        converter.CopyPixels(std::ptr::null(), 32 * 4, &mut pixels).ok()?;

        Some(pick_accent_from_bgra(&pixels))
    }
}

/// Pure function: computes a balanced accent RGB from sampled BGRA pixels,
/// weighting moderately saturated, non-extreme-brightness colors higher.
pub fn pick_accent_from_bgra(bgra: &[u8]) -> (u8, u8, u8) {
    let mut sum_r = 0.0f64;
    let mut sum_g = 0.0f64;
    let mut sum_b = 0.0f64;
    let mut sum_w = 0.0f64;

    let mut all_r = 0.0f64;
    let mut all_g = 0.0f64;
    let mut all_b = 0.0f64;
    let mut count = 0.0f64;

    for px in bgra.chunks_exact(4) {
        let b = px[0] as f64;
        let g = px[1] as f64;
        let r = px[2] as f64;
        all_r += r;
        all_g += g;
        all_b += b;
        count += 1.0;

        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let lum = (max_c + min_c) * 0.5 / 255.0;
        let sat = if max_c > 0.0 {
            (max_c - min_c) / max_c
        } else {
            0.0
        };
        if (0.18..=0.85).contains(&lum) && sat >= 0.22 {
            let w = 0.3 + sat * 2.2;
            sum_r += r * w;
            sum_g += g * w;
            sum_b += b * w;
            sum_w += w;
        }
    }

    let (r, g, b) = if sum_w > 0.0 {
        (sum_r / sum_w, sum_g / sum_w, sum_b / sum_w)
    } else if count > 0.0 {
        (all_r / count, all_g / count, all_b / count)
    } else {
        return (56, 189, 248);
    };

    // Gently lift very dark averages so they glow cleanly on dark glass.
    let lift = {
        let lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
        if lum < 0.48 && lum > 0.01 {
            (0.55 / lum).min(2.2)
        } else {
            1.0
        }
    };
    (
        (r * lift).clamp(40.0, 255.0).round() as u8,
        (g * lift).clamp(40.0, 255.0).round() as u8,
        (b * lift).clamp(40.0, 255.0).round() as u8,
    )
}

fn read_reg_dword(root: HKEY, subkey: PCWSTR, value_name: PCWSTR) -> Option<u32> {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root, subkey, Some(0), KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let mut kind = REG_DWORD;
        let mut data: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let res = RegQueryValueExW(
            hkey,
            value_name,
            None,
            Some(&mut kind),
            Some(&mut data as *mut u32 as *mut u8),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        if res.is_ok() && kind == REG_DWORD {
            Some(data)
        } else {
            None
        }
    }
}

fn read_reg_string(root: HKEY, subkey: PCWSTR, value_name: PCWSTR) -> Option<String> {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root, subkey, Some(0), KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let mut kind = REG_SZ;
        let mut buf = [0u16; 128];
        let mut size = (buf.len() * 2) as u32;
        let res = RegQueryValueExW(
            hkey,
            value_name,
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        if res.is_ok() && kind == REG_SZ {
            let units = (size as usize) / 2;
            let len = buf[..units.min(buf.len())]
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(units.min(buf.len()));
            Some(String::from_utf16_lossy(&buf[..len]))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_saturated_accent_over_neutral_gray() {
        let mut pixels = Vec::new();
        // 10 neutral dark gray pixels
        for _ in 0..10 {
            pixels.extend_from_slice(&[40, 40, 40, 255]);
        }
        // 4 vibrant cyan pixels (BGRA)
        for _ in 0..4 {
            pixels.extend_from_slice(&[240, 180, 40, 255]);
        }
        let (r, g, b) = pick_accent_from_bgra(&pixels);
        assert!(b > r && b > 180 && g > 140, "expected cyan-ish accent, got ({r},{g},{b})");
    }

    #[test]
    fn lifts_very_dark_fallback_gracefully() {
        let pixels = [20u8, 20, 20, 255].repeat(4);
        let (r, g, b) = pick_accent_from_bgra(&pixels);
        assert!(r >= 40 && g >= 40 && b >= 40);
    }
}
