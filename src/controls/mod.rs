//! System Controls service: audio (master/mic/per-app), DDC/CI brightness,
//! Wi-Fi/Bluetooth radios, Night Light, Do Not Disturb, and Keep Awake.

pub mod audio;
pub mod display;
pub mod dnd;
pub mod nightlight;
pub mod radios;

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};

use crate::events::{AppEvent, EventBus};

pub use audio::{AppAudioSession, AudioDeviceInfo};
pub use radios::RadioAvailability;

#[derive(Clone, Debug, Default)]
pub struct ControlsSnapshot {
    pub master_vol: u8,
    pub master_muted: bool,
    pub mic_muted: Option<bool>,
    pub output_devices: Vec<AudioDeviceInfo>,
    pub input_devices: Vec<AudioDeviceInfo>,
    pub brightness: Option<u8>,
    pub wifi: RadioAvailability,
    pub bluetooth: RadioAvailability,
    pub night_light: Option<bool>,
    pub dnd: Option<bool>,
    pub keep_awake: bool,
    pub apps: Vec<AppAudioSession>,
}

#[allow(dead_code)]
pub enum ControlsAction {
    Refresh,
    SetMasterVol(u8),
    ToggleMasterMute,
    ToggleMicMute,
    SetOutputDevice(String),
    SetInputDevice(String),
    SetBrightness(u8),
    ToggleWifi,
    ToggleBluetooth,
    ToggleNightLight,
    ToggleDnd,
    SetAppVol(u32, u8),
    ToggleAppMute(u32),
    SetKeepAwake(bool),
    Shutdown,
}

pub struct ControlsService {
    tx: Sender<ControlsAction>,
    keep_awake: Arc<AtomicBool>,
}

impl ControlsService {
    pub fn start(bus: EventBus) -> Self {
        let (tx, rx) = mpsc::channel();
        let keep_awake = Arc::new(AtomicBool::new(false));
        let ka_c = keep_awake.clone();
        std::thread::spawn(move || worker_loop(rx, bus, ka_c));
        Self { tx, keep_awake }
    }

    pub fn send(&self, action: ControlsAction) {
        let _ = self.tx.send(action);
    }

    pub fn set_keep_awake_immediate(&self, enable: bool) {
        self.keep_awake.store(enable, Ordering::Release);
        apply_keep_awake(enable);
    }
}

impl Drop for ControlsService {
    fn drop(&mut self) {
        apply_keep_awake(false);
        let _ = self.tx.send(ControlsAction::Shutdown);
    }
}

pub fn apply_keep_awake(enable: bool) {
    unsafe {
        let flags = if enable {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        let _ = SetThreadExecutionState(flags);
    }
}

fn coalesce_next_action(first: ControlsAction, pending: &mut VecDeque<ControlsAction>) -> ControlsAction {
    match first {
        ControlsAction::SetMasterVol(mut v) => {
            pending.retain(|a| {
                if let ControlsAction::SetMasterVol(nv) = *a {
                    v = nv;
                    false
                } else {
                    true
                }
            });
            ControlsAction::SetMasterVol(v)
        }
        ControlsAction::SetBrightness(mut v) => {
            pending.retain(|a| {
                if let ControlsAction::SetBrightness(nv) = *a {
                    v = nv;
                    false
                } else {
                    true
                }
            });
            ControlsAction::SetBrightness(v)
        }
        ControlsAction::SetAppVol(pid, mut v) => {
            pending.retain(|a| {
                if let ControlsAction::SetAppVol(p, nv) = *a {
                    if p == pid {
                        v = nv;
                        return false;
                    }
                }
                true
            });
            ControlsAction::SetAppVol(pid, v)
        }
        ControlsAction::Refresh => {
            pending.retain(|a| !matches!(a, ControlsAction::Refresh));
            ControlsAction::Refresh
        }
        other => other,
    }
}

fn worker_loop(rx: Receiver<ControlsAction>, bus: EventBus, keep_awake: Arc<AtomicBool>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut brightness_probe = display::BrightnessControl::default();

    let send_snapshot = |bp: &mut display::BrightnessControl| {
        let (vol, muted) = audio::get_master_volume().unwrap_or((0, false));
        let (wifi, bluetooth) = radios::query_wifi_and_bluetooth();
        let snap = ControlsSnapshot {
            master_vol: vol,
            master_muted: muted,
            mic_muted: audio::get_mic_muted(),
            output_devices: audio::list_audio_devices(false),
            input_devices: audio::list_audio_devices(true),
            brightness: bp.get(),
            wifi,
            bluetooth,
            night_light: nightlight::is_enabled(),
            dnd: dnd::is_enabled(),
            keep_awake: keep_awake.load(Ordering::Acquire),
            apps: audio::list_app_sessions(),
        };
        bus.send(AppEvent::ControlsUpdated(snap));
    };

    let mut pending = VecDeque::new();
    loop {
        if pending.is_empty() {
            match rx.recv() {
                Ok(a) => pending.push_back(a),
                Err(_) => break,
            }
        }
        while let Ok(more) = rx.try_recv() {
            pending.push_back(more);
        }
        let Some(first) = pending.pop_front() else {
            continue;
        };
        let action = coalesce_next_action(first, &mut pending);
        match action {
            ControlsAction::Shutdown => break,
            ControlsAction::Refresh => {
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::SetMasterVol(v) => {
                audio::set_master_volume(v);
            }
            ControlsAction::ToggleMasterMute => {
                audio::toggle_master_mute();
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::ToggleMicMute => {
                audio::toggle_mic_mute();
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::SetOutputDevice(id) => {
                audio::set_default_audio_device(&id);
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::SetInputDevice(id) => {
                audio::set_default_audio_device(&id);
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::SetBrightness(v) => {
                brightness_probe.set(v);
            }
            ControlsAction::ToggleWifi => {
                let cur = radios::query_radio(radios::RadioTarget::WiFi);
                if cur.supported {
                    radios::set_radio(radios::RadioTarget::WiFi, !cur.on);
                }
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::ToggleBluetooth => {
                let cur = radios::query_radio(radios::RadioTarget::Bluetooth);
                if cur.supported {
                    radios::set_radio(radios::RadioTarget::Bluetooth, !cur.on);
                }
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::ToggleNightLight => {
                nightlight::toggle();
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::ToggleDnd => {
                dnd::toggle();
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::SetAppVol(pid, v) => {
                audio::set_app_volume(pid, v);
            }
            ControlsAction::ToggleAppMute(pid) => {
                audio::toggle_app_mute(pid);
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::SetKeepAwake(on) => {
                keep_awake.store(on, Ordering::Release);
                send_snapshot(&mut brightness_probe);
            }
        }
    }

    unsafe {
        CoUninitialize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_rapid_slider_updates_and_preserves_other_actions() {
        let mut q = VecDeque::from([
            ControlsAction::SetMasterVol(20),
            ControlsAction::ToggleDnd,
            ControlsAction::SetMasterVol(55),
            ControlsAction::SetMasterVol(80),
        ]);
        let first = q.pop_front().unwrap();
        assert!(matches!(
            coalesce_next_action(first, &mut q),
            ControlsAction::SetMasterVol(80)
        ));
        assert_eq!(q.len(), 1);
        assert!(matches!(q[0], ControlsAction::ToggleDnd));
    }

    #[test]
    fn coalesces_brightness_app_vol_and_refresh() {
        let mut qb = VecDeque::from([
            ControlsAction::SetBrightness(10),
            ControlsAction::SetBrightness(42),
            ControlsAction::SetBrightness(77),
        ]);
        let fb = qb.pop_front().unwrap();
        assert!(matches!(
            coalesce_next_action(fb, &mut qb),
            ControlsAction::SetBrightness(77)
        ));
        assert!(qb.is_empty());

        let mut qa = VecDeque::from([
            ControlsAction::SetAppVol(100, 10),
            ControlsAction::SetAppVol(200, 30),
            ControlsAction::SetAppVol(100, 90),
        ]);
        let fa = qa.pop_front().unwrap();
        assert!(matches!(
            coalesce_next_action(fa, &mut qa),
            ControlsAction::SetAppVol(100, 90)
        ));
        assert_eq!(qa.len(), 1);
        assert!(matches!(qa[0], ControlsAction::SetAppVol(200, 30)));

        let mut qr = VecDeque::from([
            ControlsAction::Refresh,
            ControlsAction::ToggleWifi,
            ControlsAction::Refresh,
        ]);
        let fr = qr.pop_front().unwrap();
        assert!(matches!(
            coalesce_next_action(fr, &mut qr),
            ControlsAction::Refresh
        ));
        assert_eq!(qr.len(), 1);
        assert!(matches!(qr[0], ControlsAction::ToggleWifi));
    }
}
