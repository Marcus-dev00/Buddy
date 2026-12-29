//! LRCLIB synced-lyrics fetcher and LRC timestamp parser.

use serde_json::Value;

use crate::events::{AppEvent, EventBus};
use crate::net;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
}

/// Parses standard LRC text (`[mm:ss.xx]` / `[mm:ss.xxx]`, including multi-tag lines).
pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for line in raw.lines() {
        let mut rest = line.trim();
        let mut stamps = Vec::new();
        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else { break };
            let tag = &rest[1..end];
            if let Some(ms) = parse_timestamp(tag) {
                stamps.push(ms);
                rest = rest[end + 1..].trim_start();
            } else {
                // Metadata tag such as [ti:...], [ar:...], [offset:...]
                stamps.clear();
                rest = "";
                break;
            }
        }
        let text = rest.trim();
        if stamps.is_empty() || text.is_empty() {
            continue;
        }
        for time_ms in stamps {
            lines.push(LyricLine {
                time_ms,
                text: text.to_string(),
            });
        }
    }
    lines.sort_by_key(|l| l.time_ms);
    lines
}

fn parse_timestamp(tag: &str) -> Option<u64> {
    let (min_s, sec_s) = tag.split_once(':')?;
    let mins: u64 = min_s.parse().ok()?;
    let (whole_s, frac_s) = match sec_s.split_once('.') {
        Some((w, f)) => (w, f),
        None => (sec_s, "0"),
    };
    let secs: u64 = whole_s.parse().ok()?;
    let frac_ms: u64 = match frac_s.len() {
        0 => 0,
        1 => frac_s.parse::<u64>().ok()? * 100,
        2 => frac_s.parse::<u64>().ok()? * 10,
        _ => frac_s[..3].parse::<u64>().ok()?,
    };
    Some(mins * 60_000 + secs * 1000 + frac_ms)
}

/// Returns the index of the latest lyric line whose timestamp is `<= pos_ms`.
pub fn active_lyric_index(lines: &[LyricLine], pos_ms: u64) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    let idx = lines.partition_point(|l| l.time_ms <= pos_ms);
    if idx == 0 {
        None
    } else {
        Some(idx - 1)
    }
}

/// Fetches synced lyrics from `lrclib.net` on a detached background thread.
pub fn fetch_lrclib_async(
    key: String,
    artist: String,
    title: String,
    duration_secs: u64,
    bus: EventBus,
) {
    if title.trim().is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let mut q = format!(
            "/api/get?track_name={}&artist_name={}",
            net::url_encode(title.trim()),
            net::url_encode(artist.trim())
        );
        if duration_secs > 5 && duration_secs < 3600 {
            q.push_str(&format!("&duration={duration_secs}"));
        }
        let Ok(bytes) = net::https_get("lrclib.net", &q, 256 * 1024) else {
            bus.send(AppEvent::LyricsLoaded {
                key,
                lines: Vec::new(),
            });
            return;
        };
        let parsed = serde_json::from_slice::<Value>(&bytes).ok();
        let lrc_text = parsed
            .as_ref()
            .and_then(|v| v["syncedLyrics"].as_str())
            .unwrap_or("");
        let lines = parse_lrc(lrc_text);
        bus.send(AppEvent::LyricsLoaded { key, lines });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multi_timestamp_and_skips_metadata() {
        let raw = "\
[ti:Test Song]
[ar:Buddy]
[00:05.50]First line
[00:12.125][01:02.00]Chorus
[00:20.00]
";
        let lines = parse_lrc(raw);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].time_ms, 5500);
        assert_eq!(lines[0].text, "First line");
        assert_eq!(lines[1].time_ms, 12125);
        assert_eq!(lines[1].text, "Chorus");
        assert_eq!(lines[2].time_ms, 62000);
        assert_eq!(lines[2].text, "Chorus");
    }

    #[test]
    fn finds_active_lyric_index_accurately() {
        let lines = vec![
            LyricLine {
                time_ms: 5000,
                text: "A".into(),
            },
            LyricLine {
                time_ms: 10000,
                text: "B".into(),
            },
        ];
        assert_eq!(active_lyric_index(&lines, 4999), None);
        assert_eq!(active_lyric_index(&lines, 5000), Some(0));
        assert_eq!(active_lyric_index(&lines, 9999), Some(0));
        assert_eq!(active_lyric_index(&lines, 15000), Some(1));
    }
}
