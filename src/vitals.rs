//! Lightweight system vitals sampler (CPU, RAM, Network, Battery) and cached
//! IP/city-based Open-Meteo weather fetcher (zero external bloat, ~0% idle CPU).

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

use crate::events::{AppEvent, EventBus};
use crate::net::http_get_url;

#[derive(Clone, Debug, Default)]
pub struct SystemVitals {
    pub cpu_percent: u8,
    pub ram_percent: u8,
    pub net_down_bps: u64,
    pub net_up_bps: u64,
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
}

pub struct VitalsSampler {
    prev_cpu: Option<(u64, u64, u64)>,
    prev_net: Option<(u64, u64, Instant)>,
    has_battery: bool,
    last_cpu_pct: u8,
    last_net_down: u64,
    last_net_up: u64,
}

impl Default for VitalsSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl VitalsSampler {
    pub fn new() -> Self {
        let (has_battery, _, _) = read_battery();
        let prev_cpu = read_cpu_ticks();
        let prev_net = read_net_octets().map(|(r, t)| (r, t, Instant::now()));
        Self {
            prev_cpu,
            prev_net,
            has_battery,
            last_cpu_pct: 0,
            last_net_down: 0,
            last_net_up: 0,
        }
    }

    pub fn has_battery(&self) -> bool {
        self.has_battery
    }

    pub fn sample(&mut self) -> SystemVitals {
        if let Some((idle, kernel, user)) = read_cpu_ticks() {
            if let Some((pi, pk, pu)) = self.prev_cpu {
                let di = idle.saturating_sub(pi);
                let dk = kernel.saturating_sub(pk);
                let du = user.saturating_sub(pu);
                let total = dk.saturating_add(du);
                if total > 0 {
                    let busy = total.saturating_sub(di);
                    self.last_cpu_pct = ((busy.saturating_mul(100)) / total).min(100) as u8;
                }
            }
            self.prev_cpu = Some((idle, kernel, user));
        }

        let ram_percent = read_ram_percent();

        let now = Instant::now();
        if let Some((rx, tx)) = read_net_octets() {
            if let Some((prx, ptx, prev_t)) = self.prev_net {
                let dt = now.duration_since(prev_t).as_secs_f64();
                if dt >= 0.4 {
                    self.last_net_down = (rx.saturating_sub(prx) as f64 / dt).round() as u64;
                    self.last_net_up = (tx.saturating_sub(ptx) as f64 / dt).round() as u64;
                    self.prev_net = Some((rx, tx, now));
                }
            } else {
                self.prev_net = Some((rx, tx, now));
            }
        }

        let (has_battery, battery_percent, battery_charging) = read_battery();
        self.has_battery = has_battery;

        SystemVitals {
            cpu_percent: self.last_cpu_pct,
            ram_percent,
            net_down_bps: self.last_net_down,
            net_up_bps: self.last_net_up,
            battery_percent,
            battery_charging,
        }
    }
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_cpu_ticks() -> Option<(u64, u64, u64)> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
    }
    Some((ft_to_u64(idle), ft_to_u64(kernel), ft_to_u64(user)))
}

fn read_ram_percent() -> u8 {
    let mut mem = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe {
        if GlobalMemoryStatusEx(&mut mem).is_ok() {
            mem.dwMemoryLoad.min(100) as u8
        } else {
            0
        }
    }
}

fn read_battery() -> (bool, Option<u8>, bool) {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe {
        if GetSystemPowerStatus(&mut s).is_err() {
            return (false, None, false);
        }
    }
    let has_battery = (s.BatteryFlag & 128) == 0 && s.BatteryLifePercent <= 100;
    let pct = if has_battery {
        Some(s.BatteryLifePercent)
    } else {
        None
    };
    let charging = s.ACLineStatus == 1 || (s.BatteryFlag & 8) != 0;
    (has_battery, pct, charging)
}

fn read_net_octets() -> Option<(u64, u64)> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    unsafe {
        let err = GetIfTable2(&mut table);
        if err.is_err() || table.is_null() {
            return None;
        }
        let count = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), count);

        let mut hw_rx = 0u64;
        let mut hw_tx = 0u64;
        let mut hw_found = false;
        let mut all_rx = 0u64;
        let mut all_tx = 0u64;

        for row in rows {
            if row.OperStatus != IfOperStatusUp {
                continue;
            }
            // Skip loopback (24) and tunnel (131) interfaces
            if row.Type == 24 || row.Type == 131 {
                continue;
            }
            all_rx = all_rx.saturating_add(row.InOctets);
            all_tx = all_tx.saturating_add(row.OutOctets);
            if (row.InterfaceAndOperStatusFlags._bitfield & 0x01) != 0 {
                hw_found = true;
                hw_rx = hw_rx.saturating_add(row.InOctets);
                hw_tx = hw_tx.saturating_add(row.OutOctets);
            }
        }

        FreeMibTable(table as *const _);
        if hw_found {
            Some((hw_rx, hw_tx))
        } else {
            Some((all_rx, all_tx))
        }
    }
}

pub fn format_speed(bps: u64) -> String {
    if bps < 1024 {
        "0K".into()
    } else if bps < 1000 * 1024 {
        format!("{}K", (bps as f64 / 1024.0).round() as u64)
    } else if bps < 10 * 1024 * 1024 {
        format!("{:.1}M", bps as f64 / (1024.0 * 1024.0))
    } else if bps < 1000 * 1024 * 1024 {
        format!("{}M", (bps as f64 / (1024.0 * 1024.0)).round() as u64)
    } else {
        format!("{:.1}G", bps as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherKind {
    ClearDay,
    ClearNight,
    PartlyCloudy,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Thunder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeatherSnapshot {
    pub temp_c: i32,
    pub kind: WeatherKind,
    pub city: String,
    pub wmo_code: u8,
    pub fetched_at_ms: u64,
}

pub fn map_wmo_code(code: u8, is_day: bool) -> (WeatherKind, &'static str, &'static str) {
    match code {
        0 => (
            if is_day {
                WeatherKind::ClearDay
            } else {
                WeatherKind::ClearNight
            },
            "晴",
            "Clear",
        ),
        1 | 2 => (WeatherKind::PartlyCloudy, "多云", "Cloudy"),
        3 => (WeatherKind::Cloudy, "阴", "Overcast"),
        45 | 48 => (WeatherKind::Fog, "雾", "Fog"),
        51 | 53 | 55 | 56 | 57 => (WeatherKind::Rain, "毛毛雨", "Drizzle"),
        61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => (WeatherKind::Rain, "雨", "Rain"),
        71 | 73 | 75 | 77 | 85 | 86 => (WeatherKind::Snow, "雪", "Snow"),
        95 | 96 | 99 => (WeatherKind::Thunder, "雷雨", "Storm"),
        _ => (WeatherKind::Cloudy, "多云", "Cloudy"),
    }
}

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn url_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{b:02X}"));
            }
        }
    }
    out
}

pub fn parse_open_meteo_current(body: &[u8], city: String, fetched_at_ms: u64) -> Result<WeatherSnapshot, String> {
    let val: Value = serde_json::from_slice(body).map_err(|e| format!("weather json: {e}"))?;
    let cur = val.get("current").ok_or("missing current weather")?;
    let temp = cur
        .get("temperature_2m")
        .and_then(|v| v.as_f64())
        .ok_or("missing temperature_2m")?
        .round() as i32;
    let wmo_code = cur
        .get("weather_code")
        .and_then(|v| v.as_u64())
        .unwrap_or(3)
        .min(255) as u8;
    let is_day = cur
        .get("is_day")
        .and_then(|v| v.as_u64())
        .map(|d| d != 0)
        .unwrap_or(true);
    let (kind, _, _) = map_wmo_code(wmo_code, is_day);
    Ok(WeatherSnapshot {
        temp_c: temp,
        kind,
        city,
        wmo_code,
        fetched_at_ms,
    })
}

fn resolve_location(city_override: &str) -> Result<(f64, f64, String), String> {
    let trimmed = city_override.trim();
    if !trimmed.is_empty() {
        let q = url_encode_component(trimmed);
        let url = format!("https://geocoding-api.open-meteo.com/v1/search?name={q}&count=1&language=zh");
        let (status, body) = http_get_url(&url, &[], 64 * 1024)?;
        if status >= 400 {
            return Err(format!("geocoding HTTP {status}"));
        }
        let val: Value = serde_json::from_slice(&body).map_err(|e| format!("geocoding json: {e}"))?;
        let first = val
            .get("results")
            .and_then(|r| r.as_array())
            .and_then(|a| a.first())
            .ok_or("city not found")?;
        let lat = first.get("latitude").and_then(|v| v.as_f64()).ok_or("missing lat")?;
        let lon = first.get("longitude").and_then(|v| v.as_f64()).ok_or("missing lon")?;
        let name = first
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(trimmed)
            .to_string();
        return Ok((lat, lon, name));
    }

    if let Ok((status, body)) = http_get_url("https://ipwho.is/", &[], 32 * 1024) {
        if status < 400 {
            if let Ok(val) = serde_json::from_slice::<Value>(&body) {
                let ok = val.get("success").and_then(|v| v.as_bool()).unwrap_or(true);
                if ok {
                    if let (Some(lat), Some(lon)) = (
                        val.get("latitude").and_then(|v| v.as_f64()),
                        val.get("longitude").and_then(|v| v.as_f64()),
                    ) {
                        let city = val
                            .get("city")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        return Ok((lat, lon, city));
                    }
                }
            }
        }
    }

    let (status, body) = http_get_url("https://get.geojs.io/v1/ip/geo.json", &[], 32 * 1024)?;
    if status >= 400 {
        return Err(format!("geojs HTTP {status}"));
    }
    let val: Value = serde_json::from_slice(&body).map_err(|e| format!("geojs json: {e}"))?;
    let lat = val
        .get("latitude")
        .and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()))
        .ok_or("geojs missing lat")?;
    let lon = val
        .get("longitude")
        .and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()))
        .ok_or("geojs missing lon")?;
    let city = val
        .get("city")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    Ok((lat, lon, city))
}

pub fn fetch_weather_async(city_override: String, bus: EventBus) {
    std::thread::spawn(move || {
        let res = (|| -> Result<WeatherSnapshot, String> {
            let (lat, lon, city) = resolve_location(&city_override)?;
            let url = format!(
                "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,weather_code,is_day&timezone=auto"
            );
            let (status, body) = http_get_url(&url, &[], 64 * 1024)?;
            if status >= 400 {
                return Err(format!("weather HTTP {status}"));
            }
            parse_open_meteo_current(&body, city, now_epoch_ms())
        })();
        bus.send(AppEvent::WeatherUpdated(res));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_speed_is_compact_and_accurate() {
        assert_eq!(format_speed(0), "0K");
        assert_eq!(format_speed(512), "0K");
        assert_eq!(format_speed(1024), "1K");
        assert_eq!(format_speed(512 * 1024), "512K");
        assert_eq!(format_speed(2 * 1024 * 1024 + 512 * 1024), "2.5M");
        assert_eq!(format_speed(18 * 1024 * 1024), "18M");
        assert_eq!(format_speed(1536 * 1024 * 1024), "1.5G");
    }

    #[test]
    fn wmo_codes_map_day_night_and_precipitation() {
        assert_eq!(map_wmo_code(0, true).0, WeatherKind::ClearDay);
        assert_eq!(map_wmo_code(0, false).0, WeatherKind::ClearNight);
        assert_eq!(map_wmo_code(2, true).0, WeatherKind::PartlyCloudy);
        assert_eq!(map_wmo_code(3, true).0, WeatherKind::Cloudy);
        assert_eq!(map_wmo_code(45, true).0, WeatherKind::Fog);
        assert_eq!(map_wmo_code(61, true).0, WeatherKind::Rain);
        assert_eq!(map_wmo_code(73, false).0, WeatherKind::Snow);
        assert_eq!(map_wmo_code(95, true).0, WeatherKind::Thunder);
    }

    #[test]
    fn parse_open_meteo_current_extracts_fields() {
        let json = br#"{"current":{"temperature_2m":23.6,"weather_code":0,"is_day":0}}"#;
        let snap = parse_open_meteo_current(json, "Tokyo".into(), 12345).unwrap();
        assert_eq!(snap.temp_c, 24);
        assert_eq!(snap.kind, WeatherKind::ClearNight);
        assert_eq!(snap.city, "Tokyo");
        assert_eq!(snap.wmo_code, 0);
        assert_eq!(snap.fetched_at_ms, 12345);
    }
}
