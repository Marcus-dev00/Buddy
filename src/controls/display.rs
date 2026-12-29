//! Primary display brightness control via DDC/CI (`Win32_Devices_Display`).
//!
//! Uses high-level `GetMonitorBrightness`/`SetMonitorBrightness` with VCP `0x10` fallback,
//! respects monitor I2C settle delays after writes, and retries transient failures instead
//! of permanently latching brightness as unsupported.

use std::time::{Duration, Instant};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, GetVCPFeatureAndVCPFeatureReply, SetMonitorBrightness,
    SetVCPFeature, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};

const VCP_LUMINANCE: u8 = 0x10;
const SETTLE_AFTER_SET: Duration = Duration::from_millis(200);
const RETRY_DELAY: Duration = Duration::from_millis(60);
const FAIL_BACKOFF: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DdcMode {
    HighLevel,
    Vcp10,
}

pub struct BrightnessControl {
    mode: Option<DdcMode>,
    range: (u32, u32),
    last_percent: Option<u8>,
    last_set: Option<Instant>,
    last_fail: Option<Instant>,
}

impl Default for BrightnessControl {
    fn default() -> Self {
        Self {
            mode: None,
            range: (0, 100),
            last_percent: None,
            last_set: None,
            last_fail: None,
        }
    }
}

fn percent_from_range(cur: u32, min: u32, max: u32) -> u8 {
    if max <= min {
        return 0;
    }
    ((cur.saturating_sub(min) as f32) / ((max - min) as f32) * 100.0)
        .clamp(0.0, 100.0)
        .round() as u8
}

fn value_from_percent(percent: u8, min: u32, max: u32) -> u32 {
    if max <= min {
        return min;
    }
    min + (((percent.min(100) as f32) / 100.0) * (max - min) as f32).round() as u32
}

unsafe fn acquire_primary_monitors() -> Option<Vec<PHYSICAL_MONITOR>> {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut count = 0u32;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_err() || count == 0 {
            return None;
        }
        let mut mons = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmon, &mut mons).is_err() {
            return None;
        }
        Some(mons)
    }
}

impl BrightnessControl {
    pub fn get(&mut self) -> Option<u8> {
        if self.last_set.is_some_and(|t| t.elapsed() < SETTLE_AFTER_SET)
            && self.last_percent.is_some()
        {
            return self.last_percent;
        }
        if self.mode.is_none() && self.last_fail.is_some_and(|t| t.elapsed() < FAIL_BACKOFF) {
            return None;
        }
        self.probe_and_read()
    }

    fn probe_and_read(&mut self) -> Option<u8> {
        unsafe {
            let Some(mons) = acquire_primary_monitors() else {
                if self.mode.is_some() {
                    return self.last_percent;
                }
                self.last_fail = Some(Instant::now());
                return None;
            };

            for pm in &mons {
                let h = pm.hPhysicalMonitor;
                let mut min_b = 0u32;
                let mut cur_b = 0u32;
                let mut max_b = 100u32;
                let mut ok = GetMonitorBrightness(h, &mut min_b, &mut cur_b, &mut max_b) != 0;
                if !ok {
                    std::thread::sleep(RETRY_DELAY);
                    ok = GetMonitorBrightness(h, &mut min_b, &mut cur_b, &mut max_b) != 0;
                }
                if ok && max_b > min_b {
                    self.mode = Some(DdcMode::HighLevel);
                    self.range = (min_b, max_b);
                    let pct = percent_from_range(cur_b, min_b, max_b);
                    self.last_percent = Some(pct);
                    self.last_fail = None;
                    let _ = DestroyPhysicalMonitors(&mons);
                    return Some(pct);
                }

                let mut vcur = 0u32;
                let mut vmax = 0u32;
                if GetVCPFeatureAndVCPFeatureReply(
                    h,
                    VCP_LUMINANCE,
                    None,
                    &mut vcur,
                    Some(&mut vmax),
                ) != 0
                    && vmax > 0
                {
                    self.mode = Some(DdcMode::Vcp10);
                    self.range = (0, vmax);
                    let pct = percent_from_range(vcur, 0, vmax);
                    self.last_percent = Some(pct);
                    self.last_fail = None;
                    let _ = DestroyPhysicalMonitors(&mons);
                    return Some(pct);
                }
            }

            let _ = DestroyPhysicalMonitors(&mons);
        }

        if self.mode.is_some() {
            return self.last_percent;
        }
        self.last_fail = Some(Instant::now());
        None
    }

    pub fn set(&mut self, percent: u8) {
        let pct = percent.min(100);
        if self.mode.is_none() {
            let _ = self.probe_and_read();
            if self.mode.is_none() {
                return;
            }
        }
        let target = value_from_percent(pct, self.range.0, self.range.1);
        unsafe {
            let Some(mons) = acquire_primary_monitors() else {
                self.last_percent = Some(pct);
                self.last_set = Some(Instant::now());
                return;
            };
            for pm in &mons {
                let h = pm.hPhysicalMonitor;
                let ok = match self.mode {
                    Some(DdcMode::HighLevel) => {
                        if SetMonitorBrightness(h, target) != 0 {
                            true
                        } else {
                            SetVCPFeature(h, VCP_LUMINANCE, target) != 0
                        }
                    }
                    Some(DdcMode::Vcp10) => SetVCPFeature(h, VCP_LUMINANCE, target) != 0,
                    None => false,
                };
                if ok {
                    break;
                }
            }
            let _ = DestroyPhysicalMonitors(&mons);
        }
        self.last_percent = Some(pct);
        self.last_set = Some(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_percent_and_range_cleanly() {
        assert_eq!(percent_from_range(0, 0, 100), 0);
        assert_eq!(percent_from_range(97, 0, 100), 97);
        assert_eq!(percent_from_range(150, 50, 250), 50);
        assert_eq!(percent_from_range(10, 10, 10), 0);

        assert_eq!(value_from_percent(0, 0, 100), 0);
        assert_eq!(value_from_percent(100, 0, 100), 100);
        assert_eq!(value_from_percent(50, 20, 220), 120);
        assert_eq!(value_from_percent(150, 0, 100), 100);
    }

    #[test]
    fn get_returns_cached_percent_within_settle_window() {
        let mut bc = BrightnessControl {
            mode: Some(DdcMode::HighLevel),
            range: (0, 100),
            last_percent: Some(64),
            last_set: Some(Instant::now()),
            last_fail: None,
        };
        assert_eq!(bc.get(), Some(64));
    }
}
