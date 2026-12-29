//! Music tab rendering: SMTC album cover, player switcher, controls, seek bar, synced lyrics.

use crate::config::{Config, Rgba, Theme};
use crate::i18n;
use crate::music::{active_lyric_index, LyricLine, MusicSnapshot};
use crate::presence::RectF;
use crate::ui::{Action, Painter, TextAlign};

#[derive(Default)]
pub struct MusicHitRects {
    pub seek_bar: RectF,
}

pub fn format_mm_ss(ms: u64) -> String {
    let total_sec = ms / 1000;
    let m = total_sec / 60;
    let s = total_sec % 60;
    format!("{m}:{s:02}")
}

#[allow(clippy::too_many_arguments)]
pub fn draw_music_panel(
    p: &mut Painter,
    area: RectF,
    cfg: &Config,
    theme: &Theme,
    snap: &MusicSnapshot,
    pos_ms: u64,
    lyrics: &[LyricLine],
    lyrics_loading: bool,
    anim_phase: f32,
    out_rects: &mut MusicHitRects,
) {
    let s = i18n::strings(cfg.language);
    out_rects.seek_bar = RectF::new(0.0, 0.0, 0.0, 0.0);

    // Header row + multi-player switcher pills
    p.text(
        RectF::new(area.x, area.y, 160.0, 24.0),
        s.music_title,
        16.0,
        650,
        theme.text_primary,
        TextAlign::Left,
    );

    if snap.sessions.len() > 1 {
        let mut sx = area.x + area.w;
        for sess in snap.sessions.iter().rev().take(4) {
            let label = sess.name.as_str();
            let bw = (p.measure_text_width(label, 10.5, 500) + 18.0).clamp(44.0, 92.0);
            sx -= bw;
            let br = RectF::new(sx, area.y + 2.0, bw, 20.0);
            let active = sess.index == snap.active_index;
            p.fill_round_rect(
                br,
                10.0,
                if active { theme.accent_soft } else { theme.card },
            );
            p.stroke_round_rect(
                br,
                10.0,
                1.0,
                if active {
                    theme.accent.with_alpha(0.55)
                } else {
                    theme.border
                },
            );
            p.text(
                br,
                label,
                10.5,
                if active { 600 } else { 450 },
                if active {
                    theme.text_primary
                } else {
                    theme.text_secondary
                },
                TextAlign::Center,
            );
            p.hit(br, Action::MusicSelectSession(sess.index));
            sx -= 5.0;
        }
    }

    if !snap.has_track() {
        let card = RectF::new(area.x, area.y + 38.0, area.w, area.h - 46.0);
        p.fill_round_rect(card, 16.0, theme.card);
        p.stroke_round_rect(card, 16.0, 1.0, theme.border);
        p.text(
            RectF::new(card.x + 20.0, card.y + card.h * 0.36, card.w - 40.0, 26.0),
            "♪",
            22.0,
            600,
            theme.accent.with_alpha(0.75),
            TextAlign::Center,
        );
        p.text(
            RectF::new(card.x + 20.0, card.y + card.h * 0.54, card.w - 40.0, 24.0),
            s.music_empty_hint,
            12.5,
            450,
            theme.text_secondary,
            TextAlign::Center,
        );
        return;
    }

    // Main player card
    let card = RectF::new(area.x, area.y + 32.0, area.w, 118.0);
    p.fill_round_rect(card, 16.0, theme.card);
    p.stroke_round_rect(card, 16.0, 1.0, theme.border);

    // Album cover (76x76)
    let cov = RectF::new(card.x + 14.0, card.y + 14.0, 74.0, 74.0);
    if let Some(bm) = &snap.cover {
        p.push_clip(cov);
        p.draw_bgra_bitmap(cov, bm.width, bm.height, &bm.bgra);
        p.pop_clip();
        p.stroke_round_rect(cov, 10.0, 1.0, Rgba::rgba8(255, 255, 255, 0.16));
    } else {
        p.fill_round_rect(cov, 10.0, theme.accent_soft);
        p.stroke_round_rect(cov, 10.0, 1.0, theme.accent.with_alpha(0.32));
        p.text(cov, "♪", 26.0, 600, theme.accent, TextAlign::Center);
    }

    // Track info + controls
    let info_x = cov.x + cov.w + 16.0;
    let info_w = card.w - (cov.w + 46.0);
    p.text(
        RectF::new(info_x, card.y + 12.0, info_w - 50.0, 22.0),
        &snap.title,
        14.5,
        650,
        theme.text_primary,
        TextAlign::Left,
    );
    let artist = if snap.artist.trim().is_empty() {
        s.music_unknown_artist
    } else {
        snap.artist.trim()
    };
    p.text(
        RectF::new(info_x, card.y + 34.0, info_w - 50.0, 18.0),
        artist,
        11.5,
        450,
        theme.text_secondary,
        TextAlign::Left,
    );

    // Lyrics toggle chip at top-right of card
    let lyr_chip = RectF::new(card.x + card.w - 56.0, card.y + 14.0, 42.0, 22.0);
    p.pill_button(
        lyr_chip,
        if cfg.synced_lyrics {
            s.music_lyrics_on
        } else {
            s.music_lyrics_off
        },
        if cfg.synced_lyrics {
            theme.accent_soft
        } else {
            Rgba::rgba8(255, 255, 255, 0.08)
        },
        if cfg.synced_lyrics {
            theme.accent
        } else {
            theme.text_muted
        },
        Some(if cfg.synced_lyrics {
            theme.accent.with_alpha(0.45)
        } else {
            theme.border
        }),
        Action::ToggleSyncedLyrics,
    );

    // Transport buttons
    let btn_y = card.y + 56.0;
    let prev_r = RectF::new(info_x, btn_y, 32.0, 28.0);
    let play_r = RectF::new(info_x + 40.0, btn_y - 2.0, 38.0, 32.0);
    let next_r = RectF::new(info_x + 86.0, btn_y, 32.0, 28.0);

    p.pill_button(
        prev_r,
        "⏮",
        Rgba::rgba8(255, 255, 255, 0.08),
        if snap.can_prev {
            theme.text_primary
        } else {
            theme.text_muted
        },
        Some(theme.border),
        Action::MusicPrev,
    );
    p.pill_button(
        play_r,
        if snap.playing { "❚❚" } else { "▶" },
        theme.accent,
        Rgba::rgba8(10, 14, 20, 0.96),
        None,
        Action::MusicPlayPause,
    );
    p.pill_button(
        next_r,
        "⏭",
        Rgba::rgba8(255, 255, 255, 0.08),
        if snap.can_next {
            theme.text_primary
        } else {
            theme.text_muted
        },
        Some(theme.border),
        Action::MusicNext,
    );
    if snap.playing {
        p.equalizer_bars(
            RectF::new(next_r.x + next_r.w + 14.0, btn_y + 6.0, 22.0, 16.0),
            anim_phase,
            0.85,
            theme.accent,
        );
    }

    // Seek bar + timestamps along bottom of card
    let bar_y = card.y + card.h - 20.0;
    let left_ts = format_mm_ss(pos_ms);
    let right_ts = if snap.duration_ms > 0 {
        format_mm_ss(snap.duration_ms)
    } else {
        "--:--".into()
    };
    p.text(
        RectF::new(card.x + 14.0, bar_y - 2.0, 38.0, 16.0),
        &left_ts,
        10.5,
        500,
        theme.text_muted,
        TextAlign::Left,
    );
    p.text(
        RectF::new(card.x + card.w - 52.0, bar_y - 2.0, 38.0, 16.0),
        &right_ts,
        10.5,
        500,
        theme.text_muted,
        TextAlign::Right,
    );

    let bar_r = RectF::new(card.x + 56.0, bar_y + 3.0, card.w - 112.0, 6.0);
    let frac = if snap.duration_ms > 0 {
        (pos_ms as f32 / snap.duration_ms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.progress_bar(
        bar_r,
        frac,
        Rgba::rgba8(255, 255, 255, 0.14),
        theme.accent,
        snap.can_seek,
    );
    if snap.can_seek {
        let hit_r = RectF::new(bar_r.x, bar_r.y - 6.0, bar_r.w, bar_r.h + 12.0);
        out_rects.seek_bar = hit_r;
        p.hit(hit_r, Action::MusicSeekStart);
    }

    // Synced lyrics card below player
    let lyr_card = RectF::new(area.x, card.y + card.h + 12.0, area.w, area.h - 166.0);
    p.fill_round_rect(lyr_card, 16.0, theme.card);
    p.stroke_round_rect(lyr_card, 16.0, 1.0, theme.border);

    if !cfg.synced_lyrics || lyrics.is_empty() {
        let msg = if lyrics_loading {
            s.music_lyrics_loading
        } else {
            s.music_no_lyrics
        };
        p.text(lyr_card, msg, 12.0, 450, theme.text_muted, TextAlign::Center);
        return;
    }

    let active_idx = active_lyric_index(lyrics, pos_ms);
    let center_y = lyr_card.y + lyr_card.h * 0.5;
    let prev_txt = active_idx
        .and_then(|i| i.checked_sub(1))
        .and_then(|i| lyrics.get(i))
        .map(|l| l.text.as_str())
        .unwrap_or("");
    let cur_txt = active_idx
        .and_then(|i| lyrics.get(i))
        .map(|l| l.text.as_str())
        .unwrap_or("…");
    let next_txt = match active_idx {
        Some(i) => lyrics.get(i + 1).map(|l| l.text.as_str()).unwrap_or(""),
        None => lyrics.first().map(|l| l.text.as_str()).unwrap_or(""),
    };

    p.text(
        RectF::new(lyr_card.x + 18.0, center_y - 36.0, lyr_card.w - 36.0, 20.0),
        prev_txt,
        11.5,
        450,
        theme.text_muted,
        TextAlign::Center,
    );
    p.text(
        RectF::new(lyr_card.x + 16.0, center_y - 12.0, lyr_card.w - 32.0, 24.0),
        cur_txt,
        14.0,
        650,
        theme.accent,
        TextAlign::Center,
    );
    p.text(
        RectF::new(lyr_card.x + 18.0, center_y + 16.0, lyr_card.w - 36.0, 20.0),
        next_txt,
        11.5,
        450,
        theme.text_muted,
        TextAlign::Center,
    );
}
