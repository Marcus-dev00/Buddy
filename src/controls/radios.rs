//! Wi-Fi & Bluetooth radio toggles (`Windows.Devices.Radios`) and connected BT device listing.

use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Devices::Bluetooth::{
    BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindNextDevice,
    BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RadioAvailability {
    pub supported: bool,
    pub on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioTarget {
    WiFi,
    Bluetooth,
}

fn target_kind(t: RadioTarget) -> RadioKind {
    match t {
        RadioTarget::WiFi => RadioKind::WiFi,
        RadioTarget::Bluetooth => RadioKind::Bluetooth,
    }
}

pub fn query_wifi_and_bluetooth() -> (RadioAvailability, RadioAvailability) {
    let mut wifi = RadioAvailability::default();
    let mut bt = RadioAvailability::default();
    let Ok(op) = Radio::GetRadiosAsync() else {
        return (wifi, bt);
    };
    let Ok(list) = op.join() else {
        return (wifi, bt);
    };
    let count = list.Size().unwrap_or(0);
    for i in 0..count {
        if let Ok(radio) = list.GetAt(i) {
            match radio.Kind().ok() {
                Some(RadioKind::WiFi) => {
                    wifi = RadioAvailability {
                        supported: true,
                        on: radio.State().ok() == Some(RadioState::On),
                    };
                }
                Some(RadioKind::Bluetooth) => {
                    bt = RadioAvailability {
                        supported: true,
                        on: radio.State().ok() == Some(RadioState::On),
                    };
                }
                _ => {}
            }
        }
    }
    (wifi, bt)
}

pub fn query_radio(target: RadioTarget) -> RadioAvailability {
    let want = target_kind(target);
    let Ok(op) = Radio::GetRadiosAsync() else {
        return RadioAvailability::default();
    };
    let Ok(list) = op.join() else {
        return RadioAvailability::default();
    };
    let count = list.Size().unwrap_or(0);
    for i in 0..count {
        if let Ok(radio) = list.GetAt(i) {
            if radio.Kind().ok() == Some(want) {
                let on = radio.State().ok() == Some(RadioState::On);
                return RadioAvailability { supported: true, on };
            }
        }
    }
    RadioAvailability::default()
}

pub fn set_radio(target: RadioTarget, enable: bool) {
    let want = target_kind(target);
    let Ok(op) = Radio::GetRadiosAsync() else { return };
    let Ok(list) = op.join() else { return };
    let count = list.Size().unwrap_or(0);
    let state = if enable {
        RadioState::On
    } else {
        RadioState::Off
    };
    for i in 0..count {
        if let Ok(radio) = list.GetAt(i) {
            if radio.Kind().ok() == Some(want) {
                if let Ok(set_op) = radio.SetStateAsync(state) {
                    let _ = set_op.join();
                }
                break;
            }
        }
    }
}

/// Lists currently connected Bluetooth device names without triggering an active inquiry scan.
pub fn connected_bluetooth_devices() -> Vec<String> {
    let mut names = Vec::new();
    let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: false.into(),
        fReturnRemembered: false.into(),
        fReturnUnknown: false.into(),
        fReturnConnected: true.into(),
        fIssueInquiry: false.into(),
        cTimeoutMultiplier: 0,
        hRadio: Default::default(),
    };
    let mut info = BLUETOOTH_DEVICE_INFO {
        dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let Ok(hfind) = BluetoothFindFirstDevice(&params, &mut info) else {
            return names;
        };
        loop {
            let end = info
                .szName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szName.len());
            if end > 0 {
                names.push(String::from_utf16_lossy(&info.szName[..end]));
            }
            if BluetoothFindNextDevice(hfind, &mut info).is_err() {
                break;
            }
        }
        let _ = BluetoothFindDeviceClose(hfind);
    }
    names
}
