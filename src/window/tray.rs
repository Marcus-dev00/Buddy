//! System tray icon and right-click context menu (`Shell_NotifyIconW`).

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, LoadImageW, SetForegroundWindow,
    TrackPopupMenu, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MF_STRING, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON,
};
use windows_core::PCWSTR;

use crate::config::Lang;
use crate::events::{AppCommand, EventBus, WM_APP_TRAY};
use crate::i18n;

const TRAY_UID: u32 = 1;

const CMD_TOGGLE: usize = 1001;
const CMD_FACE: usize = 1002;
const CMD_SEARCH: usize = 1006;
const CMD_SNIP: usize = 1007;
const CMD_TIMER: usize = 1008;
const CMD_SETTINGS: usize = 1003;
const CMD_DATA_DIR: usize = 1004;
const CMD_QUIT: usize = 1005;

pub struct TrayIcon {
    hwnd: HWND,
    added: bool,
}

impl TrayIcon {
    pub fn add(hwnd: HWND) -> Self {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            ..Default::default()
        };

        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            if let Ok(hicon) = LoadImageW(
                Some(hinst.into()),
                PCWSTR(1 as *const u16),
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE | LR_SHARED,
            ) {
                nid.hIcon = windows::Win32::UI::WindowsAndMessaging::HICON(hicon.0);
            }
            let tip = "Buddy";
            for (i, u) in tip.encode_utf16().enumerate() {
                if i + 1 >= nid.szTip.len() {
                    break;
                }
                nid.szTip[i] = u;
            }
            let added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            Self { hwnd, added }
        }
    }

    pub fn show_menu(&self, bus: &EventBus, lang: Lang, expanded: bool) {
        let s = i18n::strings(lang);
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let toggle_txt = to_wide(if expanded { s.tray_close } else { s.tray_open });
            let face_txt = to_wide(s.tray_face_toggle);
            let search_txt = to_wide(s.tray_search);
            let snip_txt = to_wide(s.tray_snip);
            let timer_txt = to_wide(s.tray_timer);
            let set_txt = to_wide(s.tray_settings);
            let dir_txt = to_wide(s.tray_data_dir);
            let quit_txt = to_wide(s.tray_quit);

            let _ = AppendMenuW(menu, MF_STRING, CMD_TOGGLE, PCWSTR(toggle_txt.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, CMD_FACE, PCWSTR(face_txt.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, CMD_SEARCH, PCWSTR(search_txt.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, CMD_SNIP, PCWSTR(snip_txt.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, CMD_TIMER, PCWSTR(timer_txt.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, CMD_SETTINGS, PCWSTR(set_txt.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, CMD_DATA_DIR, PCWSTR(dir_txt.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, PCWSTR(quit_txt.as_ptr()));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let picked = crate::window::overlay::run_modal(|| {
                TrackPopupMenu(
                    menu,
                    TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
                    pt.x,
                    pt.y,
                    Some(0),
                    self.hwnd,
                    None,
                )
            });
            let _ = DestroyMenu(menu);

            match picked.0 as usize {
                CMD_TOGGLE => bus.send_cmd(AppCommand::ToggleIsland),
                CMD_FACE => bus.send_cmd(AppCommand::ToggleIdleFace),
                CMD_SEARCH => bus.send_cmd(AppCommand::ToggleQuickSearch),
                CMD_SNIP => bus.send_cmd(AppCommand::StartSnip),
                CMD_TIMER => bus.send_cmd(AppCommand::OpenTimerBar),
                CMD_SETTINGS => bus.send_cmd(AppCommand::OpenSettings),
                CMD_DATA_DIR => bus.send_cmd(AppCommand::OpenDataFolder),
                CMD_QUIT => bus.send_cmd(AppCommand::Quit),
                _ => {}
            }
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        if self.added {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_UID,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}
