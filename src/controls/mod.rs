//! System Controls service: audio (master/mic/per-app), DDC/CI brightness,
//! Wi-Fi/Bluetooth radios, Night Light, Do Not Disturb, and Keep Awake.

pub mod audio;
pub mod display;
pub mod dnd;
pub mod nightlight;
pub mod radios;

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};

use crate::events::{AppEvent, EventBus};

pub use audio::AppAudioSession;
pub use radios::RadioAvailability;

#[derive(Clone, Debug, Default)]
pub struct ControlsSnapshot {
    pub master_vol: u8,
    pub master_muted: bool,
    #[allow(dead_code)]
    pub mic_muted: Option<bool>,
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

fn worker_loop(rx: Receiver<ControlsAction>, bus: EventBus, keep_awake: Arc<AtomicBool>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut brightness_probe = display::BrightnessControl::default();

    let send_snapshot = |bp: &mut display::BrightnessControl| {
        let (vol, muted) = audio::get_master_volume().unwrap_or((0, false));
        let snap = ControlsSnapshot {
            master_vol: vol,
            master_muted: muted,
            mic_muted: audio::get_mic_muted(),
            brightness: bp.get(),
            wifi: radios::query_radio(radios::RadioTarget::WiFi),
            bluetooth: radios::query_radio(radios::RadioTarget::Bluetooth),
            night_light: nightlight::is_enabled(),
            dnd: dnd::is_enabled(),
            keep_awake: keep_awake.load(Ordering::Acquire),
            apps: audio::list_app_sessions(),
        };
        bus.send(AppEvent::ControlsUpdated(snap));
    };

    while let Ok(action) = rx.recv() {
        match action {
            ControlsAction::Shutdown => break,
            ControlsAction::Refresh => {
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::SetMasterVol(v) => {
                audio::set_master_volume(v);
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::ToggleMasterMute => {
                audio::toggle_master_mute();
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::ToggleMicMute => {
                audio::toggle_mic_mute();
                send_snapshot(&mut brightness_probe);
            }
            ControlsAction::SetBrightness(v) => {
                brightness_probe.set(v);
                send_snapshot(&mut brightness_probe);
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
                send_snapshot(&mut brightness_probe);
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
