//! Windows Core Audio control: master output, microphone mute, and per-app session mixer.

use std::path::Path;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::core::{Interface, PWSTR};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppAudioSession {
    pub pid: u32,
    pub name: String,
    pub volume: u8,
    pub muted: bool,
}

fn master_endpoint(capture: bool) -> Option<IAudioEndpointVolume> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let flow = if capture { eCapture } else { eRender };
        let device = enumerator.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
        device.Activate(CLSCTX_ALL, None).ok()
    }
}

pub fn get_master_volume() -> Option<(u8, bool)> {
    let ep = master_endpoint(false)?;
    unsafe {
        let level = ep.GetMasterVolumeLevelScalar().ok()?;
        let muted = ep.GetMute().ok()?.as_bool();
        Some(((level * 100.0).clamp(0.0, 100.0).round() as u8, muted))
    }
}

pub fn set_master_volume(percent: u8) {
    if let Some(ep) = master_endpoint(false) {
        let scalar = (percent.min(100) as f32) / 100.0;
        unsafe {
            let _ = ep.SetMasterVolumeLevelScalar(scalar, std::ptr::null());
            if percent > 0 {
                let _ = ep.SetMute(false, std::ptr::null());
            }
        }
    }
}

pub fn toggle_master_mute() {
    if let Some(ep) = master_endpoint(false) {
        unsafe {
            if let Ok(m) = ep.GetMute() {
                let _ = ep.SetMute(!m.as_bool(), std::ptr::null());
            }
        }
    }
}

pub fn get_mic_muted() -> Option<bool> {
    let ep = master_endpoint(true)?;
    unsafe { Some(ep.GetMute().ok()?.as_bool()) }
}

pub fn toggle_mic_mute() {
    if let Some(ep) = master_endpoint(true) {
        unsafe {
            if let Ok(m) = ep.GetMute() {
                let _ = ep.SetMute(!m.as_bool(), std::ptr::null());
            }
        }
    }
}

fn session_manager() -> Option<IAudioSessionManager2> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        device.Activate(CLSCTX_ALL, None).ok()
    }
}

fn process_display_name(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(h);
        if !ok || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let stem = Path::new(&full)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&full);
        Some(stem.to_string())
    }
}

pub fn list_app_sessions() -> Vec<AppAudioSession> {
    let Some(mgr) = session_manager() else {
        return Vec::new();
    };
    let mut out: Vec<AppAudioSession> = Vec::new();
    let own_pid = std::process::id();
    unsafe {
        let Ok(enumerator) = mgr.GetSessionEnumerator() else {
            return Vec::new();
        };
        let count = enumerator.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(ctrl) = enumerator.GetSession(i) else {
                continue;
            };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            if ctrl2.IsSystemSoundsSession().is_ok() {
                continue;
            }
            let pid = ctrl2.GetProcessId().unwrap_or(0);
            if pid == 0 || pid == own_pid || out.iter().any(|a| a.pid == pid) {
                continue;
            }
            let Ok(vol_if) = ctrl.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            let Ok(level) = vol_if.GetMasterVolume() else {
                continue;
            };
            let muted = vol_if.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            let Some(name) = process_display_name(pid) else {
                continue;
            };
            out.push(AppAudioSession {
                pid,
                name,
                volume: (level * 100.0).clamp(0.0, 100.0).round() as u8,
                muted,
            });
            if out.len() >= 5 {
                break;
            }
        }
    }
    out
}

pub fn set_app_volume(target_pid: u32, percent: u8) {
    let Some(mgr) = session_manager() else { return };
    unsafe {
        let Ok(enumerator) = mgr.GetSessionEnumerator() else { return };
        let count = enumerator.GetCount().unwrap_or(0);
        for i in 0..count {
            if let Ok(ctrl) = enumerator.GetSession(i) {
                if let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() {
                    if ctrl2.GetProcessId().unwrap_or(0) == target_pid {
                        if let Ok(vol_if) = ctrl.cast::<ISimpleAudioVolume>() {
                            let scalar = (percent.min(100) as f32) / 100.0;
                            let _ = vol_if.SetMasterVolume(scalar, std::ptr::null());
                            if percent > 0 {
                                let _ = vol_if.SetMute(false, std::ptr::null());
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn toggle_app_mute(target_pid: u32) {
    let Some(mgr) = session_manager() else { return };
    unsafe {
        let Ok(enumerator) = mgr.GetSessionEnumerator() else { return };
        let count = enumerator.GetCount().unwrap_or(0);
        for i in 0..count {
            if let Ok(ctrl) = enumerator.GetSession(i) {
                if let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() {
                    if ctrl2.GetProcessId().unwrap_or(0) == target_pid {
                        if let Ok(vol_if) = ctrl.cast::<ISimpleAudioVolume>() {
                            if let Ok(m) = vol_if.GetMute() {
                                let _ = vol_if.SetMute(!m.as_bool(), std::ptr::null());
                            }
                        }
                    }
                }
            }
        }
    }
}
