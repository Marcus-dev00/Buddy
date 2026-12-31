//! Adaptive WASAPI loopback envelope watcher for Buddy Eyes music pulse & equalizer.
//! Uses Auto-Gain Control (AGC) + beat onset emphasis so quiet system volume still feels
//! lively, supports Float32/PCM16/PCM24/PCM32, and automatically re-binds whenever the
//! default audio output device changes. Sleeps with ~0% CPU whenever `active` is false.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};
use windows_core::PWSTR;

use crate::events::{AppEvent, EventBus};

const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: [u8; 16] = [
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SampleFormat {
    Float32,
    Pcm16,
    Pcm24,
    Pcm32,
}

/// Pure, unit-testable adaptive AGC + beat onset envelope tracker.
#[derive(Clone, Debug)]
pub struct RhythmEnvelope {
    peak: f32,
    avg_rms: f32,
    smooth: f32,
}

impl Default for RhythmEnvelope {
    fn default() -> Self {
        Self {
            peak: 0.02,
            avg_rms: 0.0,
            smooth: 0.0,
        }
    }
}

impl RhythmEnvelope {
    pub fn reset(&mut self) {
        self.peak = 0.02;
        self.avg_rms = 0.0;
        self.smooth = 0.0;
    }

    pub fn tick_rms(&mut self, rms: f32) -> f32 {
        if rms < 0.0012 {
            self.smooth *= 0.72;
            self.avg_rms *= 0.85;
            if self.smooth < 0.01 {
                self.smooth = 0.0;
            }
            return self.smooth;
        }
        self.peak = (self.peak * 0.986).max(rms).max(0.008);
        let norm = (rms / self.peak).clamp(0.0, 1.0);
        // Compute onset against the slow RMS baseline before updating it so drum kicks pop sharply.
        let onset = if self.avg_rms > 0.0005 {
            ((rms - self.avg_rms) / self.avg_rms.max(0.004)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.avg_rms = self.avg_rms * 0.86 + rms * 0.14;
        let target = (norm * 0.44 + onset * 0.72).clamp(0.0, 1.0);
        let blend = if target > self.smooth { 0.68 } else { 0.28 };
        self.smooth = (self.smooth + (target - self.smooth) * blend).clamp(0.0, 1.0);
        self.smooth
    }

    /// Gentle decay for a single empty loopback poll (inter-packet jitter).
    pub fn tick_empty(&mut self) -> f32 {
        self.smooth *= 0.88;
        if self.smooth < 0.01 {
            self.smooth = 0.0;
        }
        self.smooth
    }
}

unsafe fn pwstr_to_string_and_free(ptr: PWSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let s = unsafe { ptr.to_string().unwrap_or_default() };
    unsafe { CoTaskMemFree(Some(ptr.0 as *const _)) };
    s
}

unsafe fn query_default_render_id(enumerator: &IMMDeviceEnumerator) -> Option<String> {
    let dev = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()? };
    let id = unsafe { dev.GetId().ok()? };
    Some(unsafe { pwstr_to_string_and_free(id) })
}

unsafe fn detect_sample_format(pwfx: *const WAVEFORMATEX) -> Option<(usize, SampleFormat)> {
    let wfx = unsafe { *pwfx };
    let channels = (wfx.nChannels as usize).max(1);
    let bits = wfx.wBitsPerSample;
    let is_float = if wfx.wFormatTag == 3 {
        bits == 32
    } else if wfx.wFormatTag == 0xFFFE && wfx.cbSize >= 22 {
        let sub_ptr = unsafe { (pwfx as *const u8).add(24) };
        let sub_bytes = unsafe { std::slice::from_raw_parts(sub_ptr, 16) };
        bits == 32 && sub_bytes == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
    } else {
        false
    };

    let fmt = if is_float {
        SampleFormat::Float32
    } else {
        match bits {
            16 => SampleFormat::Pcm16,
            24 => SampleFormat::Pcm24,
            32 => SampleFormat::Pcm32,
            _ => return None,
        }
    };
    Some((channels, fmt))
}

unsafe fn open_loopback_capture(
    enumerator: &IMMDeviceEnumerator,
) -> Option<(String, IAudioClient, IAudioCaptureClient, usize, SampleFormat)> {
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()? };
    let dev_id = unsafe { device.GetId().ok().map(|p| pwstr_to_string_and_free(p))? };
    let audio_client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None).ok()? };
    let pwfx = unsafe { audio_client.GetMixFormat().ok()? };
    let fmt_info = unsafe { detect_sample_format(pwfx) };
    let init_ok = fmt_info.is_some()
        && unsafe {
            audio_client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK,
                    1_000_000,
                    0,
                    pwfx as *const WAVEFORMATEX,
                    None,
                )
                .is_ok()
        };
    unsafe { CoTaskMemFree(Some(pwfx as *const _)) };
    let (channels, sample_fmt) = fmt_info?;
    if !init_ok {
        return None;
    }
    let cap: IAudioCaptureClient = unsafe { audio_client.GetService().ok()? };
    Some((dev_id, audio_client, cap, channels, sample_fmt))
}

pub fn start_rhythm_worker(bus: EventBus, active: Arc<AtomicBool>, stop: Arc<AtomicBool>) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(enumerator): windows_core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            CoUninitialize();
            return;
        };

        let mut capture: Option<(String, IAudioClient, IAudioCaptureClient, usize, SampleFormat)> =
            None;
        let mut running = false;
        let mut envelope = RhythmEnvelope::default();
        let mut last_sent = 0.0f32;
        let mut ticks_since_dev_check = 0u32;

        while !stop.load(Ordering::Relaxed) {
            if !active.load(Ordering::Relaxed) {
                if running {
                    if let Some((_, ref client, _, _, _)) = capture {
                        let _ = client.Stop();
                    }
                    running = false;
                }
                if last_sent > 0.005 {
                    last_sent = 0.0;
                    envelope.reset();
                    bus.send(AppEvent::RhythmLevel(0.0));
                }
                std::thread::sleep(Duration::from_millis(240));
                continue;
            }

            // Re-check default output endpoint roughly every 1s so headphone/speaker switches auto-bind.
            ticks_since_dev_check = ticks_since_dev_check.wrapping_add(1);
            if capture.is_none() || ticks_since_dev_check >= 30 {
                ticks_since_dev_check = 0;
                let cur_id = query_default_render_id(&enumerator);
                let need_reopen = match (&capture, &cur_id) {
                    (None, _) => true,
                    (Some((active_id, _, _, _, _)), Some(now_id)) => active_id != now_id,
                    _ => false,
                };
                if need_reopen {
                    if running {
                        if let Some((_, ref client, _, _, _)) = capture {
                            let _ = client.Stop();
                        }
                        running = false;
                    }
                    capture = open_loopback_capture(&enumerator);
                    envelope.reset();
                }
            }

            let Some((_, ref audio_client, ref cap, channels, sample_fmt)) = capture else {
                std::thread::sleep(Duration::from_millis(400));
                continue;
            };

            if !running {
                if audio_client.Start().is_err() {
                    capture = None;
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                }
                running = true;
            }

            let mut sum_sq = 0.0f32;
            let mut count = 0usize;
            let mut packets_read = 0u32;
            let mut dev_err = false;
            loop {
                let pkt = match cap.GetNextPacketSize() {
                    Ok(p) => p,
                    Err(_) => {
                        dev_err = true;
                        break;
                    }
                };
                if pkt == 0 {
                    break;
                }
                let mut ptr = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                if cap
                    .GetBuffer(&mut ptr, &mut frames, &mut flags, None, None)
                    .is_ok()
                {
                    packets_read += 1;
                    if !ptr.is_null() && frames > 0 && (flags & 0x2) == 0 {
                        let total = (frames as usize) * channels;
                        match sample_fmt {
                            SampleFormat::Float32 => {
                                let s = std::slice::from_raw_parts(ptr as *const f32, total);
                                for v in s {
                                    sum_sq += v * v;
                                }
                                count += total;
                            }
                            SampleFormat::Pcm16 => {
                                let s = std::slice::from_raw_parts(ptr as *const i16, total);
                                for &v in s {
                                    let f = v as f32 / 32_768.0;
                                    sum_sq += f * f;
                                }
                                count += total;
                            }
                            SampleFormat::Pcm24 => {
                                let bytes =
                                    std::slice::from_raw_parts(ptr as *const u8, total * 3);
                                for ch in bytes.chunks_exact(3) {
                                    let raw = ((ch[0] as i32) << 8)
                                        | ((ch[1] as i32) << 16)
                                        | ((ch[2] as i32) << 24);
                                    let f = (raw >> 8) as f32 / 8_388_608.0;
                                    sum_sq += f * f;
                                }
                                count += total;
                            }
                            SampleFormat::Pcm32 => {
                                let s = std::slice::from_raw_parts(ptr as *const i32, total);
                                for &v in s {
                                    let f = v as f32 / 2_147_483_648.0;
                                    sum_sq += f * f;
                                }
                                count += total;
                            }
                        }
                    }
                    let _ = cap.ReleaseBuffer(frames);
                } else {
                    dev_err = true;
                    break;
                }
            }

            if dev_err {
                let _ = audio_client.Stop();
                running = false;
                capture = None;
                std::thread::sleep(Duration::from_millis(120));
                continue;
            }

            let val = if packets_read == 0 {
                envelope.tick_empty()
            } else {
                let rms = if count > 0 {
                    (sum_sq / count as f32).sqrt()
                } else {
                    0.0
                };
                envelope.tick_rms(rms)
            };

            if (val - last_sent).abs() > 0.018 || (val == 0.0 && last_sent != 0.0) {
                last_sent = val;
                bus.send(AppEvent::RhythmLevel(val));
            }
            std::thread::sleep(Duration::from_millis(33));
        }

        if running {
            if let Some((_, ref client, _, _, _)) = capture {
                let _ = client.Stop();
            }
        }
        CoUninitialize();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agc_lifts_quiet_audio_and_emphasizes_beats() {
        let mut env = RhythmEnvelope::default();
        // Low Windows volume (~0.015 RMS) should still drive lively mid-to-high energy.
        let mut steady = 0.0f32;
        for _ in 0..16 {
            steady = env.tick_rms(0.015);
        }
        assert!(
            steady > 0.40 && steady <= 1.0,
            "quiet audio should reach lively energy via AGC, got {steady}"
        );

        // Sudden beat transient punches cleanly above steady level.
        let punch = env.tick_rms(0.036);
        assert!(
            punch > steady + 0.12,
            "beat onset should punch above steady level ({steady} -> {punch})"
        );
    }

    #[test]
    fn silence_decays_cleanly_to_zero() {
        let mut env = RhythmEnvelope::default();
        for _ in 0..10 {
            env.tick_rms(0.08);
        }
        let mut last = 1.0f32;
        for _ in 0..24 {
            last = env.tick_rms(0.0);
        }
        assert_eq!(last, 0.0);
    }
}
