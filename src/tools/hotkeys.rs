//! Global hotkey registration on the main overlay `HWND`.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_SPACE,
};

pub const HK_QUICK_SEARCH: i32 = 1;
pub const HK_REGION_SNIP: i32 = 2;
pub const HK_TOGGLE_ISLAND: i32 = 3;

const VK_B: u32 = 0x42;
const VK_S: u32 = 0x53;

pub fn register_hotkeys(hwnd: HWND, quick_search_enabled: bool) {
    unregister_hotkeys(hwnd);
    unsafe {
        if quick_search_enabled {
            let _ = RegisterHotKey(
                Some(hwnd),
                HK_QUICK_SEARCH,
                MOD_ALT | MOD_NOREPEAT,
                VK_SPACE.0 as u32,
            );
        }
        let _ = RegisterHotKey(
            Some(hwnd),
            HK_REGION_SNIP,
            MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
            VK_S,
        );
        let _ = RegisterHotKey(
            Some(hwnd),
            HK_TOGGLE_ISLAND,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            VK_B,
        );
    }
}

pub fn unregister_hotkeys(hwnd: HWND) {
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), HK_QUICK_SEARCH);
        let _ = UnregisterHotKey(Some(hwnd), HK_REGION_SNIP);
        let _ = UnregisterHotKey(Some(hwnd), HK_TOGGLE_ISLAND);
    }
}
