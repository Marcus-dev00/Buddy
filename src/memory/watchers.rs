//! Zero-polling Windows clipboard listener (`AddClipboardFormatListener`)
//! and pure Win32 `ReadDirectoryChangesW` screenshot folder watcher.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HGLOBAL, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_ACTION_ADDED, FILE_ACTION_MODIFIED,
    FILE_ACTION_RENAMED_NEW_NAME, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
    FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, GetClipboardData, IsClipboardFormatAvailable,
    OpenClipboard, RegisterClipboardFormatW, RemoveClipboardFormatListener,
};
use windows::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows::Win32::UI::Shell::{FOLDERID_Screenshots, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer,
    PostQuitMessage, RegisterClassW, SetTimer, TranslateMessage, HWND_MESSAGE, MSG,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLIPBOARDUPDATE, WM_TIMER, WNDCLASSW,
};
use windows_core::{w, PCWSTR};

use crate::events::{AppEvent, EventBus};
use crate::memory::db::MemoryDb;
use crate::memory::media::{
    decode_cf_dib, decode_image_bytes, decode_image_file, foreground_app_name, text_sha256,
    SelfCopyGuard,
};

const CF_DIB_FMT: u32 = 8;
const CF_UNICODETEXT_FMT: u32 = 13;
const MAX_TEXT_BYTES: usize = 512 * 1024;
const MAX_IMAGE_BYTES: usize = 24 * 1024 * 1024;
const TIMER_STOP_CHECK: usize = 1;

struct ClipCtx {
    db: Arc<MemoryDb>,
    guard: Arc<SelfCopyGuard>,
    bus: EventBus,
    stop: Arc<AtomicBool>,
    fmt_exclude: u32,
    fmt_can_history: u32,
    fmt_ignore: u32,
    fmt_png: u32,
}

static CLIP_CTX: OnceLock<ClipCtx> = OnceLock::new();

fn is_password_manager_app(app_name: &str) -> bool {
    let lower = app_name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "1password.exe"
            | "keepass.exe"
            | "keepassxc.exe"
            | "bitwarden.exe"
            | "enpass.exe"
            | "dashlane.exe"
            | "roboform.exe"
    )
}

unsafe fn read_clipboard_bytes(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let handle = GetClipboardData(format).ok()?;
        let hglobal = HGLOBAL(handle.0);
        let size = GlobalSize(hglobal);
        if size == 0 || size > MAX_IMAGE_BYTES {
            return None;
        }
        let ptr = GlobalLock(hglobal) as *const u8;
        if ptr.is_null() {
            return None;
        }
        let slice = std::slice::from_raw_parts(ptr, size);
        let out = slice.to_vec();
        let _ = GlobalUnlock(hglobal);
        Some(out)
    }
}

unsafe fn read_clipboard_unicode_text() -> Option<String> {
    unsafe {
        let handle = GetClipboardData(CF_UNICODETEXT_FMT).ok()?;
        let hglobal = HGLOBAL(handle.0);
        let size = GlobalSize(hglobal);
        if size < 2 {
            return None;
        }
        let ptr = GlobalLock(hglobal) as *const u16;
        if ptr.is_null() {
            return None;
        }
        let max_u16 = (size / 2).min(MAX_TEXT_BYTES / 2);
        let slice = std::slice::from_raw_parts(ptr, max_u16);
        let nul_pos = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        let text = String::from_utf16_lossy(&slice[..nul_pos]);
        let _ = GlobalUnlock(hglobal);
        if text.trim().is_empty() {
            None
        } else {
            Some(text)
        }
    }
}

fn process_clipboard_update(ctx: &ClipCtx) {
    let app_name = foreground_app_name();
    if is_password_manager_app(&app_name) {
        return;
    }

    let mut opened = false;
    for attempt in 0..5 {
        if unsafe { OpenClipboard(None).is_ok() } {
            opened = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(18 + attempt * 14));
    }
    if !opened {
        return;
    }

    let excluded = unsafe {
        (ctx.fmt_exclude != 0 && IsClipboardFormatAvailable(ctx.fmt_exclude).is_ok())
            || (ctx.fmt_ignore != 0 && IsClipboardFormatAvailable(ctx.fmt_ignore).is_ok())
            || (ctx.fmt_can_history != 0
                && IsClipboardFormatAvailable(ctx.fmt_can_history).is_ok()
                && read_clipboard_bytes(ctx.fmt_can_history)
                    .map(|b| b.len() >= 4 && u32::from_le_bytes([b[0], b[1], b[2], b[3]]) == 0)
                    .unwrap_or(false))
    };
    if excluded {
        unsafe {
            let _ = CloseClipboard();
        }
        return;
    }

    let text_opt = unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT_FMT).is_ok() {
            read_clipboard_unicode_text()
        } else {
            None
        }
    };
    let png_bytes = if text_opt.is_none() && ctx.fmt_png != 0 {
        unsafe {
            if IsClipboardFormatAvailable(ctx.fmt_png).is_ok() {
                read_clipboard_bytes(ctx.fmt_png)
            } else {
                None
            }
        }
    } else {
        None
    };
    let dib_bytes = if text_opt.is_none() && png_bytes.is_none() {
        unsafe {
            if IsClipboardFormatAvailable(CF_DIB_FMT).is_ok() {
                read_clipboard_bytes(CF_DIB_FMT)
            } else {
                None
            }
        }
    } else {
        None
    };

    unsafe {
        let _ = CloseClipboard();
    }

    if let Some(text) = text_opt {
        let sha = text_sha256(&text);
        if ctx.guard.is_recent_self_copy(&sha) {
            return;
        }
        if ctx
            .db
            .upsert_memory("clipboard_text", Some(&text), None, None, &sha, &app_name)
            .is_ok()
        {
            ctx.bus.send(AppEvent::MemoryUpdated);
        }
        return;
    }

    let img_opt = png_bytes
        .as_deref()
        .and_then(|b| decode_image_bytes(b, None))
        .or_else(|| dib_bytes.as_deref().and_then(decode_cf_dib));
    if let Some(img) = img_opt {
        let sha = crate::memory::media::image_bgra_sha256(&img);
        if ctx.guard.is_recent_self_copy(&sha) {
            return;
        }
        if ctx
            .db
            .save_image_memory(&img, "clipboard_image", &app_name)
            .is_ok()
        {
            ctx.bus.send(AppEvent::MemoryUpdated);
        }
    }
}

unsafe extern "system" fn clip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLIPBOARDUPDATE => {
            if let Some(ctx) = CLIP_CTX.get() {
                process_clipboard_update(ctx);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_STOP_CHECK {
                if let Some(ctx) = CLIP_CTX.get() {
                    if ctx.stop.load(Ordering::Acquire) {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_STOP_CHECK);
                            PostQuitMessage(0);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn start_clipboard_watcher(
    db: Arc<MemoryDb>,
    guard: Arc<SelfCopyGuard>,
    bus: EventBus,
    stop: Arc<AtomicBool>,
) {
    std::thread::spawn(move || unsafe {
        let _ = CLIP_CTX.set(ClipCtx {
            db,
            guard,
            bus,
            stop,
            fmt_exclude: RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
            fmt_can_history: RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
            fmt_ignore: RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")),
            fmt_png: RegisterClipboardFormatW(w!("PNG")),
        });

        let Ok(hinst) = GetModuleHandleW(None) else {
            return;
        };
        let cls = w!("BuddyV2ClipMsgClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(clip_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: cls,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            cls,
            cls,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinst.into()),
            None,
        ) else {
            return;
        };

        let _ = AddClipboardFormatListener(hwnd);
        let _ = SetTimer(Some(hwnd), TIMER_STOP_CHECK, 500, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = RemoveClipboardFormatListener(hwnd);
        let _ = DestroyWindow(hwnd);
    });
}

fn resolve_screenshots_folder() -> Option<PathBuf> {
    unsafe {
        if let Ok(pwstr) = SHGetKnownFolderPath(&FOLDERID_Screenshots, KF_FLAG_DEFAULT, None) {
            let len = (0..).take_while(|&i| *pwstr.0.add(i) != 0).count();
            let slice = std::slice::from_raw_parts(pwstr.0, len);
            let path = PathBuf::from(String::from_utf16_lossy(slice));
            CoTaskMemFree(Some(pwstr.0 as *const _));
            if path.is_dir() {
                return Some(path);
            }
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let p = PathBuf::from(home).join("Pictures").join("Screenshots");
        if p.is_dir() {
            return Some(p);
        }
    }
    None
}

pub fn start_screenshot_folder_watcher(
    db: Arc<MemoryDb>,
    bus: EventBus,
    stop: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        // Initial 7-day cleanup at startup.
        if db.cleanup_expired() > 0 {
            bus.send(AppEvent::MemoryUpdated);
        }

        let Some(watch_dir) = resolve_screenshots_folder() else {
            return;
        };
        let mut dir_w: Vec<u16> = watch_dir.to_string_lossy().encode_utf16().collect();
        dir_w.push(0);

        unsafe {
            let Ok(hdir) = CreateFileW(
                PCWSTR(dir_w.as_ptr()),
                FILE_LIST_DIRECTORY.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                None,
            ) else {
                return;
            };
            let Ok(event) = CreateEventW(None, true, false, None) else {
                let _ = CloseHandle(hdir);
                return;
            };

            let mut buf = vec![0u8; 16 * 1024];
            let seen: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));
            let mut last_cleanup = Instant::now();

            while !stop.load(Ordering::Acquire) {
                let _ = ResetEvent(event);
                let mut ov = OVERLAPPED {
                    hEvent: event,
                    ..Default::default()
                };
                let _ = ReadDirectoryChangesW(
                    hdir,
                    buf.as_mut_ptr() as *mut _,
                    buf.len() as u32,
                    false,
                    FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
                    None,
                    Some(&mut ov),
                    None,
                );

                let signaled = loop {
                    if stop.load(Ordering::Acquire) {
                        let _ = CancelIo(hdir);
                        break false;
                    }
                    if last_cleanup.elapsed() >= Duration::from_secs(4 * 3600) {
                        last_cleanup = Instant::now();
                        if db.cleanup_expired() > 0 {
                            bus.send(AppEvent::MemoryUpdated);
                        }
                    }
                    if WaitForSingleObject(event, 1000) == WAIT_OBJECT_0 {
                        break true;
                    }
                };
                if !signaled {
                    break;
                }

                let mut bytes_ret = 0u32;
                if GetOverlappedResult(hdir, &ov, &mut bytes_ret, false).is_err() || bytes_ret == 0 {
                    continue;
                }

                let mut offset = 0usize;
                while offset + std::mem::size_of::<FILE_NOTIFY_INFORMATION>() <= bytes_ret as usize {
                    let info = &*(buf.as_ptr().add(offset) as *const FILE_NOTIFY_INFORMATION);
                    let action = info.Action;
                    let name_len = (info.FileNameLength as usize) / 2;
                    let name_ptr = info.FileName.as_ptr();
                    let next_off = info.NextEntryOffset as usize;

                    if matches!(
                        action,
                        FILE_ACTION_ADDED | FILE_ACTION_MODIFIED | FILE_ACTION_RENAMED_NEW_NAME
                    ) && name_len > 0
                    {
                        let name_slice = std::slice::from_raw_parts(name_ptr, name_len);
                        let rel = String::from_utf16_lossy(name_slice);
                        let full = watch_dir.join(rel);
                        let ext = full
                            .extension()
                            .and_then(|s| s.to_str())
                            .map(|s| s.to_ascii_lowercase())
                            .unwrap_or_default();
                        if matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
                            let is_new = seen
                                .lock()
                                .map(|mut g| g.insert(full.clone()))
                                .unwrap_or(false);
                            if is_new {
                                let db_c = db.clone();
                                let bus_c = bus.clone();
                                let seen_c = seen.clone();
                                std::thread::spawn(move || {
                                    std::thread::sleep(Duration::from_millis(240));
                                    if let Some(img) = decode_image_file(&full, None) {
                                        let app_name = foreground_app_name();
                                        if db_c
                                            .save_image_memory(&img, "screenshot", &app_name)
                                            .is_ok()
                                        {
                                            bus_c.send(AppEvent::MemoryUpdated);
                                        }
                                    }
                                    std::thread::sleep(Duration::from_secs(3));
                                    if let Ok(mut g) = seen_c.lock() {
                                        g.remove(&full);
                                    }
                                });
                            }
                        }
                    }

                    if next_off == 0 {
                        break;
                    }
                    offset += next_off;
                }
            }

            let _ = CloseHandle(event);
            let _ = CloseHandle(hdir);
        }
    });
}
