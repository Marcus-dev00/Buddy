//! Windows SMTC (`GlobalSystemMediaTransportControls`) multi-player monitor & controller.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

use crate::events::{AppEvent, EventBus};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerSummary {
    pub index: usize,
    pub name: String,
    pub playing: bool,
}

#[derive(Clone, Debug)]
pub struct CoverBitmap {
    pub width: u32,
    pub height: u32,
    /// Premultiplied 32-bit BGRA pixels (ready for Direct2D `CreateBitmap`).
    pub bgra: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct MusicSnapshot {
    pub sessions: Vec<PlayerSummary>,
    pub active_index: usize,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub can_seek: bool,
    pub can_prev: bool,
    pub can_next: bool,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub timeline_updated_epoch_ms: u64,
    #[allow(dead_code)]
    pub cover_key: String,
    pub cover: Option<CoverBitmap>,
    pub app_id: String,
}

impl MusicSnapshot {
    pub fn has_track(&self) -> bool {
        !self.title.trim().is_empty()
    }

    pub fn track_key(&self) -> String {
        format!("{}|{}|{}", self.app_id, self.artist, self.title)
    }

    pub fn interpolated_pos_ms(&self, now_epoch_ms: u64) -> u64 {
        let pos = if self.playing && now_epoch_ms >= self.timeline_updated_epoch_ms {
            self.position_ms
                .saturating_add(now_epoch_ms - self.timeline_updated_epoch_ms)
        } else {
            self.position_ms
        };
        if self.duration_ms > 0 {
            pos.min(self.duration_ms)
        } else {
            pos
        }
    }
}

pub enum MusicAction {
    PlayPause,
    Next,
    Prev,
    SeekMs(u64),
    SelectSession(usize),
    Shutdown,
}

pub struct MusicController {
    tx: Sender<MusicAction>,
}

impl MusicController {
    pub fn start(bus: EventBus) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || worker_loop(rx, bus));
        Self { tx }
    }

    pub fn send(&self, action: MusicAction) {
        let _ = self.tx.send(action);
    }
}

impl Drop for MusicController {
    fn drop(&mut self) {
        let _ = self.tx.send(MusicAction::Shutdown);
    }
}

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn friendly_app_name(app_id: &str) -> String {
    let lower = app_id.to_ascii_lowercase();
    if lower.contains("spotify") {
        "Spotify".into()
    } else if lower.contains("cloudmusic") || lower.contains("netease") {
        "NetEase".into()
    } else if lower.contains("qqmusic") {
        "QQ Music".into()
    } else if lower.contains("kugou") {
        "KuGou".into()
    } else if lower.contains("chrome") {
        "Chrome".into()
    } else if lower.contains("msedge") || lower.contains("edge") {
        "Edge".into()
    } else if lower.contains("firefox") {
        "Firefox".into()
    } else if lower.contains("potplayer") {
        "PotPlayer".into()
    } else if lower.contains("vlc") {
        "VLC".into()
    } else if lower.contains("applemusic") || lower.contains("itunes") {
        "Apple Music".into()
    } else {
        let tail = app_id
            .rsplit(['\\', '/', '!'])
            .next()
            .unwrap_or(app_id)
            .trim_end_matches(".exe")
            .trim_end_matches(".EXE");
        if tail.is_empty() {
            "Media".into()
        } else {
            tail.chars().take(16).collect()
        }
    }
}

const FILETIME_UNIX_EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;

#[derive(Clone, Debug, Default)]
pub(crate) struct TimelineAnchor {
    pub track_key: String,
    pub raw_pos_ms: u64,
    pub playing: bool,
    pub anchor_epoch_ms: u64,
}

/// Converts a WinRT `Foundation::DateTime.UniversalTime` (100ns ticks since 1601-01-01 UTC)
/// to Unix epoch milliseconds.
pub(crate) fn winrt_datetime_to_unix_ms(universal_time_100ns: i64) -> Option<u64> {
    let unix_100ns = universal_time_100ns.checked_sub(FILETIME_UNIX_EPOCH_DIFF_100NS)?;
    if unix_100ns <= 0 {
        return None;
    }
    Some((unix_100ns / 10_000) as u64)
}

/// Resolves the authoritative Unix epoch ms corresponding to SMTC's reported `raw_pos_ms`.
///
/// Windows SMTC only snapshots `Position` on play/pause/seek events and provides `LastUpdatedTime`
/// for real-time interpolation. Overwriting `timeline_updated_epoch_ms` with `now_ms` on every
/// poll freezes the progress bar and breaks synced lyrics!
pub(crate) fn resolve_timeline_epoch_ms(
    winrt_updated_ms: Option<u64>,
    now_ms: u64,
    duration_ms: u64,
    playing: bool,
    track_key: &str,
    raw_pos_ms: u64,
    anchor: &mut TimelineAnchor,
) -> u64 {
    const MIN_VALID_UNIX_MS: u64 = 1_577_836_800_000; // 2020-01-01 UTC

    if let Some(u) = winrt_updated_ms {
        let sane_bounds = u >= MIN_VALID_UNIX_MS && u <= now_ms.saturating_add(5_000);
        let not_stale = if playing && duration_ms > 0 {
            raw_pos_ms.saturating_add(now_ms.saturating_sub(u)) <= duration_ms.saturating_add(3_000)
        } else {
            now_ms.saturating_sub(u) <= 600_000
        };
        if sane_bounds && not_stale {
            anchor.track_key = track_key.to_string();
            anchor.raw_pos_ms = raw_pos_ms;
            anchor.playing = playing;
            anchor.anchor_epoch_ms = u;
            return u;
        }
    }

    // Fallback for players that report `LastUpdatedTime == 0` or leave it stale after a pause:
    // preserve our previous anchor while the same track keeps playing at the same snapshot pos.
    if playing
        && anchor.playing
        && anchor.track_key == track_key
        && anchor.raw_pos_ms == raw_pos_ms
        && anchor.anchor_epoch_ms > 0
    {
        return anchor.anchor_epoch_ms;
    }

    anchor.track_key = track_key.to_string();
    anchor.raw_pos_ms = raw_pos_ms;
    anchor.playing = playing;
    anchor.anchor_epoch_ms = now_ms;
    now_ms
}

fn worker_loop(rx: Receiver<MusicAction>, bus: EventBus) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()
        .and_then(|op| op.join().ok());

    let mut selected_idx: Option<usize> = None;
    let mut cached_cover_key = String::new();
    let mut cached_cover: Option<CoverBitmap> = None;
    let mut timeline_anchor = TimelineAnchor::default();

    let refresh = |sel: &mut Option<usize>,
                   cov_key: &mut String,
                   cov: &mut Option<CoverBitmap>,
                   anchor: &mut TimelineAnchor| {
        let Some(mgr) = &manager else {
            return;
        };
        let snap = read_snapshot(mgr, sel, cov_key, cov, anchor);
        bus.send(AppEvent::MusicUpdated(Box::new(snap)));
    };

    refresh(
        &mut selected_idx,
        &mut cached_cover_key,
        &mut cached_cover,
        &mut timeline_anchor,
    );

    loop {
        match rx.recv_timeout(Duration::from_millis(750)) {
            Ok(MusicAction::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(action) => {
                if let Some(mgr) = &manager {
                    handle_action(mgr, action, &mut selected_idx);
                }
                std::thread::sleep(Duration::from_millis(80));
                refresh(
                    &mut selected_idx,
                    &mut cached_cover_key,
                    &mut cached_cover,
                    &mut timeline_anchor,
                );
            }
            Err(RecvTimeoutError::Timeout) => {
                refresh(
                    &mut selected_idx,
                    &mut cached_cover_key,
                    &mut cached_cover,
                    &mut timeline_anchor,
                );
            }
        }
    }

    unsafe {
        CoUninitialize();
    }
}

fn list_sessions(
    mgr: &GlobalSystemMediaTransportControlsSessionManager,
) -> Vec<GlobalSystemMediaTransportControlsSession> {
    let mut out = Vec::new();
    if let Ok(list) = mgr.GetSessions() {
        let count = list.Size().unwrap_or(0);
        for i in 0..count {
            if let Ok(s) = list.GetAt(i) {
                out.push(s);
            }
        }
    }
    if out.is_empty() {
        if let Ok(cur) = mgr.GetCurrentSession() {
            out.push(cur);
        }
    }
    out
}

fn handle_action(
    mgr: &GlobalSystemMediaTransportControlsSessionManager,
    action: MusicAction,
    selected_idx: &mut Option<usize>,
) {
    let sessions = list_sessions(mgr);
    if sessions.is_empty() {
        return;
    }
    if let MusicAction::SelectSession(idx) = action {
        if idx < sessions.len() {
            *selected_idx = Some(idx);
        }
        return;
    }
    let idx = pick_active_index(&sessions, *selected_idx);
    let session = &sessions[idx];
    match action {
        MusicAction::PlayPause => {
            if let Ok(op) = session.TryTogglePlayPauseAsync() {
                let _ = op.join();
            }
        }
        MusicAction::Next => {
            if let Ok(op) = session.TrySkipNextAsync() {
                let _ = op.join();
            }
        }
        MusicAction::Prev => {
            if let Ok(op) = session.TrySkipPreviousAsync() {
                let _ = op.join();
            }
        }
        MusicAction::SeekMs(ms) => {
            // SMTC timeline position is in 100-nanosecond ticks.
            let ticks = (ms as i64).saturating_mul(10_000);
            if let Ok(op) = session.TryChangePlaybackPositionAsync(ticks) {
                let _ = op.join();
            }
        }
        MusicAction::SelectSession(_) | MusicAction::Shutdown => {}
    }
}

fn pick_active_index(
    sessions: &[GlobalSystemMediaTransportControlsSession],
    selected_idx: Option<usize>,
) -> usize {
    if let Some(i) = selected_idx {
        if i < sessions.len() {
            return i;
        }
    }
    // Prefer whichever session is actively playing.
    for (i, s) in sessions.iter().enumerate() {
        let playing = s
            .GetPlaybackInfo()
            .and_then(|p| p.PlaybackStatus())
            .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            .unwrap_or(false);
        if playing {
            return i;
        }
    }
    0
}

fn read_snapshot(
    mgr: &GlobalSystemMediaTransportControlsSessionManager,
    selected_idx: &mut Option<usize>,
    cached_cover_key: &mut String,
    cached_cover: &mut Option<CoverBitmap>,
    timeline_anchor: &mut TimelineAnchor,
) -> MusicSnapshot {
    let sessions = list_sessions(mgr);
    if sessions.is_empty() {
        *selected_idx = None;
        cached_cover_key.clear();
        *cached_cover = None;
        *timeline_anchor = TimelineAnchor::default();
        return MusicSnapshot::default();
    }

    let mut summaries = Vec::with_capacity(sessions.len());
    for (i, s) in sessions.iter().enumerate() {
        let id = s
            .SourceAppUserModelId()
            .map(|h| h.to_string_lossy())
            .unwrap_or_default();
        let playing = s
            .GetPlaybackInfo()
            .and_then(|p| p.PlaybackStatus())
            .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            .unwrap_or(false);
        summaries.push(PlayerSummary {
            index: i,
            name: friendly_app_name(&id),
            playing,
        });
    }

    let active_index = pick_active_index(&sessions, *selected_idx);
    let session = &sessions[active_index];
    let app_id = session
        .SourceAppUserModelId()
        .map(|h| h.to_string_lossy())
        .unwrap_or_default();

    let (playing, can_prev, can_next, can_seek_ctrl) = session
        .GetPlaybackInfo()
        .map(|info| {
            let p = info
                .PlaybackStatus()
                .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
                .unwrap_or(false);
            let ctrls = info.Controls();
            let prev = ctrls
                .as_ref()
                .ok()
                .and_then(|c| c.IsPreviousEnabled().ok())
                .unwrap_or(true);
            let next = ctrls
                .as_ref()
                .ok()
                .and_then(|c| c.IsNextEnabled().ok())
                .unwrap_or(true);
            let seek = ctrls
                .as_ref()
                .ok()
                .and_then(|c| c.IsPlaybackPositionEnabled().ok())
                .unwrap_or(false);
            (p, prev, next, seek)
        })
        .unwrap_or((false, false, false, false));

    let (duration_ms, position_ms, winrt_updated_ms) = session
        .GetTimelineProperties()
        .map(|tl| {
            let start = tl.StartTime().map(|d| d.Duration).unwrap_or(0);
            let end = tl.EndTime().map(|d| d.Duration).unwrap_or(0);
            let pos = tl.Position().map(|d| d.Duration).unwrap_or(0);
            let dur_ms = ((end - start).max(0) / 10_000) as u64;
            let pos_ms = ((pos - start).max(0) / 10_000) as u64;
            let updated_ms = tl
                .LastUpdatedTime()
                .ok()
                .and_then(|dt| winrt_datetime_to_unix_ms(dt.UniversalTime));
            (dur_ms, pos_ms.min(dur_ms.max(pos_ms)), updated_ms)
        })
        .unwrap_or((0, 0, None));

    let mut title = String::new();
    let mut artist = String::new();
    let mut thumb_ref: Option<IRandomAccessStreamReference> = None;

    if let Ok(op) = session.TryGetMediaPropertiesAsync() {
        if let Ok(props) = op.join() {
            title = props.Title().map(|h| h.to_string_lossy()).unwrap_or_default();
            artist = props
                .Artist()
                .map(|h| h.to_string_lossy())
                .unwrap_or_default();
            thumb_ref = props.Thumbnail().ok();
        }
    }

    let cover_key = format!("{app_id}|{artist}|{title}");
    if cover_key != *cached_cover_key {
        *cached_cover_key = cover_key.clone();
        *cached_cover = thumb_ref.and_then(|t| decode_thumbnail_to_bgra(&t, 96));
    }

    let now_ms = now_epoch_ms();
    let timeline_updated_epoch_ms = resolve_timeline_epoch_ms(
        winrt_updated_ms,
        now_ms,
        duration_ms,
        playing,
        &cover_key,
        position_ms,
        timeline_anchor,
    );

    MusicSnapshot {
        sessions: summaries,
        active_index,
        playing,
        title,
        artist,
        can_seek: can_seek_ctrl && duration_ms > 0,
        can_prev,
        can_next,
        duration_ms,
        position_ms,
        timeline_updated_epoch_ms,
        cover_key,
        cover: cached_cover.clone(),
        app_id,
    }
}

fn decode_thumbnail_to_bgra(
    thumb: &IRandomAccessStreamReference,
    size: u32,
) -> Option<CoverBitmap> {
    let stream = thumb.OpenReadAsync().ok()?.join().ok()?;
    let total_size = stream.Size().ok()?;
    if total_size == 0 || total_size > 4 * 1024 * 1024 {
        return None;
    }
    let len = total_size as u32;
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let loaded = reader.LoadAsync(len).ok()?.join().ok()?;
    if loaded == 0 {
        return None;
    }
    let mut bytes = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut bytes).ok()?;

    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
        let _ = GlobalUnlock(hglobal);

        let istream = CreateStreamOnHGlobal(hglobal, true).ok()?;
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&istream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;

        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, size, size, WICBitmapInterpolationModeFant)
            .ok()?;

        let conv = factory.CreateFormatConverter().ok()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;

        let stride = size * 4;
        let mut bgra = vec![0u8; (stride * size) as usize];
        conv.CopyPixels(std::ptr::null(), stride, &mut bgra).ok()?;

        Some(CoverBitmap {
            width: size,
            height: size,
            bgra,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_player_names() {
        assert_eq!(friendly_app_name("Spotify.exe"), "Spotify");
        assert_eq!(friendly_app_name("MSEdge"), "Edge");
        assert_eq!(friendly_app_name("cloudmusic.exe"), "NetEase");
        assert_eq!(friendly_app_name("QQMusic.exe"), "QQ Music");
    }

    #[test]
    fn interpolates_position_and_clamps_to_duration() {
        let snap = MusicSnapshot {
            playing: true,
            duration_ms: 100_000,
            position_ms: 20_000,
            timeline_updated_epoch_ms: 1000,
            ..MusicSnapshot::default()
        };
        assert_eq!(snap.interpolated_pos_ms(4000), 23_000);
        assert_eq!(snap.interpolated_pos_ms(500_000), 100_000);
    }

    #[test]
    fn winrt_datetime_converts_filetime_to_unix_ms() {
        let unix_ms = 1_700_000_000_000i64;
        let winrt = FILETIME_UNIX_EPOCH_DIFF_100NS + unix_ms * 10_000;
        assert_eq!(winrt_datetime_to_unix_ms(winrt), Some(unix_ms as u64));
        assert_eq!(winrt_datetime_to_unix_ms(0), None);
    }

    #[test]
    fn resolve_timeline_epoch_uses_last_updated_and_preserves_anchor() {
        let mut anchor = TimelineAnchor::default();
        let t0 = 1_750_000_000_000u64;
        let updated = t0 - 12_000;
        // Valid SMTC LastUpdatedTime is returned verbatim so elapsed 12s interpolates properly.
        assert_eq!(
            resolve_timeline_epoch_ms(Some(updated), t0, 215_000, true, "k1", 3_000, &mut anchor),
            updated
        );

        // Missing LastUpdatedTime preserves the existing anchor across polls instead of resetting.
        let mut anchor2 = TimelineAnchor::default();
        assert_eq!(
            resolve_timeline_epoch_ms(None, t0, 215_000, true, "k2", 3_000, &mut anchor2),
            t0
        );
        assert_eq!(
            resolve_timeline_epoch_ms(None, t0 + 7_500, 215_000, true, "k2", 3_000, &mut anchor2),
            t0
        );

        // Stale post-pause LastUpdatedTime that would overshoot duration falls back safely.
        let mut anchor3 = TimelineAnchor::default();
        let very_old = t0 - 400_000;
        assert_eq!(
            resolve_timeline_epoch_ms(Some(very_old), t0, 215_000, true, "k3", 5_000, &mut anchor3),
            t0
        );
    }
}
