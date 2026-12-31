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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LyricContext<'a> {
    pub prev: Option<&'a str>,
    pub current: Option<&'a str>,
    pub next: Option<&'a str>,
}

/// Computes surrounding lyrics (`prev`, `current`, `next`) for the focused 3-line lyrics stage
/// and next-line preview.
pub fn compute_lyric_context<'a>(lines: &'a [LyricLine], pos_ms: u64) -> LyricContext<'a> {
    if lines.is_empty() {
        return LyricContext {
            prev: None,
            current: None,
            next: None,
        };
    }
    match active_lyric_index(lines, pos_ms) {
        None => LyricContext {
            prev: None,
            current: None,
            next: lines.first().map(|l| l.text.as_str()),
        },
        Some(i) => LyricContext {
            prev: i.checked_sub(1).and_then(|p| lines.get(p)).map(|l| l.text.as_str()),
            current: Some(lines[i].text.as_str()),
            next: lines.get(i + 1).map(|l| l.text.as_str()),
        },
    }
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

/// Strips parenthetical tags and common streaming suffixes (`- Topic`, `- Single`, `- EP`)
/// when doing so leaves a non-empty query string.
pub(crate) fn clean_track_query(raw: &str) -> String {
    let trimmed = raw.trim();
    let mut out = String::with_capacity(trimmed.len());
    let mut depth_round = 0usize;
    let mut depth_square = 0usize;
    let mut depth_cjk = 0usize;
    for ch in trimmed.chars() {
        match ch {
            '(' => depth_round += 1,
            ')' => depth_round = depth_round.saturating_sub(1),
            '[' => depth_square += 1,
            ']' => depth_square = depth_square.saturating_sub(1),
            '【' => depth_cjk += 1,
            '】' => depth_cjk = depth_cjk.saturating_sub(1),
            _ if depth_round == 0 && depth_square == 0 && depth_cjk == 0 => out.push(ch),
            _ => {}
        }
    }
    let mut cleaned = out.split_whitespace().collect::<Vec<_>>().join(" ");
    for suffix in [" - Topic", " - Single", " - EP", " - topic", " - single", " - ep"] {
        if let Some(stripped) = cleaned.strip_suffix(suffix) {
            cleaned = stripped.trim().to_string();
        }
    }
    if cleaned.is_empty() {
        trimmed.to_string()
    } else {
        cleaned
    }
}

/// Picks the best synced-lyrics candidate from an LRCLIB `/api/search` JSON array,
/// preferring the entry whose duration is closest to `duration_secs`.
pub(crate) fn pick_best_search_lyrics(items: &[Value], duration_secs: u64) -> Vec<LyricLine> {
    let mut best: Option<(u64, Vec<LyricLine>)> = None;
    for item in items {
        let Some(lrc) = item["syncedLyrics"].as_str() else {
            continue;
        };
        let parsed = parse_lrc(lrc);
        if parsed.is_empty() {
            continue;
        }
        let dist = if duration_secs > 5 {
            let cand_dur = item["duration"].as_f64().unwrap_or(0.0).round() as u64;
            if cand_dur > 5 {
                cand_dur.abs_diff(duration_secs)
            } else {
                u64::MAX / 2
            }
        } else {
            0
        };
        if best.as_ref().is_none_or(|(best_d, _)| dist < *best_d) {
            best = Some((dist, parsed));
            if dist == 0 {
                break;
            }
        }
    }
    best.map(|(_, lines)| lines).unwrap_or_default()
}

fn fetch_search_lyrics(path_and_query: &str, duration_secs: u64) -> Vec<LyricLine> {
    let Ok(bytes) = net::https_get("lrclib.net", path_and_query, 512 * 1024) else {
        return Vec::new();
    };
    let Some(items) = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|v| v.as_array().cloned())
    else {
        return Vec::new();
    };
    pick_best_search_lyrics(&items, duration_secs)
}

/// Fetches synced lyrics from `lrclib.net` on a detached background thread,
/// falling back from exact `/api/get` to cleaned `/api/search`.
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
        let mut lines = net::https_get("lrclib.net", &q, 256 * 1024)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|v| v["syncedLyrics"].as_str().map(parse_lrc))
            .unwrap_or_default();

        if lines.is_empty() {
            let clean_title = clean_track_query(&title);
            let clean_artist = clean_track_query(&artist);
            let s1 = format!(
                "/api/search?track_name={}&artist_name={}",
                net::url_encode(&clean_title),
                net::url_encode(&clean_artist)
            );
            lines = fetch_search_lyrics(&s1, duration_secs);
            if lines.is_empty() {
                let combined = if clean_artist.is_empty() {
                    clean_title
                } else {
                    format!("{clean_title} {clean_artist}")
                };
                let s2 = format!("/api/search?q={}", net::url_encode(&combined));
                lines = fetch_search_lyrics(&s2, duration_secs);
            }
        }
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

    #[test]
    fn computes_lyric_context_neighbors() {
        assert_eq!(compute_lyric_context(&[], 1000).current, None);

        let lines = vec![
            LyricLine {
                time_ms: 5000,
                text: "Line 1".into(),
            },
            LyricLine {
                time_ms: 9000,
                text: "Line 2".into(),
            },
            LyricLine {
                time_ms: 15000,
                text: "Line 3".into(),
            },
        ];

        // Intro previews the very first line before its timestamp.
        let intro = compute_lyric_context(&lines, 2000);
        assert_eq!(intro.prev, None);
        assert_eq!(intro.current, None);
        assert_eq!(intro.next, Some("Line 1"));

        // Mid-line reports surrounding neighbors accurately.
        let mid = compute_lyric_context(&lines, 7000);
        assert_eq!(mid.prev, None);
        assert_eq!(mid.current, Some("Line 1"));
        assert_eq!(mid.next, Some("Line 2"));

        // Last line has previous line and no next line.
        let last = compute_lyric_context(&lines, 17500);
        assert_eq!(last.prev, Some("Line 2"));
        assert_eq!(last.current, Some("Line 3"));
        assert_eq!(last.next, None);
    }

    #[test]
    fn cleans_track_and_artist_queries() {
        assert_eq!(
            clean_track_query("Kiss the Sky (from The Wild Robot)"),
            "Kiss the Sky"
        );
        assert_eq!(
            clean_track_query("Maren Morris - Topic"),
            "Maren Morris"
        );
        assert_eq!(
            clean_track_query("Song Title [Official Video] 【4K】"),
            "Song Title"
        );
    }

    #[test]
    fn picks_closest_duration_synced_search_result() {
        let items = vec![
            serde_json::json!({ "duration": 215.0, "syncedLyrics": "" }),
            serde_json::json!({ "duration": 180.0, "syncedLyrics": "[00:01.00]Wrong" }),
            serde_json::json!({ "duration": 216.0, "syncedLyrics": "[00:07.48]Right" }),
        ];
        let picked = pick_best_search_lyrics(&items, 215);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].text, "Right");
    }
}
