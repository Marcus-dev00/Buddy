//! Lightweight system OSD delta watcher: Volume, Mute, Mic Mute, Caps Lock, Bluetooth devices.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL};

use crate::controls::{audio, radios};
use crate::events::{AppEvent, EventBus};

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum OsdKind {
    Volume { percent: u8, muted: bool },
    Brightness { percent: u8 },
    Mic { muted: bool },
    CapsLock { on: bool },
    Bluetooth { name: String, connected: bool },
    Toast { title: String, subtitle: String },
    Notification {
        id: i64,
        app_name: String,
        title: String,
        body: String,
    },
}

pub fn start_osd_watcher(bus: EventBus, enabled: Arc<AtomicBool>, stop: Arc<AtomicBool>) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

        let mut last_vol = audio::get_master_volume();
        let mut last_mic = audio::get_mic_muted();
        let mut last_caps = (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0;
        let mut last_bt: BTreeSet<String> = radios::connected_bluetooth_devices().into_iter().collect();
        let mut bt_tick = 0u32;

        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(120));
            let active = enabled.load(Ordering::Relaxed);

            let cur_vol = audio::get_master_volume();
            if cur_vol != last_vol {
                last_vol = cur_vol;
                if active {
                    if let Some((percent, muted)) = cur_vol {
                        bus.send(AppEvent::Osd(OsdKind::Volume { percent, muted }));
                    }
                }
            }

            let cur_mic = audio::get_mic_muted();
            if cur_mic != last_mic {
                last_mic = cur_mic;
                if active {
                    if let Some(muted) = cur_mic {
                        bus.send(AppEvent::Osd(OsdKind::Mic { muted }));
                    }
                }
            }

            let cur_caps = (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0;
            if cur_caps != last_caps {
                last_caps = cur_caps;
                if active {
                    bus.send(AppEvent::Osd(OsdKind::CapsLock { on: cur_caps }));
                }
            }

            bt_tick = bt_tick.wrapping_add(1);
            if bt_tick % 20 == 0 {
                let cur_bt: BTreeSet<String> =
                    radios::connected_bluetooth_devices().into_iter().collect();
                if active {
                    for name in cur_bt.difference(&last_bt) {
                        bus.send(AppEvent::Osd(OsdKind::Bluetooth {
                            name: name.clone(),
                            connected: true,
                        }));
                    }
                    for name in last_bt.difference(&cur_bt) {
                        bus.send(AppEvent::Osd(OsdKind::Bluetooth {
                            name: name.clone(),
                            connected: false,
                        }));
                    }
                }
                last_bt = cur_bt;
            }
        }

        CoUninitialize();
    });
}
