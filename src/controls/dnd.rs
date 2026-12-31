//! Windows Focus Assist / Do Not Disturb toggle via WNF state data,
//! plus reversible native bottom-right toast suppression (Alarms Only profile)
//! so Buddy's top island can cleanly replace duplicate Windows toast banners.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_core::w;

const WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED: u64 = 0x0D83063E_A3BF1C75;
const PROFILE_OFF: u32 = 0;
const PROFILE_ALARMS_ONLY: u32 = 2;

static SUPPRESSED_BY_BUDDY: AtomicBool = AtomicBool::new(false);
static ORIG_PROFILE: AtomicU32 = AtomicU32::new(PROFILE_OFF);
static BUDDY_DND: AtomicBool = AtomicBool::new(false);

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryWnfStateData(
        state_name: *const u64,
        type_id: *const c_void,
        explicit_scope: *const c_void,
        change_stamp: *mut u32,
        buffer: *mut c_void,
        buffer_size: *mut u32,
    ) -> i32;

    fn NtUpdateWnfStateData(
        state_name: *const u64,
        buffer: *const c_void,
        length: u32,
        type_id: *const c_void,
        explicit_scope: *const c_void,
        matching_change_stamp: u32,
        check_stamp: u32,
    ) -> i32;
}

fn query_wnf_profile() -> Option<u32> {
    let state = WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED;
    let mut stamp = 0u32;
    let mut value = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        NtQueryWnfStateData(
            &state,
            std::ptr::null(),
            std::ptr::null(),
            &mut stamp,
            &mut value as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    if status == 0 && size >= 4 {
        Some(value)
    } else {
        None
    }
}

fn set_wnf_profile(profile: u32) -> bool {
    let state = WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED;
    let status = unsafe {
        NtUpdateWnfStateData(
            &state,
            &profile as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
            std::ptr::null(),
            std::ptr::null(),
            0,
            0,
        )
    };
    status == 0
}

/// Enables or disables reversible suppression of Windows native bottom-right toast popups.
/// Windows continues recording every toast into `wpndatabase.db` in real time.
pub fn set_native_toast_suppression(enabled: bool) {
    if enabled {
        if !SUPPRESSED_BY_BUDDY.load(Ordering::Acquire) {
            if let Some(cur) = query_wnf_profile() {
                ORIG_PROFILE.store(cur, Ordering::Release);
                if cur != PROFILE_OFF {
                    // Preserve user's existing DND intent inside Buddy.
                    BUDDY_DND.store(true, Ordering::Release);
                }
                if cur == PROFILE_ALARMS_ONLY || set_wnf_profile(PROFILE_ALARMS_ONLY) {
                    SUPPRESSED_BY_BUDDY.store(true, Ordering::Release);
                }
            } else if set_wnf_profile(PROFILE_ALARMS_ONLY) {
                ORIG_PROFILE.store(PROFILE_OFF, Ordering::Release);
                SUPPRESSED_BY_BUDDY.store(true, Ordering::Release);
            }
        }
    } else {
        restore_native_toast_suppression_if_active();
    }
}

/// Unconditionally restores the user's original Focus Assist profile if Buddy changed it.
/// Safe to call from `Drop`, `WM_ENDSESSION`, `WM_DESTROY`, and panic hooks.
pub fn restore_native_toast_suppression_if_active() {
    if SUPPRESSED_BY_BUDDY.swap(false, Ordering::SeqCst) {
        let orig = ORIG_PROFILE.load(Ordering::Acquire);
        let _ = set_wnf_profile(orig);
    }
}

#[allow(dead_code)]
pub fn is_takeover_active() -> bool {
    SUPPRESSED_BY_BUDDY.load(Ordering::Acquire)
}

pub fn is_enabled() -> Option<bool> {
    if SUPPRESSED_BY_BUDDY.load(Ordering::Acquire) {
        return Some(BUDDY_DND.load(Ordering::Acquire));
    }
    query_wnf_profile().map(|v| v != PROFILE_OFF)
}

pub fn toggle() {
    if SUPPRESSED_BY_BUDDY.load(Ordering::Acquire) {
        let prev = BUDDY_DND.load(Ordering::Acquire);
        BUDDY_DND.store(!prev, Ordering::Release);
        return;
    }
    let Some(currently_on) = query_wnf_profile().map(|v| v != PROFILE_OFF) else {
        open_settings_fallback();
        return;
    };
    let next: u32 = if currently_on {
        PROFILE_OFF
    } else {
        PROFILE_ALARMS_ONLY
    };
    if !set_wnf_profile(next) {
        open_settings_fallback();
    }
}

fn open_settings_fallback() {
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:quiethours"),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}
