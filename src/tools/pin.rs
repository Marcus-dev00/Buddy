//! Native Win32 `WS_EX_LAYERED` topmost Pin-to-Screen windows.
//! Supports drag, wheel zoom (30%–300%), Ctrl+wheel opacity (25%–100%),
//! double-click/Esc close, and right-click menu (Copy / OCR / Close).

use std::ffi::c_void;
use std::sync::{Arc, Mutex, Once};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW, LoadCursorW, PostMessageW,
    PostQuitMessage, RegisterClassW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, TrackPopupMenu, TranslateMessage, UpdateLayeredWindow, CS_DBLCLKS, GWLP_USERDATA,
    HTCAPTION, HWND_TOPMOST, IDC_ARROW, MF_STRING, MSG, SWP_NOACTIVATE, SWP_NOMOVE, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, ULW_ALPHA, WM_CLOSE, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_RBUTTONUP, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};
use windows_core::{w, PCWSTR};

use crate::config::Lang;
use crate::events::{AppEvent, EventBus};
use crate::i18n;
use crate::memory::media::{
    fit_within, resize_bgra, write_image_to_clipboard, BgraImage, SelfCopyGuard,
};
use crate::memory::ocr;
use crate::osd::OsdKind;
use crate::presence::primary_monitor_metrics;

const MK_CTRL_FLAG: u32 = 0x0008;
const CMD_COPY: usize = 1;
const CMD_OCR: usize = 2;
const CMD_CLOSE: usize = 3;

static ACTIVE_PINS: Mutex<Vec<isize>> = Mutex::new(Vec::new());
static PIN_CLASS_ONCE: Once = Once::new();

struct PinState {
    img: BgraImage,
    base_w: u32,
    base_h: u32,
    scale: f64,
    opacity: u8,
    guard: Arc<SelfCopyGuard>,
    bus: EventBus,
    lang: Lang,
}

fn render_pin_layered(hwnd: HWND, st: &PinState) {
    unsafe {
        let tw = ((st.base_w as f64) * st.scale)
            .round()
            .clamp(80.0, 2200.0) as u32;
        let th = ((st.base_h as f64) * st.scale)
            .round()
            .clamp(60.0, 1600.0) as u32;
        let disp = if tw == st.img.width && th == st.img.height {
            st.img.clone()
        } else {
            resize_bgra(&st.img, tw, th)
        };

        let hdc_screen = GetDC(None);
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: tw as i32,
                biHeight: -(th as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut c_void = std::ptr::null_mut();
        let Ok(hbm) = CreateDIBSection(
            Some(hdc_screen),
            &bmi,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        ) else {
            let _ = DeleteDC(hdc_mem);
            ReleaseDC(None, hdc_screen);
            return;
        };

        if !bits.is_null() {
            let len = (tw as usize) * (th as usize) * 4;
            let dst = std::slice::from_raw_parts_mut(bits as *mut u8, len);
            let src = &disp.pixels;
            for y in 0..th {
                for x in 0..tw {
                    let i = ((y * tw + x) * 4) as usize;
                    if x == 0 || y == 0 || x == tw - 1 || y == th - 1 {
                        // Crisp 1px translucent white frame
                        dst[i] = 255;
                        dst[i + 1] = 255;
                        dst[i + 2] = 255;
                        dst[i + 3] = 190;
                    } else {
                        let a = src[i + 3] as u16;
                        dst[i] = ((src[i] as u16 * a) / 255) as u8;
                        dst[i + 1] = ((src[i + 1] as u16 * a) / 255) as u8;
                        dst[i + 2] = ((src[i + 2] as u16 * a) / 255) as u8;
                        dst[i + 3] = a as u8;
                    }
                }
            }
        }

        let old = SelectObject(hdc_mem, hbm.into());
        let pt_src = POINT { x: 0, y: 0 };
        let sz = SIZE {
            cx: tw as i32,
            cy: th as i32,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: st.opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            tw as i32,
            th as i32,
            SWP_NOMOVE | SWP_NOACTIVATE,
        );
        let _ = UpdateLayeredWindow(
            hwnd,
            Some(hdc_screen),
            None,
            Some(&sz),
            Some(hdc_mem),
            Some(&pt_src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        SelectObject(hdc_mem, old);
        let _ = DeleteObject(hbm.into());
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(None, hdc_screen);
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

unsafe extern "system" fn pin_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN => {
            unsafe {
                let _ = ReleaseCapture();
                SendMessageW(
                    hwnd,
                    WM_NCLBUTTONDOWN,
                    Some(WPARAM(HTCAPTION as usize)),
                    Some(LPARAM(0)),
                );
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut PinState;
            if !ptr.is_null() {
                let st = unsafe { &*ptr };
                let s = i18n::strings(st.lang);
                unsafe {
                    if let Ok(menu) = CreatePopupMenu() {
                        let c_w = to_wide(s.pin_copy);
                        let o_w = to_wide(s.pin_ocr);
                        let x_w = to_wide(s.pin_close);
                        let _ = AppendMenuW(menu, MF_STRING, CMD_COPY, PCWSTR(c_w.as_ptr()));
                        let _ = AppendMenuW(menu, MF_STRING, CMD_OCR, PCWSTR(o_w.as_ptr()));
                        let _ = AppendMenuW(menu, MF_STRING, CMD_CLOSE, PCWSTR(x_w.as_ptr()));
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        let _ = SetForegroundWindow(hwnd);
                        let pick = TrackPopupMenu(
                            menu,
                            TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
                            pt.x,
                            pt.y,
                            Some(0),
                            hwnd,
                            None,
                        );
                        let _ = DestroyMenu(menu);
                        match pick.0 as usize {
                            CMD_COPY => {
                                if write_image_to_clipboard(&st.img, &st.guard).is_ok() {
                                    st.bus.send(AppEvent::Osd(OsdKind::Toast {
                                        title: s.snip_copied.to_string(),
                                        subtitle: String::new(),
                                    }));
                                }
                            }
                            CMD_OCR => {
                                let img = st.img.clone();
                                let bus = st.bus.clone();
                                std::thread::spawn(move || {
                                    let res = ocr::run_ocr_on_bgra(&img);
                                    bus.send(AppEvent::MemoryOcrDone {
                                        memory_id: None,
                                        result: res,
                                    });
                                });
                            }
                            CMD_CLOSE => {
                                let _ = DestroyWindow(hwnd);
                            }
                            _ => {}
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == VK_ESCAPE.0 as usize {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSEWHEEL => {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut PinState;
            if !ptr.is_null() {
                let st = unsafe { &mut *ptr };
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f64;
                let keys = (wparam.0 & 0xFFFF) as u32;
                let steps = delta / 120.0;
                if (keys & MK_CTRL_FLAG) != 0 {
                    st.opacity = (st.opacity as f64 + steps * 20.0).clamp(64.0, 255.0).round() as u8;
                } else {
                    st.scale = (st.scale + steps * 0.12).clamp(0.30, 3.0);
                }
                render_pin_layered(hwnd, st);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PinState;
                if !ptr.is_null() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(ptr));
                }
                if let Ok(mut list) = ACTIVE_PINS.lock() {
                    list.retain(|&h| h != hwnd.0 as isize);
                }
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn spawn_pin_window(
    img: BgraImage,
    pos: Option<(i32, i32)>,
    guard: Arc<SelfCopyGuard>,
    bus: EventBus,
    lang: Lang,
) {
    let (base_w, base_h) = if pos.is_some() {
        (img.width, img.height)
    } else {
        fit_within(img.width, img.height, 720, 540)
    };
    let (x, y) = if let Some(p) = pos {
        p
    } else {
        let m = primary_monitor_metrics();
        (
            m.work_x + (m.work_w - base_w as i32) / 2,
            m.work_y + (m.work_h - base_h as i32) / 2,
        )
    };

    std::thread::spawn(move || unsafe {
        let Ok(hinst) = GetModuleHandleW(None) else {
            return;
        };
        let cls = w!("BuddyV2PinWindowClass");
        PIN_CLASS_ONCE.call_once(|| {
            let wc = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(pin_wnd_proc),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: cls,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            cls,
            w!("Buddy Pin"),
            WS_POPUP | WS_VISIBLE,
            x,
            y,
            base_w as i32,
            base_h as i32,
            None,
            None,
            Some(hinst.into()),
            None,
        ) else {
            return;
        };

        let st = Box::new(PinState {
            img,
            base_w,
            base_h,
            scale: 1.0,
            opacity: 255,
            guard,
            bus,
            lang,
        });
        let raw_ptr = Box::into_raw(st);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_ptr as isize);
        render_pin_layered(hwnd, &*raw_ptr);

        if let Ok(mut list) = ACTIVE_PINS.lock() {
            list.push(hwnd.0 as isize);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

pub fn close_all_pins() {
    let hwnds: Vec<isize> = ACTIVE_PINS
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    for raw in hwnds {
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}
