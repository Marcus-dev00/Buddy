//! Pure Win32/WIC image decoding, encoding, resampling, hashing, and clipboard helpers.
//! Zero dependency on external Rust image codec crates.

use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Mutex;
use windows::Win32::Foundation::{
    CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE, HGLOBAL,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng,
    GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGRA, IWICBitmapFrameEncode,
    IWICBitmapScaler, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows_core::{GUID, PCWSTR, PWSTR};

const CF_DIB_FMT: u32 = 8;
const CF_UNICODETEXT_FMT: u32 = 13;

/// Top-down 32-bpp BGRA bitmap buffer.
#[derive(Clone, Debug)]
pub struct BgraImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl BgraImage {
    pub fn from_raw(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        if width == 0 || height == 0 || pixels.len() < expected {
            return None;
        }
        let mut p = pixels;
        p.truncate(expected);
        Some(Self {
            width,
            height,
            pixels: p,
        })
    }
}

/// Ensures COM is initialized on the calling thread without failing if already STA/MTA.
fn ensure_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn decode_with_factory(
    factory: &IWICImagingFactory,
    frame: &windows::Win32::Graphics::Imaging::IWICBitmapFrameDecode,
    max_dim: Option<u32>,
) -> Option<BgraImage> {
    unsafe {
        let mut orig_w = 0u32;
        let mut orig_h = 0u32;
        frame.GetSize(&mut orig_w, &mut orig_h).ok()?;
        if orig_w == 0 || orig_h == 0 {
            return None;
        }

        let (tw, th) = if let Some(limit) = max_dim {
            if orig_w > limit || orig_h > limit {
                let scale = (limit as f32 / orig_w as f32).min(limit as f32 / orig_h as f32);
                (
                    ((orig_w as f32 * scale).round() as u32).max(1),
                    ((orig_h as f32 * scale).round() as u32).max(1),
                )
            } else {
                (orig_w, orig_h)
            }
        } else {
            (orig_w, orig_h)
        };

        let converter = factory.CreateFormatConverter().ok()?;
        if tw != orig_w || th != orig_h {
            let scaler: IWICBitmapScaler = factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(frame, tw, th, WICBitmapInterpolationModeFant)
                .ok()?;
            converter
                .Initialize(
                    &scaler,
                    &GUID_WICPixelFormat32bppBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
        } else {
            converter
                .Initialize(
                    frame,
                    &GUID_WICPixelFormat32bppBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
        }

        let stride = tw.checked_mul(4)?;
        let len = (stride as usize).checked_mul(th as usize)?;
        let mut pixels = vec![0u8; len];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut pixels)
            .ok()?;

        Some(BgraImage {
            width: tw,
            height: th,
            pixels,
        })
    }
}

/// Decodes any WIC-supported image file (PNG/JPEG/BMP/GIF/WebP/ICO/TIFF) into top-down BGRA.
pub fn decode_image_file(path: &Path, max_dim: Option<u32>) -> Option<BgraImage> {
    ensure_com();
    let mut wide: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    wide.push(0);
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        decode_with_factory(&factory, &frame, max_dim)
    }
}

/// Decodes any WIC-supported image from in-memory bytes into top-down BGRA.
pub fn decode_image_bytes(bytes: &[u8], max_dim: Option<u32>) -> Option<BgraImage> {
    if bytes.is_empty() {
        return None;
    }
    ensure_com();
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        decode_with_factory(&factory, &frame, max_dim)
    }
}

/// Wraps a Windows clipboard `CF_DIB` payload with a 14-byte BMP header and decodes it via WIC.
pub fn decode_cf_dib(dib: &[u8]) -> Option<BgraImage> {
    if dib.len() < 40 {
        return None;
    }
    let bi_size = u32::from_le_bytes(dib[0..4].try_into().ok()?);
    if bi_size < 12 || (bi_size as usize) > dib.len() {
        return None;
    }
    let (bi_bit_count, bi_compression, bi_clr_used) = if bi_size >= 40 {
        let bc = u16::from_le_bytes(dib[14..16].try_into().ok()?);
        let comp = u32::from_le_bytes(dib[16..20].try_into().ok()?);
        let clr = u32::from_le_bytes(dib[32..36].try_into().ok()?);
        (bc, comp, clr)
    } else {
        (24, 0, 0)
    };

    let palette_entries = if bi_clr_used > 0 {
        bi_clr_used
    } else if bi_bit_count <= 8 {
        1u32 << bi_bit_count
    } else if bi_compression == 3 && bi_size == 40 {
        3
    } else {
        0
    };

    let bf_off_bits = 14u32.saturating_add(bi_size).saturating_add(palette_entries * 4);
    let file_size = 14u32.saturating_add(dib.len() as u32);

    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&bf_off_bits.to_le_bytes());
    bmp.extend_from_slice(dib);

    decode_image_bytes(&bmp, None)
}

/// Encodes a top-down BGRA image to a file via WIC.
pub fn encode_image_to_file(
    img: &BgraImage,
    path: &Path,
    format_guid: &GUID,
) -> Result<(), String> {
    if img.width == 0 || img.height == 0 {
        return Err("image has zero dimensions".into());
    }
    ensure_com();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut wide: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    wide.push(0);

    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory failed: {e}"))?;
        let stream = factory
            .CreateStream()
            .map_err(|e| format!("WIC stream failed: {e}"))?;
        stream
            .InitializeFromFilename(PCWSTR(wide.as_ptr()), GENERIC_WRITE.0)
            .map_err(|e| format!("WIC open file failed: {e}"))?;
        let encoder = factory
            .CreateEncoder(format_guid, std::ptr::null())
            .map_err(|e| format!("WIC create encoder failed: {e}"))?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("WIC encoder init failed: {e}"))?;

        let mut frame_opt: Option<IWICBitmapFrameEncode> = None;
        encoder
            .CreateNewFrame(&mut frame_opt, std::ptr::null_mut())
            .map_err(|e| format!("WIC create frame failed: {e}"))?;
        let frame = frame_opt.ok_or_else(|| "WIC returned empty frame".to_string())?;
        frame
            .Initialize(None)
            .map_err(|e| format!("WIC frame init failed: {e}"))?;
        frame
            .SetSize(img.width, img.height)
            .map_err(|e| format!("WIC SetSize failed: {e}"))?;

        let is_jpeg = *format_guid == GUID_ContainerFormatJpeg;
        let mut fmt = if is_jpeg {
            GUID_WICPixelFormat24bppBGR
        } else {
            GUID_WICPixelFormat32bppBGRA
        };
        frame
            .SetPixelFormat(&mut fmt)
            .map_err(|e| format!("WIC SetPixelFormat failed: {e}"))?;

        if fmt == GUID_WICPixelFormat24bppBGR {
            let stride = ((img.width as usize) * 3 + 3) & !3;
            let mut bgr = vec![0u8; stride * img.height as usize];
            for y in 0..img.height as usize {
                let src_row = &img.pixels[y * img.width as usize * 4..];
                let dst_row = &mut bgr[y * stride..];
                for x in 0..img.width as usize {
                    dst_row[x * 3] = src_row[x * 4];
                    dst_row[x * 3 + 1] = src_row[x * 4 + 1];
                    dst_row[x * 3 + 2] = src_row[x * 4 + 2];
                }
            }
            frame
                .WritePixels(img.height, stride as u32, &bgr)
                .map_err(|e| format!("WIC WritePixels 24bpp failed: {e}"))?;
        } else {
            let stride = img.width * 4;
            frame
                .WritePixels(img.height, stride, &img.pixels)
                .map_err(|e| format!("WIC WritePixels 32bpp failed: {e}"))?;
        }

        frame
            .Commit()
            .map_err(|e| format!("WIC frame commit failed: {e}"))?;
        encoder
            .Commit()
            .map_err(|e| format!("WIC encoder commit failed: {e}"))?;
    }
    Ok(())
}

pub fn save_png(img: &BgraImage, path: &Path) -> Result<(), String> {
    encode_image_to_file(img, path, &GUID_ContainerFormatPng)
}

pub fn save_jpeg(img: &BgraImage, path: &Path) -> Result<(), String> {
    encode_image_to_file(img, path, &GUID_ContainerFormatJpeg)
}

/// Encodes a top-down BGRA image into a bottom-up 32-bpp `CF_DIB` buffer (40-byte header + pixels).
pub fn encode_cf_dib(img: &BgraImage) -> Vec<u8> {
    let w = img.width as usize;
    let h = img.height as usize;
    let row_bytes = w * 4;
    let pixel_bytes = row_bytes * h;
    let mut dib = Vec::with_capacity(40 + pixel_bytes);

    dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
    dib.extend_from_slice(&(img.width as i32).to_le_bytes()); // biWidth
    dib.extend_from_slice(&(img.height as i32).to_le_bytes()); // biHeight (positive = bottom-up)
    dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    dib.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    dib.extend_from_slice(&(pixel_bytes as u32).to_le_bytes()); // biSizeImage
    dib.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
    dib.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
    dib.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    dib.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

    for y in (0..h).rev() {
        let start = y * row_bytes;
        dib.extend_from_slice(&img.pixels[start..start + row_bytes]);
    }
    dib
}

/// Encodes a top-down BGRA image into a complete in-memory BMP file (useful for WinRT OCR).
pub fn encode_bmp_bytes(img: &BgraImage) -> Vec<u8> {
    let dib = encode_cf_dib(img);
    let file_size = 14u32.saturating_add(dib.len() as u32);
    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&54u32.to_le_bytes());
    bmp.extend_from_slice(&dib);
    bmp
}

/// Crops a rectangular region from a top-down BGRA image, clamping cleanly to bounds.
pub fn crop_bgra(src: &BgraImage, x: u32, y: u32, w: u32, h: u32) -> Option<BgraImage> {
    if src.width == 0 || src.height == 0 || w == 0 || h == 0 {
        return None;
    }
    let sx = x.min(src.width.saturating_sub(1));
    let sy = y.min(src.height.saturating_sub(1));
    let cw = w.min(src.width - sx);
    let ch = h.min(src.height - sy);
    if cw == 0 || ch == 0 {
        return None;
    }
    let mut pixels = Vec::with_capacity((cw as usize) * (ch as usize) * 4);
    let src_stride = src.width as usize * 4;
    let dst_row = cw as usize * 4;
    for row in sy..sy + ch {
        let off = row as usize * src_stride + sx as usize * 4;
        pixels.extend_from_slice(&src.pixels[off..off + dst_row]);
    }
    Some(BgraImage {
        width: cw,
        height: ch,
        pixels,
    })
}

/// Pure-Rust bilinear resampler for top-down BGRA images.
pub fn resize_bgra(src: &BgraImage, dst_w: u32, dst_h: u32) -> BgraImage {
    let dw = dst_w.max(1);
    let dh = dst_h.max(1);
    if dw == src.width && dh == src.height {
        return src.clone();
    }
    let mut out = vec![0u8; (dw as usize) * (dh as usize) * 4];
    let sw = src.width as f32;
    let sh = src.height as f32;
    let max_x = src.width.saturating_sub(1);
    let max_y = src.height.saturating_sub(1);

    for y in 0..dh {
        let fy = if dh > 1 {
            (y as f32) * (sh - 1.0) / ((dh - 1) as f32)
        } else {
            0.0
        };
        let y0 = (fy.floor() as u32).min(max_y);
        let y1 = (y0 + 1).min(max_y);
        let ty = fy - y0 as f32;

        for x in 0..dw {
            let fx = if dw > 1 {
                (x as f32) * (sw - 1.0) / ((dw - 1) as f32)
            } else {
                0.0
            };
            let x0 = (fx.floor() as u32).min(max_x);
            let x1 = (x0 + 1).min(max_x);
            let tx = fx - x0 as f32;

            let i00 = ((y0 * src.width + x0) * 4) as usize;
            let i10 = ((y0 * src.width + x1) * 4) as usize;
            let i01 = ((y1 * src.width + x0) * 4) as usize;
            let i11 = ((y1 * src.width + x1) * 4) as usize;
            let dst = ((y * dw + x) * 4) as usize;

            for c in 0..4 {
                let v00 = src.pixels[i00 + c] as f32;
                let v10 = src.pixels[i10 + c] as f32;
                let v01 = src.pixels[i01 + c] as f32;
                let v11 = src.pixels[i11 + c] as f32;
                let top = v00 + (v10 - v00) * tx;
                let bot = v01 + (v11 - v01) * tx;
                out[dst + c] = (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    BgraImage {
        width: dw,
        height: dh,
        pixels: out,
    }
}

/// Computes a fit-scaled dimension pair preserving aspect ratio.
pub fn fit_within(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 || max_w == 0 || max_h == 0 {
        return (1, 1);
    }
    let scale = (max_w as f32 / src_w as f32)
        .min(max_h as f32 / src_h as f32)
        .min(1.0);
    (
        ((src_w as f32 * scale).round() as u32).max(1),
        ((src_h as f32 * scale).round() as u32).max(1),
    )
}

pub fn text_sha256(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"txt:");
    hasher.update(text.as_bytes());
    format!("{:x}", hasher.finalize())
}

pub fn image_bgra_sha256(img: &BgraImage) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"img:");
    hasher.update(img.width.to_le_bytes());
    hasher.update(img.height.to_le_bytes());
    hasher.update(&img.pixels);
    format!("{:x}", hasher.finalize())
}

/// Prevents Buddy's own clipboard writes from echoing back into the Memory DB.
#[derive(Default)]
pub struct SelfCopyGuard {
    last_sha: Mutex<Option<(String, i64)>>,
}

impl SelfCopyGuard {
    pub fn mark(&self, sha: &str) {
        if let Ok(mut g) = self.last_sha.lock() {
            *g = Some((sha.to_string(), crate::memory::db::now_ms()));
        }
    }

    pub fn is_recent_self_copy(&self, sha: &str) -> bool {
        if let Ok(g) = self.last_sha.lock() {
            if let Some((s, ts)) = g.as_ref() {
                return s == sha && (crate::memory::db::now_ms() - ts) < 3500;
            }
        }
        false
    }
}

pub fn write_text_to_clipboard(text: &str, guard: &SelfCopyGuard) -> Result<(), String> {
    guard.mark(&text_sha256(text));
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(None).is_err() {
            return Err("OpenClipboard failed".into());
        }
        let _ = EmptyClipboard();
        let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes).map_err(|e| {
            let _ = CloseClipboard();
            e.to_string()
        })?;
        let ptr = GlobalLock(hmem) as *mut u16;
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hmem);
        }
        let res = SetClipboardData(CF_UNICODETEXT_FMT, Some(HANDLE(hmem.0)));
        let _ = CloseClipboard();
        if res.is_err() {
            return Err("SetClipboardData text failed".into());
        }
    }
    Ok(())
}

pub fn write_image_to_clipboard(img: &BgraImage, guard: &SelfCopyGuard) -> Result<(), String> {
    guard.mark(&image_bgra_sha256(img));
    let dib = encode_cf_dib(img);
    unsafe {
        if OpenClipboard(None).is_err() {
            return Err("OpenClipboard failed".into());
        }
        let _ = EmptyClipboard();
        let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, dib.len()).map_err(|e| {
            let _ = CloseClipboard();
            e.to_string()
        })?;
        let ptr = GlobalLock(hmem) as *mut u8;
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(dib.as_ptr(), ptr, dib.len());
            let _ = GlobalUnlock(hmem);
        }
        let res = SetClipboardData(CF_DIB_FMT, Some(HANDLE(hmem.0)));
        let _ = CloseClipboard();
        if res.is_err() {
            return Err("SetClipboardData CF_DIB failed".into());
        }
    }
    Ok(())
}

pub fn read_clipboard_text() -> Option<String> {
    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let mut out = None;
        if IsClipboardFormatAvailable(CF_UNICODETEXT_FMT).is_ok() {
            if let Ok(handle) = GetClipboardData(CF_UNICODETEXT_FMT) {
                let hmem = HGLOBAL(handle.0);
                let ptr = GlobalLock(hmem) as *const u16;
                if !ptr.is_null() {
                    let mut len = 0usize;
                    while *ptr.add(len) != 0 && len < 262_144 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(ptr, len);
                    let s = String::from_utf16_lossy(slice);
                    if !s.is_empty() {
                        out = Some(s);
                    }
                    let _ = GlobalUnlock(hmem);
                }
            }
        }
        let _ = CloseClipboard();
        out
    }
}

pub fn foreground_app_name() -> String {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return "Windows".to_string();
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return "Buddy".to_string();
        }
        if let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                proc_h,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(proc_h);
            if ok && len > 0 {
                let path = String::from_utf16_lossy(&buf[..len as usize]);
                if let Some(name) = Path::new(&path).file_name().and_then(|s| s.to_str()) {
                    return name.to_string();
                }
            }
        }
    }
    "Desktop".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_2x2() -> BgraImage {
        BgraImage {
            width: 2,
            height: 2,
            pixels: vec![
                // row 0: red, green
                0, 0, 255, 255, 0, 255, 0, 255,
                // row 1: blue, white
                255, 0, 0, 255, 255, 255, 255, 255,
            ],
        }
    }

    #[test]
    fn crop_and_resize_preserve_bounds_and_pixels() {
        let img = sample_2x2();
        let cropped = crop_bgra(&img, 1, 1, 5, 5).unwrap();
        assert_eq!((cropped.width, cropped.height), (1, 1));
        assert_eq!(cropped.pixels, vec![255, 255, 255, 255]);

        let scaled = resize_bgra(&img, 4, 4);
        assert_eq!((scaled.width, scaled.height), (4, 4));
        assert_eq!(scaled.pixels.len(), 64);
        // Top-left pixel stays red
        assert_eq!(&scaled.pixels[0..4], &[0, 0, 255, 255]);
    }

    #[test]
    fn bmp_and_dib_headers_are_valid() {
        let img = sample_2x2();
        let dib = encode_cf_dib(&img);
        assert_eq!(dib.len(), 40 + 16);
        assert_eq!(u32::from_le_bytes(dib[0..4].try_into().unwrap()), 40);
        // Bottom-up: first row in DIB is row 1 (blue)
        assert_eq!(&dib[40..44], &[255, 0, 0, 255]);

        let bmp = encode_bmp_bytes(&img);
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(
            u32::from_le_bytes(bmp[2..6].try_into().unwrap()) as usize,
            bmp.len()
        );
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 54);
    }

    #[test]
    fn self_copy_guard_tracks_recent_sha() {
        let guard = SelfCopyGuard::default();
        let sha = text_sha256("hello");
        assert!(!guard.is_recent_self_copy(&sha));
        guard.mark(&sha);
        assert!(guard.is_recent_self_copy(&sha));
        assert!(!guard.is_recent_self_copy(&text_sha256("other")));
    }
}
