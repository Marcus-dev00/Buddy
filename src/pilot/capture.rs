//! Silent target-window enumeration, `PrintWindow` background capture (zero focus steal),
//! frame-diff motion detection, and JPEG base64 encoding for vision status checks.

use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible,
};
use windows_core::{BOOL, PWSTR};

use crate::memory::media::{fit_within, resize_bgra, save_jpeg, BgraImage};
use crate::net::base64_encode;

const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

#[derive(Clone, Debug)]
pub struct TargetWindow {
    pub hwnd_raw: isize,
    pub title: String,
    pub exe_name: String,
    #[allow(dead_code)]
    pub rect: (i32, i32, i32, i32),
}

fn get_title(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }
}

fn get_class(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut buf);
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }
}

fn get_exe_name(pid: u32) -> String {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                h,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(h);
            if ok && len > 0 {
                let full = String::from_utf16_lossy(&buf[..len as usize]);
                return Path::new(&full)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&full)
                    .to_string();
            }
        }
    }
    String::new()
}

fn is_shell_class(cls: &str) -> bool {
    matches!(
        cls,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "BuddyIslandOverlayClass"
            | "BuddySettingsWindowClass"
            | "BuddyV2QuickSearchClass"
            | "BuddyV2QuickLookWindowClass"
    )
}

fn list_visible_windows(own_pid: u32) -> Vec<TargetWindow> {
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            let ctx = &mut *(lparam.0 as *mut (u32, Vec<TargetWindow>));
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 || pid == ctx.0 {
                return BOOL(1);
            }
            let cls = get_class(hwnd);
            if is_shell_class(&cls) {
                return BOOL(1);
            }
            let title = get_title(hwnd);
            if title.trim().is_empty() {
                return BOOL(1);
            }
            let mut rc = RECT::default();
            if GetWindowRect(hwnd, &mut rc).is_err() {
                return BOOL(1);
            }
            let w = rc.right - rc.left;
            let h = rc.bottom - rc.top;
            if w < 160 || h < 120 {
                return BOOL(1);
            }
            ctx.1.push(TargetWindow {
                hwnd_raw: hwnd.0 as isize,
                title,
                exe_name: get_exe_name(pid),
                rect: (rc.left, rc.top, rc.right, rc.bottom),
            });
            BOOL(1)
        }
    }

    let mut ctx: (u32, Vec<TargetWindow>) = (own_pid, Vec::new());
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.1
}

/// Finds the first visible external window matching `hint` by exe stem or window title.
pub fn find_target_window(hint: &str) -> Option<TargetWindow> {
    let q = hint.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let own_pid = std::process::id();
    let wins = list_visible_windows(own_pid);
    wins.iter()
        .find(|w| w.exe_name.to_lowercase() == q)
        .or_else(|| {
            wins.iter()
                .find(|w| w.exe_name.to_lowercase().contains(&q) || w.title.to_lowercase().contains(&q))
        })
        .cloned()
}

/// Returns the foreground window if it is external, otherwise the top-most normal visible window.
pub fn active_external_window(own_pid: u32) -> Option<TargetWindow> {
    unsafe {
        let fg = GetForegroundWindow();
        if !fg.0.is_null() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid != 0 && pid != own_pid && !is_shell_class(&get_class(fg)) {
                let title = get_title(fg);
                let mut rc = RECT::default();
                if !title.trim().is_empty() && GetWindowRect(fg, &mut rc).is_ok() {
                    return Some(TargetWindow {
                        hwnd_raw: fg.0 as isize,
                        title,
                        exe_name: get_exe_name(pid),
                        rect: (rc.left, rc.top, rc.right, rc.bottom),
                    });
                }
            }
        }
    }
    list_visible_windows(own_pid).into_iter().next()
}

/// Silently captures a window via `PrintWindow(PW_RENDERFULLCONTENT)` without stealing focus.
pub fn capture_window_silent(hwnd: HWND) -> Option<BgraImage> {
    unsafe {
        let mut rc = RECT::default();
        GetWindowRect(hwnd, &mut rc).ok()?;
        let w = (rc.right - rc.left).clamp(0, 3840);
        let h = (rc.bottom - rc.top).clamp(0, 2160);
        if w < 16 || h < 16 {
            return None;
        }
        let hdc_screen = GetDC(None);
        if hdc_screen.is_invalid() {
            return None;
        }
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        let hbm = CreateCompatibleBitmap(hdc_screen, w, h);
        let old = SelectObject(hdc_mem, hbm.into());

        let ok = PrintWindow(hwnd, hdc_mem, PW_RENDERFULLCONTENT).as_bool()
            || PrintWindow(hwnd, hdc_mem, PRINT_WINDOW_FLAGS(0)).as_bool();

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
        let lines = if ok {
            GetDIBits(
                hdc_mem,
                hbm,
                0,
                h as u32,
                Some(pixels.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbm.into());
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(None, hdc_screen);

        if lines == 0 {
            return None;
        }
        for px in pixels.chunks_exact_mut(4) {
            px[3] = 255;
        }
        BgraImage::from_raw(w as u32, h as u32, pixels)
    }
}

/// Computes normalized frame difference ratio in `[0.0, 1.0]` over a 64×36 sample grid.
pub fn frame_diff_ratio(prev: &BgraImage, curr: &BgraImage) -> f32 {
    let a = resize_bgra(prev, 64, 36);
    let b = resize_bgra(curr, 64, 36);
    let mut changed = 0usize;
    let total = 64 * 36;
    for (pa, pb) in a.pixels.chunks_exact(4).zip(b.pixels.chunks_exact(4)) {
        let dr = (pa[2] as i32 - pb[2] as i32).abs();
        let dg = (pa[1] as i32 - pb[1] as i32).abs();
        let db = (pa[0] as i32 - pb[0] as i32).abs();
        if dr + dg + db > 36 {
            changed += 1;
        }
    }
    changed as f32 / total as f32
}

pub fn encode_jpeg_b64(img: &BgraImage, scratch_dir: &Path, max_dim: u32) -> Option<String> {
    let (tw, th) = fit_within(img.width, img.height, max_dim, max_dim);
    let scaled = if tw == img.width && th == img.height {
        img.clone()
    } else {
        resize_bgra(img, tw, th)
    };
    let tmp = scratch_dir.join("pilot_frame.jpg");
    save_jpeg(&scaled, &tmp).ok()?;
    let bytes = std::fs::read(&tmp).ok()?;
    let _ = std::fs::remove_file(&tmp);
    Some(base64_encode(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_diff_detects_identical_and_changed_frames() {
        let black = BgraImage::from_raw(8, 8, vec![0u8; 8 * 8 * 4]).unwrap();
        let white = BgraImage::from_raw(8, 8, vec![255u8; 8 * 8 * 4]).unwrap();
        assert_eq!(frame_diff_ratio(&black, &black), 0.0);
        assert!((frame_diff_ratio(&black, &white) - 1.0).abs() < 1e-4);
    }
}
