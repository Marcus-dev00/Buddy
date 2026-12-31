//! Windows Core Audio control: master output, microphone mute, per-app session mixer,
//! and active output/input endpoint enumeration & switching.

use std::ffi::c_void;
use std::path::Path;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, DEVICE_STATE_ACTIVE,
    IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume,
    MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::core::{IUnknown, Interface, GUID, HRESULT, PCWSTR, PWSTR};

const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppAudioSession {
    pub pid: u32,
    pub name: String,
    pub volume: u8,
    pub muted: bool,
}

pub fn clean_audio_device_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(stripped) = trimmed.strip_suffix(" (High Definition Audio Device)") {
        let s = stripped.trim();
        if !s.is_empty() {
            return s.to_string();
        }
    }
    trimmed.to_string()
}

unsafe fn pwstr_to_string_and_free(ptr: PWSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let s = unsafe { ptr.to_string().unwrap_or_default() };
    unsafe {
        CoTaskMemFree(Some(ptr.0 as *const c_void));
    }
    s
}

pub fn list_audio_devices(capture: bool) -> Vec<AudioDeviceInfo> {
    let mut out = Vec::new();
    let flow = if capture { eCapture } else { eRender };
    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return out;
        };
        let default_id = enumerator
            .GetDefaultAudioEndpoint(flow, eConsole)
            .ok()
            .and_then(|d| d.GetId().ok())
            .map(|p| pwstr_to_string_and_free(p))
            .unwrap_or_default();

        let Ok(coll) = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
            return out;
        };
        let count = coll.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(dev) = coll.Item(i) else {
                continue;
            };
            let Ok(id_pwstr) = dev.GetId() else {
                continue;
            };
            let id = pwstr_to_string_and_free(id_pwstr);
            if id.is_empty() {
                continue;
            }
            let raw_name = dev
                .OpenPropertyStore(STGM_READ)
                .ok()
                .and_then(|store| store.GetValue(&PKEY_DEVICE_FRIENDLY_NAME).ok())
                .and_then(|prop| {
                    PropVariantToStringAlloc(&prop)
                        .ok()
                        .map(|p| pwstr_to_string_and_free(p))
                })
                .unwrap_or_default();
            let name = clean_audio_device_name(&raw_name);
            if name.is_empty() {
                continue;
            }
            let is_default = !default_id.is_empty() && id.eq_ignore_ascii_case(&default_id);
            out.push(AudioDeviceInfo {
                id,
                name,
                is_default,
            });
        }
    }
    out
}

#[repr(C)]
struct PolicyConfigVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    _slots_3_to_12: [usize; 10],
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, u32) -> HRESULT,
}

/// Switches the system default audio endpoint across Console, Multimedia, and
/// Communications roles using the standard Windows COM `IPolicyConfig` interface.
pub fn set_default_audio_device(device_id: &str) -> bool {
    if device_id.is_empty() {
        return false;
    }
    let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let Ok(unk): windows::core::Result<IUnknown> =
            CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
        else {
            return false;
        };
        let mut policy_ptr: *mut c_void = std::ptr::null_mut();
        let hr = unk.query(&IID_IPOLICY_CONFIG, &mut policy_ptr);
        if hr.is_err() || policy_ptr.is_null() {
            return false;
        }
        let vtbl = &*(*(policy_ptr as *const *const PolicyConfigVtbl));
        let mut ok = true;
        for role in [eConsole.0 as u32, eMultimedia.0 as u32, eCommunications.0 as u32] {
            let r = (vtbl.set_default_endpoint)(policy_ptr, PCWSTR(wide.as_ptr()), role);
            if r.is_err() {
                ok = false;
            }
        }
        (vtbl.release)(policy_ptr);
        ok
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_noisy_audio_device_suffixes() {
        assert_eq!(
            clean_audio_device_name("Speakers (High Definition Audio Device)"),
            "Speakers"
        );
        assert_eq!(
            clean_audio_device_name("  耳机 (AirPods Pro)  "),
            "耳机 (AirPods Pro)"
        );
        assert_eq!(
            clean_audio_device_name("扬声器 (Realtek(R) Audio)"),
            "扬声器 (Realtek(R) Audio)"
        );
    }
}
