//! Optional ultra-light WASAPI loopback envelope watcher for Buddy Eyes music pulse.
//! Sleeps silently with ~0% CPU whenever `active` is false.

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

use crate::events::{AppEvent, EventBus};

pub fn start_rhythm_worker(bus: EventBus, active: Arc<AtomicBool>, stop: Arc<AtomicBool>) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(enumerator): windows_core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            CoUninitialize();
            return;
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            CoUninitialize();
            return;
        };
        let Ok(audio_client): windows_core::Result<IAudioClient> = device.Activate(CLSCTX_ALL, None)
        else {
            CoUninitialize();
            return;
        };
        let Ok(pwfx) = audio_client.GetMixFormat() else {
            CoUninitialize();
            return;
        };
        let wfx = *pwfx;
        let channels = (wfx.nChannels as usize).max(1);
        let bits = wfx.wBitsPerSample;
        let is_float = wfx.wFormatTag == 3 || (wfx.wFormatTag == 0xFFFE && bits == 32);

        let init_ok = audio_client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                1_000_000,
                0,
                pwfx as *const WAVEFORMATEX,
                None,
            )
            .is_ok();
        CoTaskMemFree(Some(pwfx as *const _));
        if !init_ok {
            CoUninitialize();
            return;
        }
        let Ok(cap): windows_core::Result<IAudioCaptureClient> = audio_client.GetService() else {
            CoUninitialize();
            return;
        };

        let mut running = false;
        let mut smooth = 0.0f32;
        let mut last_sent = 0.0f32;

        while !stop.load(Ordering::Relaxed) {
            if !active.load(Ordering::Relaxed) {
                if running {
                    let _ = audio_client.Stop();
                    running = false;
                    if last_sent > 0.01 {
                        last_sent = 0.0;
                        smooth = 0.0;
                        bus.send(AppEvent::RhythmLevel(0.0));
                    }
                }
                std::thread::sleep(Duration::from_millis(260));
                continue;
            }
            if !running {
                let _ = audio_client.Start();
                running = true;
            }

            let mut sum_sq = 0.0f32;
            let mut count = 0usize;
            while let Ok(pkt) = cap.GetNextPacketSize() {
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
                    if !ptr.is_null() && frames > 0 && (flags & 0x2) == 0 {
                        let total = (frames as usize) * channels;
                        if is_float && bits == 32 {
                            let s = std::slice::from_raw_parts(ptr as *const f32, total);
                            for v in s {
                                sum_sq += v * v;
                            }
                            count += total;
                        } else if bits == 16 {
                            let s = std::slice::from_raw_parts(ptr as *const i16, total);
                            for &v in s {
                                let f = v as f32 / 32768.0;
                                sum_sq += f * f;
                            }
                            count += total;
                        }
                    }
                    let _ = cap.ReleaseBuffer(frames);
                } else {
                    break;
                }
            }

            let rms = if count > 0 {
                (sum_sq / count as f32).sqrt()
            } else {
                0.0
            };
            let norm = (rms * 4.2).clamp(0.0, 1.0);
            smooth = smooth * 0.62 + norm * 0.38;
            if (smooth - last_sent).abs() > 0.04 {
                last_sent = smooth;
                bus.send(AppEvent::RhythmLevel(smooth));
            }
            std::thread::sleep(Duration::from_millis(45));
        }

        if running {
            let _ = audio_client.Stop();
        }
        CoUninitialize();
    });
}
