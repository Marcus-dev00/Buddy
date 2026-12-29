//! Pure Win32 multi-monitor Region Snip overlay (`Alt+Shift+S`).
//! Captures the virtual desktop into a BGRA buffer, draws a dimmed preview with a crisp
//! cyan selection border and floating 5-action toolbar: Copy / Pin / OCR / Save / Cancel.

use chrono::Local;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FrameRect, GetDC, GetDIBits,
    InvalidateRect, ReleaseDC, RoundRect, SelectObject, SetBkMode, SetDIBitsToDevice, SetTextColor,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS,
    DT_CENTER, DT_SINGLELINE, DT_VCENTER, FONT_CLIP_PRECISION, FONT_OUTPUT_PRECISION,
    FONT_QUALITY, FW_MEDIUM, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, LoadCursorW, PostQuitMessage, RegisterClassW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, TranslateMessage, CS_DBLCLKS,
    GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, IDC_CROSS, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOZORDER, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP,
    WM_SETCURSOR, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};
use windows_core::w;

use crate::config::Lang;
use crate::events::{AppEvent, EventBus};
use crate::i18n;
use crate::memory::db::MemoryDb;
use crate::memory::media::{
    crop_bgra, foreground_app_name, save_png, write_image_to_clipboard, BgraImage, SelfCopyGuard,
};
use crate::memory::ocr;
use crate::osd::OsdKind;
use crate::tools::pin;

static SNIP_ACTIVE: AtomicBool = AtomicBool::new(false);
static SNIP_CLASS_ONCE: Once = Once::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SnipBtn {
    Copy,
    Pin,
    Ocr,
    Save,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragPhase {
    Idle,
    Dragging,
    Selected,
}

struct SnipState {
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
    orig: BgraImage,
    dimmed: Vec<u8>,
    phase: DragPhase,
    start_x: i32,
    start_y: i32,
    cur_x: i32,
    cur_y: i32,
    toolbar: Vec<(RECT, SnipBtn, String)>,
    app_name: String,
    db: Arc<MemoryDb>,
    guard: Arc<SelfCopyGuard>,
    bus: EventBus,
    lang: Lang,
}

impl SnipState {
    fn selection_rect(&self) -> Option<RECT> {
        if self.phase == DragPhase::Idle {
            return None;
        }
        let l = self.start_x.min(self.cur_x).clamp(0, self.vw);
        let t = self.start_y.min(self.cur_y).clamp(0, self.vh);
        let r = self.start_x.max(self.cur_x).clamp(0, self.vw);
        let b = self.start_y.max(self.cur_y).clamp(0, self.vh);
        if r - l >= 4 && b - t >= 4 {
            Some(RECT {
                left: l,
                top: t,
                right: r,
                bottom: b,
            })
        } else {
            None
        }
    }

    fn layout_toolbar(&mut self) {
        self.toolbar.clear();
        if self.phase != DragPhase::Selected {
            return;
        }
        let Some(sel) = self.selection_rect() else {
            return;
        };
        let s = i18n::strings(self.lang);
        let buttons = [
            (SnipBtn::Copy, s.snip_copy, 96),
            (SnipBtn::Pin, s.snip_pin, 56),
            (SnipBtn::Ocr, s.snip_ocr, 56),
            (SnipBtn::Save, s.snip_save, 56),
            (SnipBtn::Cancel, s.snip_cancel, 88),
        ];
        let gap = 6;
        let total_w: i32 = buttons.iter().map(|(_, _, w)| *w).sum::<i32>() + gap * (buttons.len() as i32 - 1) + 12;
        let bar_h = 34;
        let mut bx = (sel.right - total_w).max(8);
        if bx + total_w > self.vw - 8 {
            bx = (self.vw - total_w - 8).max(8);
        }
        let by = if sel.bottom + bar_h + 12 <= self.vh {
            sel.bottom + 8
        } else if sel.top - bar_h - 8 >= 8 {
            sel.top - bar_h - 8
        } else {
            (sel.bottom - bar_h - 8).max(8)
        };

        let mut cx = bx + 6;
        for (id, label, w) in buttons {
            self.toolbar.push((
                RECT {
                    left: cx,
                    top: by + 4,
                    right: cx + w,
                    bottom: by + bar_h - 4,
                },
                id,
                label.to_string(),
            ));
            cx += w + gap;
        }
    }

    fn execute_action(&self, hwnd: HWND, btn: SnipBtn) {
        let s = i18n::strings(self.lang);
        if btn == SnipBtn::Cancel {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        }
        let Some(sel) = self.selection_rect() else {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        };
        let Some(cropped) = crop_bgra(
            &self.orig,
            sel.left as u32,
            sel.top as u32,
            (sel.right - sel.left) as u32,
            (sel.bottom - sel.top) as u32,
        ) else {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        };

        let db = self.db.clone();
        let guard = self.guard.clone();
        let bus = self.bus.clone();
        let app_name = self.app_name.clone();
        let lang = self.lang;
        let abs_pos = (self.vx + sel.left, self.vy + sel.top);

        unsafe {
            let _ = DestroyWindow(hwnd);
        }

        match btn {
            SnipBtn::Copy => {
                let _ = write_image_to_clipboard(&cropped, &guard);
                let _ = db.save_image_memory(&cropped, "screenshot", &app_name);
                bus.send(AppEvent::MemoryUpdated);
                bus.send(AppEvent::Osd(OsdKind::Toast {
                    title: s.snip_copied.to_string(),
                    subtitle: format!("{}×{}", cropped.width, cropped.height),
                }));
            }
            SnipBtn::Pin => {
                let _ = db.save_image_memory(&cropped, "screenshot", &app_name);
                bus.send(AppEvent::MemoryUpdated);
                pin::spawn_pin_window(cropped, Some(abs_pos), guard, bus.clone(), lang);
                bus.send(AppEvent::Osd(OsdKind::Toast {
                    title: s.snip_pinned.to_string(),
                    subtitle: String::new(),
                }));
            }
            SnipBtn::Ocr => {
                bus.send(AppEvent::Osd(OsdKind::Toast {
                    title: s.ocr_running.to_string(),
                    subtitle: String::new(),
                }));
                std::thread::spawn(move || {
                    let mem_id = db
                        .save_image_memory(&cropped, "screenshot", &app_name)
                        .ok()
                        .map(|(it, _)| it.id);
                    bus.send(AppEvent::MemoryUpdated);
                    let res = ocr::run_ocr_on_bgra(&cropped);
                    bus.send(AppEvent::MemoryOcrDone {
                        memory_id: mem_id,
                        result: res,
                    });
                });
            }
            SnipBtn::Save => {
                let out_dir = std::env::var_os("USERPROFILE")
                    .map(|h| PathBuf::from(h).join("Pictures"))
                    .filter(|p| p.is_dir())
                    .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Desktop")))
                    .unwrap_or_else(|| db.screenshots_dir.clone());
                let name = format!("BuddySnip_{}.png", Local::now().format("%Y%m%d_%H%M%S"));
                let out_path = out_dir.join(&name);
                let _ = save_png(&cropped, &out_path);
                let _ = db.save_image_memory(&cropped, "screenshot", &app_name);
                bus.send(AppEvent::MemoryUpdated);
                bus.send(AppEvent::Osd(OsdKind::Toast {
                    title: s.snip_saved.to_string(),
                    subtitle: name,
                }));
            }
            SnipBtn::Cancel => {}
        }
    }
}

fn capture_virtual_screen() -> Option<(i32, i32, i32, i32, BgraImage)> {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if vw <= 0 || vh <= 0 {
            return None;
        }
        let hdc_screen = GetDC(None);
        if hdc_screen.is_invalid() {
            return None;
        }
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        let hbm = CreateCompatibleBitmap(hdc_screen, vw, vh);
        let old = SelectObject(hdc_mem, hbm.into());
        let ok = BitBlt(hdc_mem, 0, 0, vw, vh, Some(hdc_screen), vx, vy, SRCCOPY).is_ok();

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: vw,
                biHeight: -vh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (vw as usize) * (vh as usize) * 4];
        let lines = if ok {
            GetDIBits(
                hdc_mem,
                hbm,
                0,
                vh as u32,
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
        let img = BgraImage::from_raw(vw as u32, vh as u32, pixels)?;
        Some((vx, vy, vw, vh, img))
    }
}

fn paint_snip(hwnd: HWND, st: &SnipState) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mem_dc = CreateCompatibleDC(Some(hdc));
        let hbm = CreateCompatibleBitmap(hdc, st.vw, st.vh);
        let old_bm = SelectObject(mem_dc, hbm.into());

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: st.vw,
                biHeight: -st.vh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        // 1. Dimmed background
        SetDIBitsToDevice(
            mem_dc,
            0,
            0,
            st.vw as u32,
            st.vh as u32,
            0,
            0,
            0,
            st.vh as u32,
            st.dimmed.as_ptr() as *const _,
            &bmi,
            DIB_RGB_COLORS,
        );

        let font = CreateFontW(
            14,
            0,
            0,
            0,
            FW_MEDIUM.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            FONT_OUTPUT_PRECISION(0),
            FONT_CLIP_PRECISION(0),
            FONT_QUALITY(0),
            DEFAULT_PITCH.0 as u32,
            w!("Segoe UI"),
        );
        let old_font = SelectObject(mem_dc, font.into());
        SetBkMode(mem_dc, TRANSPARENT);

        if let Some(sel) = st.selection_rect() {
            let sw = (sel.right - sel.left) as u32;
            let sh = (sel.bottom - sel.top) as u32;
            // 2. Original bright pixels inside selection
            SetDIBitsToDevice(
                mem_dc,
                sel.left,
                sel.top,
                sw,
                sh,
                sel.left,
                st.vh - sel.bottom,
                0,
                st.vh as u32,
                st.orig.pixels.as_ptr() as *const _,
                &bmi,
                DIB_RGB_COLORS,
            );

            // 3. Cyan selection border (2px)
            let cyan_brush = CreateSolidBrush(COLORREF(0x00F8BD38)); // BGR for #38BDF8
            let outer = sel;
            let inner = RECT {
                left: sel.left + 1,
                top: sel.top + 1,
                right: sel.right - 1,
                bottom: sel.bottom - 1,
            };
            FrameRect(mem_dc, &outer, cyan_brush);
            FrameRect(mem_dc, &inner, cyan_brush);
            let _ = DeleteObject(cyan_brush.into());

            // 4. Dimension badge above top-left
            let label = format!("{} × {}", sw, sh);
            let mut label_w: Vec<u16> = label.encode_utf16().collect();
            let badge_y = if sel.top >= 28 { sel.top - 26 } else { sel.top + 6 };
            let mut badge = RECT {
                left: sel.left.max(4),
                top: badge_y,
                right: (sel.left.max(4) + 92).min(st.vw - 4),
                bottom: badge_y + 22,
            };
            let bg_dark = CreateSolidBrush(COLORREF(0x001E1612));
            let pen_none = CreatePen(PS_SOLID, 1, COLORREF(0x00403228));
            let old_p = SelectObject(mem_dc, pen_none.into());
            let old_b = SelectObject(mem_dc, bg_dark.into());
            let _ = RoundRect(mem_dc, badge.left, badge.top, badge.right, badge.bottom, 8, 8);
            SelectObject(mem_dc, old_b);
            SelectObject(mem_dc, old_p);
            let _ = DeleteObject(bg_dark.into());
            let _ = DeleteObject(pen_none.into());
            SetTextColor(mem_dc, COLORREF(0x00FFFFFF));
            DrawTextW(mem_dc, &mut label_w, &mut badge, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

            // 5. Floating toolbar when selection is complete
            if !st.toolbar.is_empty() {
                let first = st.toolbar[0].0;
                let last = st.toolbar[st.toolbar.len() - 1].0;
                let bar_bg = CreateSolidBrush(COLORREF(0x00221814));
                let bar_pen = CreatePen(PS_SOLID, 1, COLORREF(0x00554438));
                let op = SelectObject(mem_dc, bar_pen.into());
                let ob = SelectObject(mem_dc, bar_bg.into());
                let _ = RoundRect(
                    mem_dc,
                    first.left - 6,
                    first.top - 4,
                    last.right + 6,
                    last.bottom + 4,
                    12,
                    12,
                );
                SelectObject(mem_dc, ob);
                SelectObject(mem_dc, op);
                let _ = DeleteObject(bar_bg.into());
                let _ = DeleteObject(bar_pen.into());

                for (br, id, txt) in &st.toolbar {
                    let is_primary = *id == SnipBtn::Copy;
                    let fill = if is_primary {
                        CreateSolidBrush(COLORREF(0x00F8BD38))
                    } else {
                        CreateSolidBrush(COLORREF(0x00342822))
                    };
                    let bpen = CreatePen(PS_SOLID, 1, if is_primary { COLORREF(0x00F8BD38) } else { COLORREF(0x00504036) });
                    let op2 = SelectObject(mem_dc, bpen.into());
                    let ob2 = SelectObject(mem_dc, fill.into());
                    let _ = RoundRect(mem_dc, br.left, br.top, br.right, br.bottom, 8, 8);
                    SelectObject(mem_dc, ob2);
                    SelectObject(mem_dc, op2);
                    let _ = DeleteObject(fill.into());
                    let _ = DeleteObject(bpen.into());

                    SetTextColor(
                        mem_dc,
                        if is_primary {
                            COLORREF(0x0014100C)
                        } else {
                            COLORREF(0x00F8F8F8)
                        },
                    );
                    let mut tw: Vec<u16> = txt.encode_utf16().collect();
                    let mut tr = *br;
                    DrawTextW(mem_dc, &mut tw, &mut tr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                }
            }
        } else {
            // Subtle centered hint pill before dragging
            let hint = i18n::strings(st.lang).snip_hint;
            let mut hw: Vec<u16> = hint.encode_utf16().collect();
            let mut hr = RECT {
                left: (st.vw - 320) / 2,
                top: 28,
                right: (st.vw + 320) / 2,
                bottom: 58,
            };
            let bg = CreateSolidBrush(COLORREF(0x001E1612));
            let pen = CreatePen(PS_SOLID, 1, COLORREF(0x00504036));
            let op = SelectObject(mem_dc, pen.into());
            let ob = SelectObject(mem_dc, bg.into());
            let _ = RoundRect(mem_dc, hr.left, hr.top, hr.right, hr.bottom, 14, 14);
            SelectObject(mem_dc, ob);
            SelectObject(mem_dc, op);
            let _ = DeleteObject(bg.into());
            let _ = DeleteObject(pen.into());
            SetTextColor(mem_dc, COLORREF(0x00F2F4F8));
            DrawTextW(mem_dc, &mut hw, &mut hr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }

        SelectObject(mem_dc, old_font);
        let _ = DeleteObject(font.into());
        let _ = BitBlt(hdc, 0, 0, st.vw, st.vh, Some(mem_dc), 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bm);
        let _ = DeleteObject(hbm.into());
        let _ = DeleteDC(mem_dc);
        let _ = EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn snip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut SnipState;
    if !ptr.is_null() {
        let st = unsafe { &mut *ptr };
        let x = (lparam.0 & 0xFFFF) as i16 as i32;
        let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
        match msg {
            WM_ERASEBKGND => return LRESULT(1),
            WM_SETCURSOR => {
                if st.phase == DragPhase::Selected {
                    unsafe {
                        let _ = LoadCursorW(None, IDC_ARROW);
                    }
                }
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            WM_PAINT => {
                paint_snip(hwnd, st);
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                if st.phase == DragPhase::Selected {
                    for (r, btn, _) in &st.toolbar {
                        if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                            let chosen = *btn;
                            st.execute_action(hwnd, chosen);
                            return LRESULT(0);
                        }
                    }
                }
                st.phase = DragPhase::Dragging;
                st.start_x = x;
                st.start_y = y;
                st.cur_x = x;
                st.cur_y = y;
                st.toolbar.clear();
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                if st.phase == DragPhase::Dragging {
                    st.cur_x = x;
                    st.cur_y = y;
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                if st.phase == DragPhase::Dragging {
                    st.cur_x = x;
                    st.cur_y = y;
                    if st.selection_rect().is_some() {
                        st.phase = DragPhase::Selected;
                        st.layout_toolbar();
                    } else {
                        st.phase = DragPhase::Idle;
                        st.toolbar.clear();
                    }
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                return LRESULT(0);
            }
            WM_LBUTTONDBLCLK => {
                if let Some(sel) = st.selection_rect() {
                    if x >= sel.left && x <= sel.right && y >= sel.top && y <= sel.bottom {
                        st.execute_action(hwnd, SnipBtn::Copy);
                        return LRESULT(0);
                    }
                }
            }
            WM_RBUTTONUP => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                if wparam.0 == VK_ESCAPE.0 as usize {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    return LRESULT(0);
                }
                if wparam.0 == VK_RETURN.0 as usize && st.selection_rect().is_some() {
                    st.execute_action(hwnd, SnipBtn::Copy);
                    return LRESULT(0);
                }
            }
            WM_DESTROY => {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(ptr));
                    PostQuitMessage(0);
                }
                return LRESULT(0);
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub fn start_region_snip(
    db: Arc<MemoryDb>,
    guard: Arc<SelfCopyGuard>,
    bus: EventBus,
    lang: Lang,
) {
    if SNIP_ACTIVE.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        // Brief pause so the island finishes collapsing out of the screenshot.
        std::thread::sleep(std::time::Duration::from_millis(110));
        let app_name = foreground_app_name();
        let Some((vx, vy, vw, vh, orig)) = capture_virtual_screen() else {
            SNIP_ACTIVE.store(false, Ordering::Release);
            return;
        };

        let mut dimmed = orig.pixels.clone();
        for px in dimmed.chunks_exact_mut(4) {
            px[0] = ((px[0] as u16 * 115) / 255) as u8;
            px[1] = ((px[1] as u16 * 115) / 255) as u8;
            px[2] = ((px[2] as u16 * 115) / 255) as u8;
        }

        unsafe {
            let Ok(hinst) = GetModuleHandleW(None) else {
                SNIP_ACTIVE.store(false, Ordering::Release);
                return;
            };
            let cls = w!("BuddyV2SnipOverlayClass");
            SNIP_CLASS_ONCE.call_once(|| {
                let wc = WNDCLASSW {
                    style: CS_DBLCLKS,
                    lpfnWndProc: Some(snip_wnd_proc),
                    hInstance: hinst.into(),
                    hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
                    lpszClassName: cls,
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
            });

            let Ok(hwnd) = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                cls,
                w!("Buddy Snip"),
                WS_POPUP | WS_VISIBLE,
                vx,
                vy,
                vw,
                vh,
                None,
                None,
                Some(hinst.into()),
                None,
            ) else {
                SNIP_ACTIVE.store(false, Ordering::Release);
                return;
            };

            let state = Box::new(SnipState {
                vx,
                vy,
                vw,
                vh,
                orig,
                dimmed,
                phase: DragPhase::Idle,
                start_x: 0,
                start_y: 0,
                cur_x: 0,
                cur_y: 0,
                toolbar: Vec::new(),
                app_name,
                db,
                guard,
                bus,
                lang,
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), vx, vy, vw, vh, SWP_NOZORDER);
            let _ = SetForegroundWindow(hwnd);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        SNIP_ACTIVE.store(false, Ordering::Release);
    });
}
