//! Native Win32 windows: Dynamic Island overlay, system tray icon, and lightweight Settings window.

pub mod overlay;
pub mod settings;
pub mod tray;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::Ime::{
    ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow, CFS_POINT, COMPOSITIONFORM,
};
use windows::Win32::Foundation::POINT;

use crate::presence::RectF;

/// Tells Windows IME where to anchor its composition/candidate list in physical client pixels.
pub fn update_ime_position(hwnd: HWND, caret: Option<RectF>, scale: f32) {
    let Some(c) = caret else { return };
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc.0.is_null() {
            return;
        }
        let form = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: POINT {
                x: (c.x * scale).round() as i32,
                y: ((c.y + c.h + 2.0) * scale).round() as i32,
            },
            rcArea: Default::default(),
        };
        let _ = ImmSetCompositionWindow(himc, &form);
        let _ = ImmReleaseContext(hwnd, himc);
    }
}
