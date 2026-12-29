//! Primary display brightness control via DDC/CI (`Win32_Devices_Display`).
//! Caches unsupported state after the first failed probe so monitors never stall or flicker.

use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};

#[derive(Default)]
pub struct BrightnessControl {
    supported: Option<bool>,
}

impl BrightnessControl {
    pub fn get(&mut self) -> Option<u8> {
        if self.supported == Some(false) {
            return None;
        }
        unsafe {
            let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut count = 0u32;
            if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_err() || count == 0 {
                self.supported = Some(false);
                return None;
            }
            let mut mons = vec![PHYSICAL_MONITOR::default(); count as usize];
            if GetPhysicalMonitorsFromHMONITOR(hmon, &mut mons).is_err() {
                self.supported = Some(false);
                return None;
            }
            let mut min_b = 0u32;
            let mut cur_b = 0u32;
            let mut max_b = 100u32;
            let ok = GetMonitorBrightness(mons[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b) != 0;
            let _ = DestroyPhysicalMonitors(&mons);
            if !ok || max_b <= min_b {
                self.supported = Some(false);
                return None;
            }
            self.supported = Some(true);
            let pct = ((cur_b.saturating_sub(min_b) as f32) / ((max_b - min_b) as f32) * 100.0)
                .clamp(0.0, 100.0)
                .round() as u8;
            Some(pct)
        }
    }

    pub fn set(&mut self, percent: u8) {
        if self.supported == Some(false) {
            return;
        }
        unsafe {
            let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut count = 0u32;
            if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_err() || count == 0 {
                self.supported = Some(false);
                return;
            }
            let mut mons = vec![PHYSICAL_MONITOR::default(); count as usize];
            if GetPhysicalMonitorsFromHMONITOR(hmon, &mut mons).is_err() {
                self.supported = Some(false);
                return;
            }
            let mut min_b = 0u32;
            let mut cur_b = 0u32;
            let mut max_b = 100u32;
            if GetMonitorBrightness(mons[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b) != 0
                && max_b > min_b
            {
                let target = min_b
                    + (((percent.min(100) as f32) / 100.0) * (max_b - min_b) as f32).round() as u32;
                let _ = SetMonitorBrightness(mons[0].hPhysicalMonitor, target);
                self.supported = Some(true);
            } else {
                self.supported = Some(false);
            }
            let _ = DestroyPhysicalMonitors(&mons);
        }
    }
}
