//! Explorer Spacebar QuickLook previewer.
//!
//! - Global `WH_KEYBOARD_LL` hook (<0.2ms, zero COM) intercepts Spacebar ONLY when
//!   File Explorer's item view has focus without an active text caret (never breaking
//!   rename, address bar, or search typing).
//! - Renders images and text/code natively in Direct2D/DirectWrite, and isolates
//!   PDF/Office/Shell previews via `IPreviewHandler` (`CLSCTX_LOCAL_SERVER` first).

use chrono::{DateTime, Local};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBitmapInterpolationMode, CompositionColorBrush, CompositionDrawingSurface,
    CompositionStretch, ContainerVisual,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::System::Com::{
    CLSIDFromString, CoCreateInstance, CoTaskMemFree, IServiceProvider, CLSCTX_ALL,
    CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, STGM_READ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_SHIFT,
    VK_SPACE,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithFile, IInitializeWithStream};
use windows::Win32::UI::Shell::{
    AssocQueryStringW, IFolderView, IPreviewHandler, IShellBrowser, IShellItemArray,
    IShellWindows, IWebBrowserApp, SHCreateStreamOnFileEx, ShellWindows, ASSOCF_NONE,
    ASSOCSTR_SHELLEXTENSION, SID_STopLevelBrowser, SIGDN_FILESYSPATH, SVGIO_SELECTION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GetClassNameW, GetClientRect, GetForegroundWindow, GetGUIThreadInfo,
    GetMessageW, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindowVisible, LoadCursorW,
    PostQuitMessage, RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage, UnhookWindowsHookEx,
    CS_HREDRAW, CS_VREDRAW, GUITHREADINFO, GWLP_USERDATA, HHOOK, IDC_ARROW, KBDLLHOOKSTRUCT, MSG,
    SW_SHOW, SW_SHOWNORMAL, SWP_NOZORDER, WH_KEYBOARD_LL, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_MOUSEWHEEL, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN,
    WS_EX_NOREDIRECTIONBITMAP, WS_MINIMIZEBOX, WS_SYSMENU, WS_VISIBLE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows_core::{w, Interface, PCWSTR, PWSTR};
use windows_numerics::Vector2;

use crate::config::{Lang, Rgba, Theme};
use crate::events::{AppEvent, EventBus};
use crate::i18n;
use crate::memory::media::{
    decode_image_file, write_image_to_clipboard, write_text_to_clipboard, BgraImage, SelfCopyGuard,
};
use crate::memory::ocr;
use crate::osd::OsdKind;
use crate::presence::{primary_monitor_metrics, RectF};
use crate::render::device::{to_winrt_color, RenderDevice};
use crate::tools::pin;
use crate::ui::{Action, HitRegion, Painter, TextAlign};

const WIN_W_DIP: f32 = 760.0;
const WIN_H_DIP: f32 = 560.0;
const HEADER_H_DIP: f32 = 44.0;
const QL_CLASS: PCWSTR = w!("BuddyV2QuickLookWindowClass");
const HOST_CLASS: PCWSTR = w!("BuddyV2QuickLookHostClass");
const TIMER_HOOK_STOP: usize = 1;
const PREVIEW_HANDLER_GUID: PCWSTR = w!("{8895b1c6-b41f-4c1c-a562-0d564250836f}");

struct HookCtx {
    bus: EventBus,
    enabled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

static HOOK_CTX: OnceLock<HookCtx> = OnceLock::new();

pub struct QuickLookHook {
    enabled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl QuickLookHook {
    pub fn start(bus: EventBus, enabled: bool) -> Self {
        let en = Arc::new(AtomicBool::new(enabled));
        let stop = Arc::new(AtomicBool::new(false));
        let _ = HOOK_CTX.set(HookCtx {
            bus,
            enabled: en.clone(),
            stop: stop.clone(),
        });
        std::thread::spawn(|| unsafe {
            let Ok(hinst) = GetModuleHandleW(None) else {
                return;
            };
            let Ok(hook): windows_core::Result<HHOOK> =
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), Some(hinst.into()), 0)
            else {
                return;
            };
            let _ = SetTimer(None, TIMER_HOOK_STOP, 500, None);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_TIMER {
                    if let Some(ctx) = HOOK_CTX.get() {
                        if ctx.stop.load(Ordering::Acquire) {
                            PostQuitMessage(0);
                        }
                    }
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = UnhookWindowsHookEx(hook);
        });
        Self { enabled: en, stop }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
    }
}

impl Drop for QuickLookHook {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn get_win_class(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 96];
        let len = GetClassNameW(hwnd, &mut buf);
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        if let Some(ctx) = HOOK_CTX.get() {
            if ctx.enabled.load(Ordering::Relaxed) {
                let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
                let injected = (kb.flags.0 & 0x10) != 0; // LLKHF_INJECTED
                if !injected && kb.vkCode == VK_SPACE.0 as u32 {
                    let mod_down = unsafe {
                        ((GetAsyncKeyState(VK_CONTROL.0 as i32) as u16)
                            | (GetAsyncKeyState(VK_MENU.0 as i32) as u16)
                            | (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16)
                            | (GetAsyncKeyState(VK_LWIN.0 as i32) as u16)
                            | (GetAsyncKeyState(VK_RWIN.0 as i32) as u16))
                            & 0x8000
                            != 0
                    };
                    if !mod_down {
                        let fg = unsafe { GetForegroundWindow() };
                        if !fg.0.is_null() {
                            let cls = get_win_class(fg);
                            if cls == "BuddyV2QuickLookWindowClass" {
                                ctx.bus.send(AppEvent::QuickLookToggle);
                                return LRESULT(1);
                            }
                            if cls == "CabinetWClass" || cls == "ExploreWClass" {
                                let tid = unsafe { GetWindowThreadProcessId(fg, None) };
                                let mut gui = GUITHREADINFO {
                                    cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                                    ..Default::default()
                                };
                                if unsafe { GetGUIThreadInfo(tid, &mut gui) }.is_ok()
                                    && gui.hwndCaret.0.is_null()
                                {
                                    let focus_cls = get_win_class(gui.hwndFocus);
                                    if focus_cls == "DirectUIHWND" || focus_cls == "SysListView32" {
                                        ctx.bus.send(AppEvent::QuickLookTrigger(fg.0 as isize));
                                        return LRESULT(1);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Resolves the first selected file/folder path in the given Explorer window (Win11 tab-aware).
pub fn query_explorer_selected_path(explorer_hwnd: HWND) -> Option<PathBuf> {
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
        let count = windows.Count().ok()?;
        for i in 0..count {
            let idx = VARIANT::from(i);
            let Ok(disp) = windows.Item(&idx) else {
                continue;
            };
            let Ok(wb) = disp.cast::<IWebBrowserApp>() else {
                continue;
            };
            let Ok(shwnd) = wb.HWND() else {
                continue;
            };
            if shwnd.0 != explorer_hwnd.0 as isize {
                continue;
            }
            let Ok(sp) = wb.cast::<IServiceProvider>() else {
                continue;
            };
            let Ok(browser) = sp.QueryService::<IShellBrowser>(&SID_STopLevelBrowser) else {
                continue;
            };
            let Ok(shell_view) = browser.QueryActiveShellView() else {
                continue;
            };
            // On Win11 tabbed Explorer, multiple tabs share the same top-level HWND; pick the visible view.
            if let Ok(view_hwnd) = shell_view.GetWindow() {
                if !IsWindowVisible(view_hwnd).as_bool() {
                    continue;
                }
            }
            let Ok(folder_view) = shell_view.cast::<IFolderView>() else {
                continue;
            };
            let Ok(items) = folder_view.Items::<IShellItemArray>(SVGIO_SELECTION) else {
                continue;
            };
            let sel_count = items.GetCount().unwrap_or(0);
            if sel_count == 0 {
                return None;
            }
            let item = items.GetItemAt(0).ok()?;
            let pwstr: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let len = (0..).take_while(|&k| *pwstr.0.add(k) != 0).count();
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(pwstr.0, len));
            CoTaskMemFree(Some(pwstr.0 as *const _));
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
    }
    None
}

enum PreviewContent {
    Image,
    Text,
    Handler {
        handler: IPreviewHandler,
        host_hwnd: HWND,
    },
    Info {
        is_dir: bool,
        detail: String,
    },
}

fn is_image_ext(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "gif" | "ico" | "tif" | "tiff"
    )
}

fn is_text_ext(ext: &str, file_name_lower: &str) -> bool {
    matches!(
        ext,
        "txt"
            | "md"
            | "rs"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "json"
            | "toml"
            | "yaml"
            | "yml"
            | "xml"
            | "html"
            | "css"
            | "py"
            | "go"
            | "c"
            | "cpp"
            | "h"
            | "hpp"
            | "java"
            | "cs"
            | "ps1"
            | "sh"
            | "bat"
            | "ini"
            | "cfg"
            | "log"
            | "csv"
            | "sql"
    ) || matches!(
        file_name_lower,
        ".env" | ".gitignore" | "dockerfile" | "makefile" | "cargo.lock"
    )
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn try_create_preview_handler(
    parent_hwnd: HWND,
    path: &Path,
    child_rect: RECT,
) -> Option<(IPreviewHandler, HWND)> {
    let ext = path.extension()?.to_str()?;
    let mut ext_w: Vec<u16> = format!(".{ext}").encode_utf16().collect();
    ext_w.push(0);

    unsafe {
        let mut buf_len = 0u32;
        let _ = AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_SHELLEXTENSION,
            PCWSTR(ext_w.as_ptr()),
            PREVIEW_HANDLER_GUID,
            None,
            &mut buf_len,
        );
        if buf_len == 0 || buf_len > 256 {
            return None;
        }
        let mut buf = vec![0u16; buf_len as usize];
        let hr = AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_SHELLEXTENSION,
            PCWSTR(ext_w.as_ptr()),
            PREVIEW_HANDLER_GUID,
            Some(PWSTR(buf.as_mut_ptr())),
            &mut buf_len,
        );
        if hr.is_err() {
            return None;
        }
        let clsid = CLSIDFromString(PCWSTR(buf.as_ptr())).ok()?;
        let handler: IPreviewHandler = CoCreateInstance(
            &clsid,
            None,
            CLSCTX_LOCAL_SERVER | CLSCTX_INPROC_SERVER,
        )
        .ok()?;

        let mut path_w: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
        path_w.push(0);

        let mut initialized = false;
        if let Ok(init_file) = handler.cast::<IInitializeWithFile>() {
            initialized = init_file.Initialize(PCWSTR(path_w.as_ptr()), STGM_READ.0).is_ok();
        }
        if !initialized {
            if let Ok(init_stream) = handler.cast::<IInitializeWithStream>() {
                if let Ok(stream) =
                    SHCreateStreamOnFileEx(PCWSTR(path_w.as_ptr()), STGM_READ.0, 0, false, None)
                {
                    initialized = init_stream.Initialize(&stream, STGM_READ.0).is_ok();
                }
            }
        }
        if !initialized {
            return None;
        }

        let hinst = GetModuleHandleW(None).ok()?;
        unsafe extern "system" fn host_wnd_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        let wc = WNDCLASSW {
            lpfnWndProc: Some(host_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: HOST_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let host_hwnd = CreateWindowExW(
            Default::default(),
            HOST_CLASS,
            w!(""),
            WS_CHILD | WS_VISIBLE,
            child_rect.left,
            child_rect.top,
            (child_rect.right - child_rect.left).max(1),
            (child_rect.bottom - child_rect.top).max(1),
            Some(parent_hwnd),
            None,
            Some(hinst.into()),
            None,
        )
        .ok()?;

        let local_rc = RECT {
            left: 0,
            top: 0,
            right: (child_rect.right - child_rect.left).max(1),
            bottom: (child_rect.bottom - child_rect.top).max(1),
        };
        if handler.SetWindow(host_hwnd, &local_rc).is_err() || handler.DoPreview().is_err() {
            let _ = handler.Unload();
            let _ = DestroyWindow(host_hwnd);
            return None;
        }
        Some((handler, host_hwnd))
    }
}

struct QuickLookCtx {
    bus: EventBus,
    guard: Arc<SelfCopyGuard>,
    device: RenderDevice,
    surface: CompositionDrawingSurface,
    path: PathBuf,
    file_name: String,
    meta_label: String,
    lang: Lang,
    theme: Theme,
    scale: f32,
    hits: Vec<HitRegion>,
    scroll_y: f32,
    content_kind_is_image: bool,
    is_inline_text: bool,
    image_ref: Option<BgraImage>,
    text_ref: Option<String>,
    is_dir: bool,
    info_detail: String,
    has_handler: bool,
}

impl QuickLookCtx {
    fn redraw(&mut self) {
        let s = i18n::strings(self.lang);
        let dpi = self.scale * 96.0;
        let theme = self.theme;
        let mut hits = Vec::new();

        let _ = self.device.draw_surface(&self.surface, dpi, |dc, _dw| {
            let mut p = Painter::new(dc, &self.device, self.scale, None);

            p.fill_round_rect(
                RectF::new(0.0, 0.0, WIN_W_DIP, HEADER_H_DIP),
                0.0,
                Rgba::rgba8(20, 23, 30, 1.0),
            );
            p.line(
                0.0,
                HEADER_H_DIP,
                WIN_W_DIP,
                HEADER_H_DIP,
                1.0,
                Rgba::rgba8(255, 255, 255, 0.08),
            );

            let btn_area_w = if self.content_kind_is_image {
                246.0
            } else if self.is_inline_text {
                72.0
            } else {
                132.0
            };
            p.text(
                RectF::new(16.0, 4.0, WIN_W_DIP - btn_area_w - 28.0, 20.0),
                &self.file_name,
                13.5,
                650,
                theme.text_primary,
                TextAlign::Left,
            );
            p.text(
                RectF::new(16.0, 23.0, WIN_W_DIP - btn_area_w - 28.0, 16.0),
                &self.meta_label,
                10.5,
                450,
                theme.text_muted,
                TextAlign::Left,
            );

            let bx = WIN_W_DIP - 14.0;
            let copy_r = if self.is_inline_text {
                RectF::new(bx - 56.0, 10.0, 56.0, 24.0)
            } else {
                let open_r = RectF::new(bx - 56.0, 10.0, 56.0, 24.0);
                p.pill_button(
                    open_r,
                    s.quicklook_open,
                    theme.accent_soft,
                    theme.accent,
                    Some(theme.accent.with_alpha(0.45)),
                    Action::OpenDataFolder,
                );
                RectF::new(open_r.x - 60.0, 10.0, 54.0, 24.0)
            };
            p.pill_button(
                copy_r,
                s.quicklook_copy,
                theme.card,
                theme.text_primary,
                Some(theme.border),
                Action::MemoryCopy(0),
            );
            if self.content_kind_is_image {
                let ocr_r = RectF::new(copy_r.x - 56.0, 10.0, 50.0, 24.0);
                p.pill_button(
                    ocr_r,
                    s.quicklook_ocr,
                    theme.card,
                    theme.text_primary,
                    Some(theme.border),
                    Action::MemoryOcr(0),
                );
                let pin_r = RectF::new(ocr_r.x - 56.0, 10.0, 50.0, 24.0);
                p.pill_button(
                    pin_r,
                    s.quicklook_pin,
                    theme.card,
                    theme.text_primary,
                    Some(theme.border),
                    Action::MemoryPin(0),
                );
            }

            let body = RectF::new(
                14.0,
                HEADER_H_DIP + 12.0,
                WIN_W_DIP - 28.0,
                WIN_H_DIP - HEADER_H_DIP - 26.0,
            );
            if let Some(img) = &self.image_ref {
                let scale_fit = (body.w / img.width as f32)
                    .min(body.h / img.height as f32)
                    .min(2.0);
                let dw_img = img.width as f32 * scale_fit;
                let dh_img = img.height as f32 * scale_fit;
                let dst = RectF::new(
                    body.x + (body.w - dw_img) * 0.5,
                    body.y + (body.h - dh_img) * 0.5,
                    dw_img,
                    dh_img,
                );
                p.draw_bgra_bitmap(dst, img.width, img.height, &img.pixels);
            } else if let Some(txt) = &self.text_ref {
                p.push_clip(body);
                if self.is_inline_text {
                    p.text_wrap_top(
                        RectF::new(
                            body.x + 4.0,
                            body.y - self.scroll_y,
                            body.w - 8.0,
                            body.h + self.scroll_y + 8000.0,
                        ),
                        txt,
                        13.0,
                        450,
                        theme.text_primary,
                        TextAlign::Left,
                    );
                } else {
                    p.text_mono(
                        RectF::new(
                            body.x,
                            body.y - self.scroll_y,
                            body.w,
                            body.h + self.scroll_y + 4000.0,
                        ),
                        txt,
                        12.0,
                        theme.text_primary,
                    );
                }
                p.pop_clip();
            } else if !self.has_handler {
                p.fill_round_rect(body, 16.0, theme.card);
                p.stroke_round_rect(body, 16.0, 1.0, theme.border);
                let icon = if self.is_dir { "📁" } else { "📄" };
                p.text(
                    RectF::new(body.x, body.y + body.h * 0.25, body.w, 48.0),
                    icon,
                    36.0,
                    500,
                    theme.text_primary,
                    TextAlign::Center,
                );
                p.text(
                    RectF::new(body.x + 28.0, body.y + body.h * 0.42, body.w - 56.0, 32.0),
                    &self.file_name,
                    16.0,
                    650,
                    theme.text_primary,
                    TextAlign::Center,
                );
                p.text_wrap(
                    RectF::new(body.x + 36.0, body.y + body.h * 0.52, body.w - 72.0, 44.0),
                    &self.path.to_string_lossy(),
                    11.5,
                    450,
                    theme.text_muted,
                    TextAlign::Center,
                );
                p.text(
                    RectF::new(body.x + 28.0, body.y + body.h * 0.64, body.w - 56.0, 24.0),
                    &self.info_detail,
                    12.0,
                    500,
                    theme.text_secondary,
                    TextAlign::Center,
                );
                p.text(
                    RectF::new(body.x + 28.0, body.y + body.h - 40.0, body.w - 56.0, 20.0),
                    s.quicklook_hint,
                    10.5,
                    450,
                    theme.text_muted,
                    TextAlign::Center,
                );
            }

            let (recorded, _) = p.take_hits();
            hits = recorded;
        });

        self.hits = hits;
    }
}

pub struct QuickLookWindow {
    hwnd: HWND,
    pub path: PathBuf,
    _target: DesktopWindowTarget,
    _root: ContainerVisual,
    _bg_brush: CompositionColorBrush,
    content: PreviewContent,
    _ctx: Box<QuickLookCtx>,
}

impl QuickLookWindow {
    pub fn open(
        device: &RenderDevice,
        bus: EventBus,
        guard: Arc<SelfCopyGuard>,
        path: PathBuf,
        lang: Lang,
        theme: &Theme,
    ) -> windows_core::Result<Self> {
        let s = i18n::strings(lang);
        let m = primary_monitor_metrics();
        let scale = m.scale();
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let ex_style = WS_EX_NOREDIRECTIONBITMAP;

        let mut wr = RECT {
            left: 0,
            top: 0,
            right: (WIN_W_DIP * scale).round() as i32,
            bottom: (WIN_H_DIP * scale).round() as i32,
        };
        let _ = unsafe { AdjustWindowRectExForDpi(&mut wr, style, false, ex_style, m.dpi) };
        let outer_w = wr.right - wr.left;
        let outer_h = wr.bottom - wr.top;
        let x = m.work_x + ((m.work_w - outer_w) / 2).max(0);
        let y = m.work_y + ((m.work_h - outer_h) / 2).max(0);

        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("QuickLook")
            .to_string();

        let hwnd = unsafe {
            let hinst = GetModuleHandleW(None)?;
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(quicklook_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: QL_CLASS,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
            let mut title_w: Vec<u16> = file_name.encode_utf16().collect();
            title_w.push(0);
            CreateWindowExW(
                ex_style,
                QL_CLASS,
                PCWSTR(title_w.as_ptr()),
                style,
                x,
                y,
                outer_w,
                outer_h,
                None,
                None,
                Some(hinst.into()),
                None,
            )?
        };

        unsafe {
            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }

        let actual_dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
        let actual_scale = actual_dpi as f32 / 96.0;
        if actual_dpi != m.dpi {
            let mut rwr = RECT {
                left: 0,
                top: 0,
                right: (WIN_W_DIP * actual_scale).round() as i32,
                bottom: (WIN_H_DIP * actual_scale).round() as i32,
            };
            let _ =
                unsafe { AdjustWindowRectExForDpi(&mut rwr, style, false, ex_style, actual_dpi) };
            let rw = rwr.right - rwr.left;
            let rh = rwr.bottom - rwr.top;
            let rx = m.work_x + ((m.work_w - rw) / 2).max(0);
            let ry = m.work_y + ((m.work_h - rh) / 2).max(0);
            let _ = unsafe { SetWindowPos(hwnd, None, rx, ry, rw, rh, SWP_NOZORDER) };
        }

        let mut cr = RECT::default();
        let _ = unsafe { GetClientRect(hwnd, &mut cr) };
        let surf_w = (cr.right - cr.left).max(1) as f32;
        let surf_h = (cr.bottom - cr.top).max(1) as f32;

        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        let fname_lower = file_name.to_lowercase();

        let meta_info = std::fs::metadata(&path).ok();
        let modified_str = meta_info
            .as_ref()
            .and_then(|m| m.modified().ok())
            .map(|t| {
                let dt: DateTime<Local> = t.into();
                dt.format("%Y-%m-%d %H:%M").to_string()
            })
            .unwrap_or_default();

        let (content, meta_label, img_clone, txt_clone) = if path.is_dir() {
            let count = std::fs::read_dir(&path)
                .map(|rd| rd.take(9999).count())
                .unwrap_or(0);
            let detail = format!("{} · {} {} · {}", s.quicklook_folder, count, s.quicklook_items, modified_str);
            (
                PreviewContent::Info {
                    is_dir: true,
                    detail: detail.clone(),
                },
                detail,
                None,
                None,
            )
        } else if is_image_ext(&ext) {
            if let Some(img) = decode_image_file(&path, Some(1600)) {
                let size_s = meta_info.as_ref().map(|m| format_bytes(m.len())).unwrap_or_default();
                let label = format!("{}×{} px · {}", img.width, img.height, size_s);
                (PreviewContent::Image, label, Some(img), None)
            } else {
                let detail = s.quicklook_preview_unavailable.to_string();
                (
                    PreviewContent::Info {
                        is_dir: false,
                        detail: detail.clone(),
                    },
                    detail,
                    None,
                    None,
                )
            }
        } else if is_text_ext(&ext, &fname_lower) {
            let size_u64 = meta_info.as_ref().map(|m| m.len()).unwrap_or(0);
            let text = std::fs::read(&path)
                .ok()
                .map(|b| {
                    let slice = if b.len() > 256 * 1024 { &b[..256 * 1024] } else { &b[..] };
                    String::from_utf8_lossy(slice).into_owned()
                })
                .unwrap_or_default();
            let label = format!("{} · {}", format_bytes(size_u64), modified_str);
            (PreviewContent::Text, label, None, Some(text))
        } else {
            let header_px = (HEADER_H_DIP * actual_scale).round() as i32;
            let child_rc = RECT {
                left: 0,
                top: header_px,
                right: surf_w as i32,
                bottom: surf_h as i32,
            };
            let size_s = meta_info.as_ref().map(|m| format_bytes(m.len())).unwrap_or_default();
            let label = format!("{} · {}", size_s, modified_str);
            if let Some((handler, host_hwnd)) = try_create_preview_handler(hwnd, &path, child_rc) {
                (
                    PreviewContent::Handler { handler, host_hwnd },
                    label,
                    None,
                    None,
                )
            } else {
                (
                    PreviewContent::Info {
                        is_dir: false,
                        detail: format!("{} · {}", s.quicklook_preview_unavailable, label),
                    },
                    label,
                    None,
                    None,
                )
            }
        };

        let c = &device.compositor;
        let interop: ICompositorDesktopInterop = c.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };
        let root = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        target.SetRoot(&root)?;

        let bg_brush = c.CreateColorBrush()?;
        bg_brush.SetColor(to_winrt_color(Rgba::rgba8(14, 16, 22, 1.0)))?;
        let bg_vis = c.CreateSpriteVisual()?;
        bg_vis.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        bg_vis.SetBrush(&bg_brush)?;

        let surface = device.create_surface(surf_w, surf_h)?;
        let content_brush = c.CreateSurfaceBrushWithSurface(&surface)?;
        content_brush.SetStretch(CompositionStretch::None)?;
        content_brush.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::Linear)?;
        let content_vis = c.CreateSpriteVisual()?;
        content_vis.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        content_vis.SetBrush(&content_brush)?;

        let kids = root.Children()?;
        kids.InsertAtTop(&bg_vis)?;
        kids.InsertAtTop(&content_vis)?;

        let is_img = matches!(content, PreviewContent::Image);
        let (is_dir, info_detail, has_handler) = match &content {
            PreviewContent::Info { is_dir, detail } => (*is_dir, detail.clone(), false),
            PreviewContent::Handler { .. } => (false, String::new(), true),
            _ => (false, String::new(), false),
        };
        let mut ctx = Box::new(QuickLookCtx {
            bus,
            guard,
            device: device.clone(),
            surface,
            path: path.clone(),
            file_name,
            meta_label,
            lang,
            theme: *theme,
            scale: actual_scale,
            hits: Vec::new(),
            scroll_y: 0.0,
            content_kind_is_image: is_img,
            is_inline_text: false,
            image_ref: img_clone,
            text_ref: txt_clone,
            is_dir,
            info_detail,
            has_handler,
        });
        ctx.redraw();
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *ctx as *mut QuickLookCtx as isize);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
        }

        Ok(Self {
            hwnd,
            path,
            _target: target,
            _root: root,
            _bg_brush: bg_brush,
            content,
            _ctx: ctx,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_text(
        device: &RenderDevice,
        bus: EventBus,
        guard: Arc<SelfCopyGuard>,
        title: String,
        meta: String,
        text: String,
        lang: Lang,
        theme: &Theme,
    ) -> windows_core::Result<Self> {
        let m = primary_monitor_metrics();
        let scale = m.scale();
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let ex_style = WS_EX_NOREDIRECTIONBITMAP;

        let mut wr = RECT {
            left: 0,
            top: 0,
            right: (WIN_W_DIP * scale).round() as i32,
            bottom: (WIN_H_DIP * scale).round() as i32,
        };
        let _ = unsafe { AdjustWindowRectExForDpi(&mut wr, style, false, ex_style, m.dpi) };
        let outer_w = wr.right - wr.left;
        let outer_h = wr.bottom - wr.top;
        let x = m.work_x + ((m.work_w - outer_w) / 2).max(0);
        let y = m.work_y + ((m.work_h - outer_h) / 2).max(0);

        let hwnd = unsafe {
            let hinst = GetModuleHandleW(None)?;
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(quicklook_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: QL_CLASS,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
            let mut title_w: Vec<u16> = title.encode_utf16().collect();
            title_w.push(0);
            CreateWindowExW(
                ex_style,
                QL_CLASS,
                PCWSTR(title_w.as_ptr()),
                style,
                x,
                y,
                outer_w,
                outer_h,
                None,
                None,
                Some(hinst.into()),
                None,
            )?
        };

        unsafe {
            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }

        let actual_dpi = unsafe { GetDpiForWindow(hwnd).max(96) };
        let actual_scale = actual_dpi as f32 / 96.0;
        if actual_dpi != m.dpi {
            let mut rwr = RECT {
                left: 0,
                top: 0,
                right: (WIN_W_DIP * actual_scale).round() as i32,
                bottom: (WIN_H_DIP * actual_scale).round() as i32,
            };
            let _ =
                unsafe { AdjustWindowRectExForDpi(&mut rwr, style, false, ex_style, actual_dpi) };
            let rw = rwr.right - rwr.left;
            let rh = rwr.bottom - rwr.top;
            let rx = m.work_x + ((m.work_w - rw) / 2).max(0);
            let ry = m.work_y + ((m.work_h - rh) / 2).max(0);
            let _ = unsafe { SetWindowPos(hwnd, None, rx, ry, rw, rh, SWP_NOZORDER) };
        }

        let mut cr = RECT::default();
        let _ = unsafe { GetClientRect(hwnd, &mut cr) };
        let surf_w = (cr.right - cr.left).max(1) as f32;
        let surf_h = (cr.bottom - cr.top).max(1) as f32;

        let c = &device.compositor;
        let interop: ICompositorDesktopInterop = c.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };
        let root = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        target.SetRoot(&root)?;

        let bg_brush = c.CreateColorBrush()?;
        bg_brush.SetColor(to_winrt_color(Rgba::rgba8(14, 16, 22, 1.0)))?;
        let bg_vis = c.CreateSpriteVisual()?;
        bg_vis.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        bg_vis.SetBrush(&bg_brush)?;

        let surface = device.create_surface(surf_w, surf_h)?;
        let content_brush = c.CreateSurfaceBrushWithSurface(&surface)?;
        content_brush.SetStretch(CompositionStretch::None)?;
        content_brush.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::Linear)?;
        let content_vis = c.CreateSpriteVisual()?;
        content_vis.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        content_vis.SetBrush(&content_brush)?;

        let kids = root.Children()?;
        kids.InsertAtTop(&bg_vis)?;
        kids.InsertAtTop(&content_vis)?;

        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut ctx = Box::new(QuickLookCtx {
            bus,
            guard,
            device: device.clone(),
            surface,
            path: PathBuf::new(),
            file_name: title,
            meta_label: meta,
            lang,
            theme: *theme,
            scale: actual_scale,
            hits: Vec::new(),
            scroll_y: 0.0,
            content_kind_is_image: false,
            is_inline_text: true,
            image_ref: None,
            text_ref: Some(normalized),
            is_dir: false,
            info_detail: String::new(),
            has_handler: false,
        });
        ctx.redraw();
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *ctx as *mut QuickLookCtx as isize);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
        }

        Ok(Self {
            hwnd,
            path: PathBuf::new(),
            _target: target,
            _root: root,
            _bg_brush: bg_brush,
            content: PreviewContent::Text,
            _ctx: ctx,
        })
    }
}

impl Drop for QuickLookWindow {
    fn drop(&mut self) {
        if let PreviewContent::Handler { handler, host_hwnd } = &self.content {
            unsafe {
                let _ = handler.Unload();
                let _ = DestroyWindow(*host_hwnd);
            }
        }
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn quicklook_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut QuickLookCtx;
    if !ptr.is_null() {
        let ctx = unsafe { &mut *ptr };
        match msg {
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / ctx.scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / ctx.scale;
                let action = ctx
                    .hits
                    .iter()
                    .rev()
                    .find(|h| h.rect.contains(x, y))
                    .map(|h| h.action);
                if let Some(act) = action {
                    let s = i18n::strings(ctx.lang);
                    match act {
                        Action::OpenDataFolder => {
                            if !ctx.path.as_os_str().is_empty() {
                                let mut w: Vec<u16> =
                                    ctx.path.to_string_lossy().encode_utf16().collect();
                                w.push(0);
                                unsafe {
                                    let _ = ShellExecuteW(
                                        Some(hwnd),
                                        w!("open"),
                                        PCWSTR(w.as_ptr()),
                                        None,
                                        None,
                                        SW_SHOWNORMAL,
                                    );
                                }
                            }
                            ctx.bus.send(AppEvent::QuickLookClosed);
                        }
                        Action::MemoryCopy(_) => {
                            if let Some(img) = &ctx.image_ref {
                                if write_image_to_clipboard(img, &ctx.guard).is_ok() {
                                    ctx.bus.send(AppEvent::Osd(OsdKind::Toast {
                                        title: s.snip_copied.to_string(),
                                        subtitle: String::new(),
                                    }));
                                }
                            } else if let Some(txt) = &ctx.text_ref {
                                if write_text_to_clipboard(txt, &ctx.guard).is_ok() {
                                    ctx.bus.send(AppEvent::Osd(OsdKind::Toast {
                                        title: s.memory_copy.to_string(),
                                        subtitle: ctx.file_name.clone(),
                                    }));
                                }
                            } else {
                                let p_str = ctx.path.to_string_lossy().to_string();
                                let _ = write_text_to_clipboard(&p_str, &ctx.guard);
                            }
                        }
                        Action::MemoryPin(_) => {
                            if let Some(img) = &ctx.image_ref {
                                pin::spawn_pin_window(
                                    img.clone(),
                                    None,
                                    ctx.guard.clone(),
                                    ctx.bus.clone(),
                                    ctx.lang,
                                );
                            }
                        }
                        Action::MemoryOcr(_) => {
                            if let Some(img) = ctx.image_ref.clone() {
                                let bus = ctx.bus.clone();
                                bus.send(AppEvent::Osd(OsdKind::Toast {
                                    title: s.ocr_running.to_string(),
                                    subtitle: String::new(),
                                }));
                                std::thread::spawn(move || {
                                    let res = ocr::run_ocr_on_bgra(&img);
                                    bus.send(AppEvent::MemoryOcrDone {
                                        memory_id: None,
                                        result: res,
                                    });
                                });
                            }
                        }
                        _ => {}
                    }
                    return LRESULT(0);
                }
            }
            WM_MOUSEWHEEL => {
                if ctx.text_ref.is_some() {
                    let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
                    ctx.scroll_y = (ctx.scroll_y - delta * 0.45).max(0.0);
                    ctx.redraw();
                }
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u32;
                if vk == VK_ESCAPE.0 as u32 || vk == VK_SPACE.0 as u32 {
                    ctx.bus.send(AppEvent::QuickLookClosed);
                    return LRESULT(0);
                }
                if vk == VK_RETURN.0 as u32 {
                    if !ctx.path.as_os_str().is_empty() {
                        let mut w: Vec<u16> = ctx.path.to_string_lossy().encode_utf16().collect();
                        w.push(0);
                        unsafe {
                            let _ = ShellExecuteW(
                                Some(hwnd),
                                w!("open"),
                                PCWSTR(w.as_ptr()),
                                None,
                                None,
                                SW_SHOWNORMAL,
                            );
                        }
                        ctx.bus.send(AppEvent::QuickLookClosed);
                    }
                    return LRESULT(0);
                }
            }
            WM_DESTROY => {
                ctx.bus.send(AppEvent::QuickLookClosed);
                return LRESULT(0);
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
