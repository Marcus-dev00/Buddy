//! Windows Focus Assist / Do Not Disturb toggle via WNF state data,
//! with graceful fallback to `ms-settings:quiethours`.

use std::ffi::c_void;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_core::w;

const WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED: u64 = 0x0D83063E_A3BF1C75;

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

pub fn is_enabled() -> Option<bool> {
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
        Some(value != 0)
    } else {
        None
    }
}

pub fn toggle() {
    let Some(currently_on) = is_enabled() else {
        open_settings_fallback();
        return;
    };
    let next: u32 = if currently_on { 0 } else { 2 }; // 2 = Alarms only (DND)
    let state = WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED;
    let status = unsafe {
        NtUpdateWnfStateData(
            &state,
            &next as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
            std::ptr::null(),
            std::ptr::null(),
            0,
            0,
        )
    };
    if status != 0 {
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
