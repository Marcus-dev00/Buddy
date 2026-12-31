//! Buddy v2 — Pure Rust native Dynamic Island for Windows 11 & 10.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod anim;
mod app;
mod app_icons;
mod config;
mod controls;
mod events;
mod i18n;
mod memory;
mod music;
mod net;
mod notifications;
mod osd;
mod panels;
mod pilot;
mod presence;
mod render;
mod shelf;
mod timer;
mod tools;
mod ui;
mod updater;
mod vitals;
mod window;
mod winver;

use app::App;
use events::EventBus;
use presence::primary_monitor_metrics;
use window::overlay::{bind_app_ptr, create_overlay_hwnd, unbind_app_ptr};

use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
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
    // 0. Guarantee Windows native toast notifications are restored on any unexpected panic.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        controls::dnd::restore_native_toast_suppression_if_active();
        default_hook(info);
    }));

    // 0b. One-shot upgrade guard: ensure native taskbars are visible for users migrating from Dock builds.
    app_icons::ensure_native_taskbars_visible();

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

    // 3. OLE STA initialization (required for RegisterDragDrop / DoDragDrop) + DispatcherQueueController.
    unsafe {
        let _ = OleInitialize(None);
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
        unsafe { OleUninitialize() };
        return;
    };
    let bus = EventBus::default();
    bus.bind_hwnd(hwnd);

    let Ok(mut app) = App::new(hwnd, bus) else {
        unsafe { OleUninitialize() };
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
        OleUninitialize();
    }
}
