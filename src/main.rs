//! Buddy v2 — Pure Rust native Dynamic Island for Windows 11 & 10.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod events;
mod i18n;
mod panels;
mod presence;
mod render;
mod ui;
mod window;
mod winver;

use app::App;
use events::EventBus;
use presence::primary_monitor_metrics;
use window::overlay::{bind_app_ptr, create_overlay_hwnd, unbind_app_ptr};

use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE,
    DQTYPE_THREAD_CURRENT,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, TranslateMessage, MSG,
};
use windows_core::w;

fn main() {
    // 1. Per-monitor V2 DPI awareness before creating any window.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // 2. Single-instance guard.
    let _mutex = unsafe {
        match CreateMutexW(None, false, w!("Local\\BuddyV2NativeInstance")) {
            Ok(h) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    return;
                }
                h
            }
            Err(_) => return,
        }
    };

    // 3. STA COM + DispatcherQueueController (kept alive until exit for Composition).
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let _dq = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_NONE,
        })
        .ok()
    };

    // 4. Create overlay HWND and initialize `App`.
    let metrics = primary_monitor_metrics();
    let Ok(hwnd) = create_overlay_hwnd(metrics) else {
        unsafe { CoUninitialize() };
        return;
    };
    let bus = EventBus::default();
    bus.bind_hwnd(hwnd);

    let Ok(mut app) = App::new(hwnd, bus) else {
        unsafe { CoUninitialize() };
        return;
    };
    bind_app_ptr(hwnd, &mut app as *mut App);

    // 5. Standard Win32 message loop.
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    unbind_app_ptr(hwnd);
    drop(app);
    unsafe {
        CoUninitialize();
    }
}
