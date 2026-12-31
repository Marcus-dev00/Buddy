//! Standalone high-DPI app icon extraction, running-window focus helper, and
//! one-shot startup taskbar-visibility guard (zero `explorer.exe` injection).

use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, SelectObject, BITMAP,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW, SHGetImageList,
    SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SYSICONINDEX, SHIL_EXTRALARGE, SHIL_JUMBO,
    SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumChildWindows, EnumWindows, FindWindowExW, FindWindowW, GetClassLongPtrW,
    GetClassNameW, GetIconInfo, GetWindow, GetWindowLongPtrW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, SendMessageTimeoutW, SetForegroundWindow,
    ShowWindow, GCLP_HICON, GWL_EXSTYLE, GW_OWNER, HICON, ICONINFO, ICON_BIG, ICON_SMALL2,
    SMTO_ABORTIFHUNG, SW_RESTORE, SW_SHOW, WM_GETICON, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows_core::{w, BOOL, PCWSTR, PWSTR};

use crate::memory::BgraImage;
use crate::presence::is_shell_or_desktop_class;

const ICON_TARGET_SIZE: u32 = 96;

/// One-shot startup guard: unconditionally ensures Windows native taskbars
/// (primary + secondary monitors) are visible for users upgrading from an earlier Dock build.
pub fn ensure_native_taskbars_visible() {
    unsafe {
        if let Ok(primary) = FindWindowW(w!("Shell_TrayWnd"), None) {
            if !primary.0.is_null() && !IsWindowVisible(primary).as_bool() {
                let _ = ShowWindow(primary, SW_SHOW);
            }
        }
        let mut prev: Option<HWND> = None;
        loop {
            match FindWindowExW(None, prev, w!("Shell_SecondaryTrayWnd"), None) {
                Ok(h) if !h.0.is_null() => {
                    if !IsWindowVisible(h).as_bool() {
                        let _ = ShowWindow(h, SW_SHOW);
                    }
                    prev = Some(h);
                }
                _ => break,
            }
        }
    }
}

/// Extracts an official high-DPI UWP / Store / packaged app icon via `shell:AppsFolder\<AUMID>`.
/// Caller thread MUST be initialized as COM STA (`COINIT_APARTMENTTHREADED`) for best compatibility.
pub fn extract_shell_aumid_icon(primary_id: &str) -> Option<BgraImage> {
    let id = primary_id.trim();
    if id.is_empty() || id.contains('\\') || id.contains('/') {
        return None;
    }
    let parsing = format!("shell:AppsFolder\\{id}");
    let wide: Vec<u16> = parsing.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let sz = SIZE {
            cx: ICON_TARGET_SIZE as i32,
            cy: ICON_TARGET_SIZE as i32,
        };
        let hbm = factory
            .GetImage(sz, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
            .ok()?;
        if hbm.0.is_null() {
            return None;
        }
        let out = hbitmap_to_bgra(hbm, ICON_TARGET_SIZE);
        let _ = DeleteObject(hbm.into());
        out
    }
}

/// Extracts a high-DPI icon for a local `.exe` or `.lnk` file.
pub fn extract_file_icon(path: &Path) -> Option<BgraImage> {
    let mut wide: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    wide.push(0);
    unsafe {
        let mut sfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        );
        if res != 0 {
            if let Some(img) = icon_from_image_list_index(sfi.iIcon) {
                return Some(img);
            }
        }

        let mut sfi_icon = SHFILEINFOW::default();
        let res2 = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi_icon),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res2 != 0 && !sfi_icon.hIcon.0.is_null() {
            let out = hicon_to_bgra(sfi_icon.hIcon, ICON_TARGET_SIZE);
            let _ = DestroyIcon(sfi_icon.hIcon);
            return out;
        }
    }
    None
}

/// Extracts an icon preferring file icon for Win32 apps and window icon for UWP hosts.
pub fn extract_app_icon(
    exe_or_lnk: Option<&Path>,
    hwnd_raw: Option<isize>,
    target_exe: &str,
) -> Option<BgraImage> {
    let is_uwp_host = target_exe.eq_ignore_ascii_case("applicationframehost.exe");
    if !is_uwp_host {
        if let Some(p) = exe_or_lnk {
            if let Some(img) = extract_file_icon(p) {
                return Some(img);
            }
        }
    }
    if let Some(raw) = hwnd_raw {
        if let Some(img) = extract_window_icon(HWND(raw as *mut _)) {
            return Some(img);
        }
    }
    exe_or_lnk.and_then(extract_file_icon)
}

/// Finds a matching running window by app name or notification app_id and extracts its icon.
pub fn find_running_app_icon(app_name: &str, app_id: &str, own_pid: u32) -> Option<BgraImage> {
    let win = find_matching_window(app_name, app_id, own_pid)?;
    extract_app_icon(win.exe_path.as_deref(), Some(win.hwnd), &win.target_exe)
}

/// Finds a matching running window by app name or notification app_id and focuses it.
pub fn find_and_focus_app_window(app_name: &str, app_id: &str, own_pid: u32) -> bool {
    let Some(win) = find_matching_window(app_name, app_id, own_pid) else {
        return false;
    };
    let h = HWND(win.hwnd as *mut _);
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
    true
}

struct MatchedWindow {
    hwnd: isize,
    app_name: String,
    exe_path: Option<PathBuf>,
    target_exe: String,
}

struct MatchCtx<'a> {
    own_pid: u32,
    app_low: &'a str,
    id_low: &'a str,
    active_match: Option<MatchedWindow>,
    minimized_match: Option<MatchedWindow>,
}

struct ChildCoreCtx {
    parent_pid: u32,
    child_pid: u32,
}

unsafe extern "system" fn find_core_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam.0 as *mut ChildCoreCtx) };
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid != 0 && pid != ctx.parent_pid {
        ctx.child_pid = pid;
        return BOOL(0);
    }
    BOOL(1)
}

unsafe extern "system" fn match_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam.0 as *mut MatchCtx<'_>) };
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == ctx.own_pid {
            return BOOL(1);
        }
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let is_app_win = (ex_style & WS_EX_APPWINDOW.0) != 0;
        let is_tool_win = (ex_style & WS_EX_TOOLWINDOW.0) != 0;
        if is_tool_win && !is_app_win {
            return BOOL(1);
        }
        if !is_app_win {
            let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
            if !owner.0.is_null() {
                return BOOL(1);
            }
        }
        let cls = window_class(hwnd);
        if is_shell_or_desktop_class(&cls) {
            return BOOL(1);
        }
        let title = window_title(hwnd);
        if title.trim().is_empty() {
            return BOOL(1);
        }

        let mut resolved_pid = pid;
        if cls == "ApplicationFrameWindow" {
            let mut cctx = ChildCoreCtx {
                parent_pid: pid,
                child_pid: 0,
            };
            let _ = EnumChildWindows(
                Some(hwnd),
                Some(find_core_window_proc),
                LPARAM(&mut cctx as *mut _ as isize),
            );
            if cctx.child_pid == 0 {
                return BOOL(1);
            }
            resolved_pid = cctx.child_pid;
        }

        let exe_path = process_image_path(resolved_pid);
        let target_exe = exe_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if target_exe == "buddy.exe" || target_exe == "applicationframehost.exe" {
            return BOOL(1);
        }

        let exe_stem = Path::new(&target_exe)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let w_app = exe_stem.clone();
        let hit_app = !ctx.app_low.is_empty()
            && !w_app.is_empty()
            && (w_app.contains(ctx.app_low) || ctx.app_low.contains(&w_app));
        let hit_exe = !exe_stem.is_empty()
            && (ctx.id_low.contains(&exe_stem) || ctx.app_low.contains(&exe_stem));
        let hit_title = !ctx.app_low.is_empty()
            && title.to_ascii_lowercase().contains(ctx.app_low);
        if !(hit_app || hit_exe || hit_title) {
            return BOOL(1);
        }

        let item = MatchedWindow {
            hwnd: hwnd.0 as isize,
            app_name: w_app,
            exe_path,
            target_exe,
        };
        if IsIconic(hwnd).as_bool() {
            if ctx.minimized_match.is_none() {
                ctx.minimized_match = Some(item);
            }
            BOOL(1)
        } else {
            ctx.active_match = Some(item);
            let _ = &ctx.active_match.as_ref().map(|m| &m.app_name);
            BOOL(0)
        }
    }
}

fn find_matching_window(app_name: &str, app_id: &str, own_pid: u32) -> Option<MatchedWindow> {
    let app_low = app_name.trim().to_ascii_lowercase();
    let id_low = app_id.trim().to_ascii_lowercase();
    if app_low.is_empty() && id_low.is_empty() {
        return None;
    }
    let mut ctx = MatchCtx {
        own_pid,
        app_low: &app_low,
        id_low: &id_low,
        active_match: None,
        minimized_match: None,
    };
    unsafe {
        let _ = EnumWindows(
            Some(match_window_proc),
            LPARAM(&mut ctx as *mut _ as isize),
        );
    }
    ctx.active_match.or(ctx.minimized_match)
}

fn window_class(hwnd: HWND) -> String {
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

fn window_title(hwnd: HWND) -> String {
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

fn process_image_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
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
            Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
        } else {
            None
        }
    }
}

fn icon_from_image_list_index(icon_index: i32) -> Option<BgraImage> {
    for list_id in [SHIL_JUMBO, SHIL_EXTRALARGE] {
        if let Ok(list) = unsafe { SHGetImageList::<IImageList>(list_id as i32) } {
            if let Ok(hicon) = unsafe { list.GetIcon(icon_index, ILD_TRANSPARENT.0) } {
                if !hicon.0.is_null() {
                    let out = hicon_to_bgra(hicon, ICON_TARGET_SIZE);
                    unsafe {
                        let _ = DestroyIcon(hicon);
                    }
                    if out.is_some() {
                        return out;
                    }
                }
            }
        }
    }
    None
}

/// Extracts an icon handle from a running window (`WM_GETICON` / class icon).
/// Does NOT destroy the returned handle because the target window owns it.
fn extract_window_icon(hwnd: HWND) -> Option<BgraImage> {
    unsafe {
        for kind in [ICON_BIG, ICON_SMALL2] {
            let mut result: usize = 0;
            let ok = SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(kind as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                60,
                Some(&mut result),
            );
            if ok.0 != 0 && result != 0 {
                let hicon = HICON(result as *mut _);
                if let Some(img) = hicon_to_bgra(hicon, ICON_TARGET_SIZE) {
                    return Some(img);
                }
            }
        }
        let cls_icon = GetClassLongPtrW(hwnd, GCLP_HICON);
        if cls_icon != 0 {
            return hicon_to_bgra(HICON(cls_icon as *mut _), ICON_TARGET_SIZE);
        }
    }
    None
}

fn hbitmap_to_bgra(hbm: HBITMAP, target_size: u32) -> Option<BgraImage> {
    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(
            hbm.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut _),
        ) == 0
        {
            return None;
        }
        let w = bm.bmWidth.max(0) as u32;
        let h = bm.bmHeight.max(0) as u32;
        if w == 0 || h == 0 || w > 512 || h > 512 {
            return None;
        }
        let hdc = CreateCompatibleDC(None);
        if hdc.0.is_null() {
            return None;
        }
        let prev = SelectObject(hdc, hbm.into());
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let got = GetDIBits(
            hdc,
            hbm,
            0,
            h,
            Some(pixels.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );
        SelectObject(hdc, prev);
        let _ = DeleteDC(hdc);
        if got == 0 {
            return None;
        }

        let has_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);
        if !has_alpha {
            // Check whether it's truly empty black or an opaque RGB bitmap without alpha.
            let has_rgb = pixels.chunks_exact(4).any(|px| px[0] != 0 || px[1] != 0 || px[2] != 0);
            if !has_rgb {
                return None;
            }
            for px in pixels.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }

        let (src_w, src_h, src_px) = crop_jumbo_tiny_icon(w, h, &pixels);
        if !src_px.chunks_exact(4).any(|px| px[3] > 4) {
            return None;
        }

        // Premultiply RGB for Direct2D `D2D1_ALPHA_MODE_PREMULTIPLIED` (if not already premultiplied).
        let already_premul = src_px
            .chunks_exact(4)
            .all(|px| px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
        let mut premul = src_px;
        if !already_premul {
            for px in premul.chunks_exact_mut(4) {
                let a = px[3] as u32;
                px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
                px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
                px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
            }
        }

        if src_w == target_size && src_h == target_size {
            BgraImage::from_raw(target_size, target_size, premul)
        } else {
            let resized = resize_bgra_bilinear(&premul, src_w, src_h, target_size, target_size);
            BgraImage::from_raw(target_size, target_size, resized)
        }
    }
}

fn hicon_to_bgra(hicon: HICON, target_size: u32) -> Option<BgraImage> {
    unsafe {
        let mut ii = ICONINFO::default();
        if GetIconInfo(hicon, &mut ii).is_err() {
            return None;
        }
        let hbm_color = ii.hbmColor;
        let hbm_mask = ii.hbmMask;

        let out = (|| -> Option<BgraImage> {
            if hbm_color.0.is_null() {
                return None;
            }
            let mut bm = BITMAP::default();
            if GetObjectW(
                hbm_color.into(),
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut _ as *mut _),
            ) == 0
            {
                return None;
            }
            let w = bm.bmWidth.max(0) as u32;
            let h = bm.bmHeight.max(0) as u32;
            if w == 0 || h == 0 || w > 512 || h > 512 {
                return None;
            }

            let hdc = CreateCompatibleDC(None);
            if hdc.0.is_null() {
                return None;
            }
            let prev = SelectObject(hdc, hbm_color.into());

            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            let got = GetDIBits(
                hdc,
                hbm_color,
                0,
                h,
                Some(pixels.as_mut_ptr() as *mut _),
                &mut bi,
                DIB_RGB_COLORS,
            );
            SelectObject(hdc, prev);

            if got == 0 {
                let _ = DeleteDC(hdc);
                return None;
            }

            // Fix legacy icons whose alpha channel is all-zero using hbmMask.
            let has_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);
            if !has_alpha && !hbm_mask.0.is_null() {
                let mut mask_px = vec![0u8; (w * h * 4) as usize];
                let prev_m = SelectObject(hdc, hbm_mask.into());
                let mgot = GetDIBits(
                    hdc,
                    hbm_mask,
                    0,
                    h,
                    Some(mask_px.as_mut_ptr() as *mut _),
                    &mut bi,
                    DIB_RGB_COLORS,
                );
                SelectObject(hdc, prev_m);
                if mgot != 0 {
                    for (px, m) in pixels.chunks_exact_mut(4).zip(mask_px.chunks_exact(4)) {
                        px[3] = if m[0] < 128 { 255 } else { 0 };
                    }
                } else {
                    for px in pixels.chunks_exact_mut(4) {
                        px[3] = 255;
                    }
                }
            }
            let _ = DeleteDC(hdc);

            let (src_w, src_h, src_px) = crop_jumbo_tiny_icon(w, h, &pixels);
            if !src_px.chunks_exact(4).any(|px| px[3] > 4) {
                return None;
            }

            let mut premul = src_px;
            for px in premul.chunks_exact_mut(4) {
                let a = px[3] as u32;
                px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
                px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
                px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
            }

            if src_w == target_size && src_h == target_size {
                BgraImage::from_raw(target_size, target_size, premul)
            } else {
                let resized = resize_bgra_bilinear(&premul, src_w, src_h, target_size, target_size);
                BgraImage::from_raw(target_size, target_size, resized)
            }
        })();

        if !hbm_color.0.is_null() {
            let _ = DeleteObject(hbm_color.into());
        }
        if !hbm_mask.0.is_null() {
            let _ = DeleteObject(hbm_mask.into());
        }
        out
    }
}

fn crop_jumbo_tiny_icon(w: u32, h: u32, px: &[u8]) -> (u32, u32, Vec<u8>) {
    if w < 128 || h < 128 {
        return (w, h, px.to_vec());
    }
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;
    for y in 0..h {
        let row = (y * w * 4) as usize;
        for x in 0..w {
            if px[row + (x * 4 + 3) as usize] > 8 {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !found {
        return (w, h, px.to_vec());
    }
    let bw = max_x - min_x + 1;
    let bh = max_y - min_y + 1;
    if bw <= (w * 45 / 100) && bh <= (h * 45 / 100) {
        let side = bw.max(bh).min(w.min(h));
        let cx = min_x + bw / 2;
        let cy = min_y + bh / 2;
        let x0 = cx.saturating_sub(side / 2).min(w - side);
        let y0 = cy.saturating_sub(side / 2).min(h - side);
        let mut out = vec![0u8; (side * side * 4) as usize];
        for y in 0..side {
            let src_off = (((y0 + y) * w + x0) * 4) as usize;
            let dst_off = ((y * side) * 4) as usize;
            let len = (side * 4) as usize;
            out[dst_off..dst_off + len].copy_from_slice(&px[src_off..src_off + len]);
        }
        (side, side, out)
    } else {
        (w, h, px.to_vec())
    }
}

fn resize_bgra_bilinear(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return dst;
    }
    let sx_ratio = (sw as f32) / (dw as f32);
    let sy_ratio = (sh as f32) / (dh as f32);
    for dy in 0..dh {
        let gy = ((dy as f32 + 0.5) * sy_ratio - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = gy.floor() as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = gy - y0 as f32;
        for dx in 0..dw {
            let gx = ((dx as f32 + 0.5) * sx_ratio - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = gx.floor() as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = gx - x0 as f32;

            let i00 = ((y0 * sw + x0) * 4) as usize;
            let i10 = ((y0 * sw + x1) * 4) as usize;
            let i01 = ((y1 * sw + x0) * 4) as usize;
            let i11 = ((y1 * sw + x1) * 4) as usize;
            let di = ((dy * dw + dx) * 4) as usize;
            for c in 0..4 {
                let top = src[i00 + c] as f32 * (1.0 - fx) + src[i10 + c] as f32 * fx;
                let bot = src[i01 + c] as f32 * (1.0 - fx) + src[i11 + c] as f32 * fx;
                dst[di + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}
