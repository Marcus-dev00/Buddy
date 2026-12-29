//! Windows Night Light toggle via CloudStore `BlueLightReductionState` registry blob,
//! with graceful fallback to `ms-settings:nightlight`.

use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_READ, KEY_WRITE, REG_BINARY,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_core::{w, PCWSTR};

const STATE_KEY: PCWSTR = w!(
    r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate"
);

/// Reads whether Night Light is currently enabled from CloudStore binary `Data`.
pub fn parse_night_light_enabled(data: &[u8]) -> Option<bool> {
    if data.len() < 20 {
        return None;
    }
    Some(data[18] == 0x15)
}

/// Flips the Night Light state inside the CloudStore `Data` binary blob.
pub fn toggle_night_light_bytes(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 25 {
        return None;
    }
    let currently_on = data[18] == 0x15;
    let mut out = if currently_on {
        // Turn OFF: shorten header (0x15 -> 0x13) and remove the two enable bytes (0x10, 0x00).
        let mut v = Vec::with_capacity(data.len().saturating_sub(2));
        v.extend_from_slice(&data[..18]);
        v.push(0x13);
        v.extend_from_slice(&data[19..23]);
        if data.len() > 25 {
            v.extend_from_slice(&data[25..]);
        }
        v
    } else {
        // Turn ON: expand header (0x13 -> 0x15) and insert the two enable bytes (0x10, 0x00).
        let mut v = Vec::with_capacity(data.len() + 2);
        v.extend_from_slice(&data[..18]);
        v.push(0x15);
        v.extend_from_slice(&data[19..23]);
        v.extend_from_slice(&[0x10, 0x00]);
        if data.len() > 23 {
            v.extend_from_slice(&data[23..]);
        }
        v
    };

    // Increment CloudStore sequence timestamp bytes so Windows notices the change.
    for i in (10..15).rev() {
        if i < out.len() && out[i] != 0xFF {
            out[i] = out[i].saturating_add(1);
            break;
        }
    }
    Some(out)
}

pub fn is_enabled() -> Option<bool> {
    let bytes = read_blob()?;
    parse_night_light_enabled(&bytes)
}

pub fn toggle() {
    let updated = read_blob().and_then(|b| toggle_night_light_bytes(&b));
    if let Some(next) = updated {
        if write_blob(&next) {
            return;
        }
    }
    // Graceful fallback: open Windows Night Light settings page.
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:nightlight"),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

fn read_blob() -> Option<Vec<u8>> {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, STATE_KEY, Some(0), KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let mut kind = REG_BINARY;
        let mut size = 0u32;
        let q = RegQueryValueExW(hkey, w!("Data"), None, Some(&mut kind), None, Some(&mut size));
        if q.is_err() || kind != REG_BINARY || size == 0 || size > 4096 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let q2 = RegQueryValueExW(
            hkey,
            w!("Data"),
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        if q2.is_ok() {
            buf.truncate(size as usize);
            Some(buf)
        } else {
            None
        }
    }
}

fn write_blob(data: &[u8]) -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, STATE_KEY, Some(0), KEY_WRITE, &mut hkey).is_err() {
            return false;
        }
        let ok = RegSetValueExW(hkey, w!("Data"), Some(0), REG_BINARY, Some(data)).is_ok();
        let _ = RegCloseKey(hkey);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_light_blob_toggles_on_and_off() {
        let mut off = vec![0u8; 41];
        off[18] = 0x13;
        off[10] = 0x01;
        assert_eq!(parse_night_light_enabled(&off), Some(false));

        let on = toggle_night_light_bytes(&off).unwrap();
        assert_eq!(parse_night_light_enabled(&on), Some(true));
        assert_eq!(on.len(), off.len() + 2);
        assert_eq!(&on[23..25], &[0x10, 0x00]);

        let off_again = toggle_night_light_bytes(&on).unwrap();
        assert_eq!(parse_night_light_enabled(&off_again), Some(false));
        assert_eq!(off_again.len(), off.len());
    }
}
