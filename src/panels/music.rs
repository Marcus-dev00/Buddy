//! Music tab rendering: Hero album card with rounded cover & ambient glow,
//! crisp vector transport controls, multi-player switcher, seek bar, synced lyrics.

use crate::config::{Config, Rgba, Theme};
use crate::i18n;
use crate::music::{active_lyric_index, LyricLine, MusicSnapshot};
use crate::presence::RectF;
use crate::ui::{icons, Action, Painter, TextAlign};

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
        RectF::new(area.x + 2.0, area.y, 160.0, 24.0),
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
            let bw = (p.measure_text_width(label, 10.5, 500) + 20.0).clamp(46.0, 96.0);
            sx -= bw;
            let br = RectF::new(sx, area.y + 1.0, bw, 22.0);
            let active = sess.index == snap.active_index;
            p.pill_button(
                br,
                label,
                if active { theme.accent_soft } else { theme.card },
                if active { theme.accent } else { theme.text_secondary },
                Some(if active {
                    theme.accent.with_alpha(0.48)
                } else {
                    theme.border
                }),
                Action::MusicSelectSession(sess.index),
            );
            sx -= 6.0;
        }
    }

    if !snap.has_track() {
        let card = RectF::new(area.x, area.y + 34.0, area.w, area.h - 36.0);
        p.fill_round_rect(card, 18.0, theme.card);
        p.stroke_round_rect(card, 18.0, 1.0, theme.border);
        let cx = card.x + card.w * 0.5;
        let cy = card.y + card.h * 0.43;
        p.fill_ellipse(cx, cy, 28.0, 28.0, theme.accent_soft);
        icons::music_note(p, cx, cy, 24.0, theme.accent);
        p.text(
            RectF::new(card.x + 24.0, cy + 36.0, card.w - 48.0, 24.0),
            s.music_empty_hint,
            12.5,
            500,
            theme.text_secondary,
            TextAlign::Center,
        );
        return;
    }

    // Hero player card
    let card = RectF::new(area.x, area.y + 32.0, area.w, 134.0);
    p.fill_round_rect(card, 18.0, theme.card);
    p.stroke_round_rect(card, 18.0, 1.0, theme.border);

    // Subtle ambient accent glow behind album art
    let cov = RectF::new(card.x + 16.0, card.y + 16.0, 86.0, 86.0);
    p.fill_ellipse(
        cov.x + cov.w * 0.5,
        cov.y + cov.h * 0.5,
        62.0,
        56.0,
        theme.accent.with_alpha(if snap.playing { 0.13 } else { 0.06 }),
    );
    if let Some(bm) = &snap.cover {
        p.draw_rounded_bgra_bitmap(cov, 12.0, bm.width, bm.height, &bm.bgra);
        p.stroke_round_rect(cov, 12.0, 1.0, Rgba::rgba8(255, 255, 255, 0.16));
    } else {
        p.fill_round_rect(cov, 12.0, theme.accent_soft);
        p.stroke_round_rect(cov, 12.0, 1.0, theme.accent.with_alpha(0.32));
        icons::music_note(p, cov.x + 43.0, cov.y + 43.0, 32.0, theme.accent);
    }

    // Title & Artist
    let info_x = cov.x + cov.w + 18.0;
    let info_w = card.w - (cov.w + 52.0);
    p.text(
        RectF::new(info_x, card.y + 16.0, info_w - 56.0, 24.0),
        &snap.title,
        15.5,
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
        RectF::new(info_x, card.y + 40.0, info_w - 56.0, 18.0),
        artist,
        12.0,
        450,
        theme.text_secondary,
        TextAlign::Left,
    );

    // Lyrics toggle chip at top-right of card
    let lyr_chip = RectF::new(card.x + card.w - 58.0, card.y + 16.0, 42.0, 24.0);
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

    // Crisp vector transport buttons
    let btn_y = card.y + 66.0;
    let prev_r = RectF::new(info_x, btn_y + 3.0, 34.0, 34.0);
    let play_r = RectF::new(info_x + 44.0, btn_y, 40.0, 40.0);
    let next_r = RectF::new(info_x + 94.0, btn_y + 3.0, 34.0, 34.0);

    p.icon_button(
        prev_r,
        17.0,
        Rgba::rgba8(255, 255, 255, 0.08),
        Rgba::rgba8(255, 255, 255, 0.16),
        Some(theme.border),
        Action::MusicPrev,
        |p, br, _| {
            icons::prev_track(
                p,
                br.x + 17.0,
                br.y + 17.0,
                14.0,
                if snap.can_prev {
                    theme.text_primary
                } else {
                    theme.text_muted
                },
            );
        },
    );
    p.icon_button(
        play_r,
        20.0,
        theme.accent,
        Rgba {
            r: (theme.accent.r + 0.10).min(1.0),
            g: (theme.accent.g + 0.10).min(1.0),
            b: (theme.accent.b + 0.10).min(1.0),
            a: 1.0,
        },
        None,
        Action::MusicPlayPause,
        |p, br, _| {
            let fg = Rgba::rgba8(10, 14, 20, 0.96);
            if snap.playing {
                icons::pause(p, br.x + 20.0, br.y + 20.0, 16.0, fg);
            } else {
                icons::play(p, br.x + 21.0, br.y + 20.0, 16.0, fg);
            }
        },
    );
    p.icon_button(
        next_r,
        17.0,
        Rgba::rgba8(255, 255, 255, 0.08),
        Rgba::rgba8(255, 255, 255, 0.16),
        Some(theme.border),
        Action::MusicNext,
        |p, br, _| {
            icons::next_track(
                p,
                br.x + 17.0,
                br.y + 17.0,
                14.0,
                if snap.can_next {
                    theme.text_primary
                } else {
                    theme.text_muted
                },
            );
        },
    );

    if snap.playing {
        p.equalizer_bars(
            RectF::new(next_r.x + next_r.w + 18.0, btn_y + 12.0, 22.0, 16.0),
            anim_phase,
            0.85,
            theme.accent,
        );
    }

    // Progress scrubber along bottom of hero card
    let bar_y = card.y + card.h - 20.0;
    let left_ts = format_mm_ss(pos_ms);
    let right_ts = if snap.duration_ms > 0 {
        format_mm_ss(snap.duration_ms)
    } else {
        "--:--".into()
    };
    p.text(
        RectF::new(card.x + 16.0, bar_y - 3.0, 38.0, 16.0),
        &left_ts,
        10.5,
        500,
        theme.text_muted,
        TextAlign::Left,
    );
    p.text(
        RectF::new(card.x + card.w - 54.0, bar_y - 3.0, 38.0, 16.0),
        &right_ts,
        10.5,
        500,
        theme.text_muted,
        TextAlign::Right,
    );

    let bar_r = RectF::new(card.x + 58.0, bar_y + 2.5, card.w - 116.0, 5.0);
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
        let hit_r = RectF::new(bar_r.x, bar_r.y - 7.0, bar_r.w, bar_r.h + 14.0);
        out_rects.seek_bar = hit_r;
        p.hit(hit_r, Action::MusicSeekStart);
    }

    // Synced karaoke lyrics card
    let lyr_y = card.y + card.h + 12.0;
    let lyr_card = RectF::new(area.x, lyr_y, area.w, (area.y + area.h - lyr_y).max(72.0));
    p.fill_round_rect(lyr_card, 18.0, theme.card);
    p.stroke_round_rect(lyr_card, 18.0, 1.0, theme.border);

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
        RectF::new(lyr_card.x + 22.0, center_y - 42.0, lyr_card.w - 44.0, 22.0),
        prev_txt,
        11.5,
        450,
        theme.text_muted,
        TextAlign::Center,
    );
    p.fill_round_rect(
        RectF::new(lyr_card.x + 16.0, center_y - 16.0, lyr_card.w - 32.0, 32.0),
        10.0,
        theme.accent_soft.with_alpha(0.14),
    );
    p.text(
        RectF::new(lyr_card.x + 20.0, center_y - 15.0, lyr_card.w - 40.0, 30.0),
        cur_txt,
        14.5,
        650,
        theme.text_primary,
        TextAlign::Center,
    );
    p.text(
        RectF::new(lyr_card.x + 22.0, center_y + 20.0, lyr_card.w - 44.0, 22.0),
        next_txt,
        11.5,
        450,
        theme.text_muted,
        TextAlign::Center,
    );
}
