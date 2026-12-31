//! Top-center fixed-size `WS_EX_NOREDIRECTIONBITMAP` overlay window for Buddy's Dynamic Island.
//!
//! Uses dynamic `WS_EX_TRANSPARENT` toggling so clicks outside the visible pill
//! pass straight through to underlying desktop apps with zero window-resize flicker.

use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_HOSTBACKDROPBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, LoadCursorW, PostQuitMessage,
    RegisterClassW, SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW,
    GWL_EXSTYLE, GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, WNDCLASSW, WM_CAPTURECHANGED, WM_CHAR, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_HOTKEY, WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WM_TIMER, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows_core::{w, PCWSTR};

use crate::app::App;
use crate::events::{WM_APP_EVENT, WM_APP_TRAY};
use crate::presence::{CANVAS_H, CANVAS_W, MonitorMetrics};

const OVERLAY_CLASS: PCWSTR = w!("BuddyIslandOverlayClass");

static IN_MODAL_CALL: AtomicBool = AtomicBool::new(false);

/// Runs a modal Win32 loop (`TrackPopupMenu`, `DoDragDrop`) while preventing re-entrant
/// `&mut App` aliasing inside `overlay_wnd_proc`.
pub fn run_modal<R>(f: impl FnOnce() -> R) -> R {
    IN_MODAL_CALL.store(true, Ordering::Release);
    let res = f();
    IN_MODAL_CALL.store(false, Ordering::Release);
    res
}

pub fn create_overlay_hwnd(m: MonitorMetrics) -> windows_core::Result<HWND> {
    let scale = m.scale();
    let w_px = (CANVAS_W * scale).round() as i32;
    let h_px = (CANVAS_H * scale).round() as i32;
    let x = m.origin_x + (m.width_px - w_px) / 2;
    let y = m.origin_y;

    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(overlay_wnd_proc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: OVERLAY_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST
                | WS_EX_NOACTIVATE
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT,
            OVERLAY_CLASS,
            w!("Buddy"),
            WS_POPUP,
            x,
            y,
            w_px,
            h_px,
            None,
            None,
            Some(hinst.into()),
            None,
        )?;
        let use_host_backdrop: i32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_HOSTBACKDROPBRUSH,
            &use_host_backdrop as *const i32 as *const std::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        Ok(hwnd)
    }
}

pub fn position_overlay_hwnd(hwnd: HWND, m: MonitorMetrics) {
    let scale = m.scale();
    let w_px = (CANVAS_W * scale).round() as i32;
    let h_px = (CANVAS_H * scale).round() as i32;
    let x = m.origin_x + (m.width_px - w_px) / 2;
    let y = m.origin_y;
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            w_px,
            h_px,
            SWP_NOACTIVATE,
        );
    }
}

pub fn set_click_through(hwnd: HWND, click_through: bool) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let has = (style & WS_EX_TRANSPARENT.0) != 0;
        if click_through && !has {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (style | WS_EX_TRANSPARENT.0) as isize);
        } else if !click_through && has {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (style & !WS_EX_TRANSPARENT.0) as isize);
        }
    }
}

pub fn set_activatable(hwnd: HWND, activatable: bool) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let has_no_act = (style & WS_EX_NOACTIVATE.0) != 0;
        if activatable && has_no_act {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (style & !WS_EX_NOACTIVATE.0) as isize);
        } else if !activatable && !has_no_act {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (style | WS_EX_NOACTIVATE.0) as isize);
        }
    }
}

pub fn ensure_topmost(hwnd: HWND) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if (style & WS_EX_TOPMOST.0) == 0 {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

pub fn bind_app_ptr(hwnd: HWND, app: *mut App) {
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, app as isize);
    }
}

pub fn unbind_app_ptr(hwnd: HWND) {
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if IN_MODAL_CALL.load(Ordering::Acquire) {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut App;
    if !ptr.is_null() {
        let app = unsafe { &mut *ptr };
        match msg {
            WM_TIMER => {
                app.on_timer(wparam.0);
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                app.on_click(x_px, y_px);
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                app.on_mouse_move(x_px, y_px);
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                app.on_mouse_up();
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                let x_px = (lparam.0 & 0xFFFF) as i16 as f32;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                app.on_right_click(x_px, y_px);
                return LRESULT(0);
            }
            WM_CAPTURECHANGED => {
                app.on_capture_lost();
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
                app.on_wheel(delta);
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                app.on_key(wparam.0 as u32);
                return LRESULT(0);
            }
            WM_CHAR => {
                app.on_char(wparam.0 as u16);
                return LRESULT(0);
            }
            WM_IME_STARTCOMPOSITION => {
                app.on_ime_position();
            }
            WM_HOTKEY => {
                app.on_hotkey(wparam.0 as i32);
                return LRESULT(0);
            }
            WM_APP_EVENT => {
                app.drain_events();
                return LRESULT(0);
            }
            WM_APP_TRAY => {
                let mouse_msg = (lparam.0 & 0xFFFF) as u32;
                app.on_tray(mouse_msg);
                return LRESULT(0);
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE => {
                app.on_display_change();
                return LRESULT(0);
            }
            windows::Win32::UI::WindowsAndMessaging::WM_ENDSESSION => {
                if wparam.0 != 0 {
                    crate::controls::dnd::restore_native_toast_suppression_if_active();
                }
                return LRESULT(0);
            }
            windows::Win32::UI::WindowsAndMessaging::WM_DESTROY => {
                crate::controls::dnd::restore_native_toast_suppression_if_active();
                unsafe { PostQuitMessage(0) };
                return LRESULT(0);
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
