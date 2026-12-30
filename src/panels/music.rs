//! Compact adaptive Music Strip rendered at the top of `Home` (`496×76` card + `12` gap = `88`).
//! Automatically collapses to `0px` when no active media session exists.

use crate::config::{Config, Rgba, Theme};
use crate::i18n;
use crate::music::{active_lyric_index, LyricLine, MusicSnapshot};
use crate::panels::{draw_rolling_text, LyricRollState};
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

/// Draws the compact glass media control strip at the top of the `Home` panel.
/// Returns the vertical height consumed including bottom spacing (`88.0` or `0.0`).
#[allow(clippy::too_many_arguments)]
pub fn draw_compact_music_strip(
    p: &mut Painter,
    area: RectF,
    cfg: &Config,
    theme: &Theme,
    snap: &MusicSnapshot,
    pos_ms: u64,
    album_color: Option<Rgba>,
    lyrics: &[LyricLine],
    lyrics_loading: bool,
    lyric_roll: &LyricRollState,
    lyrics_btn_t: f32,
    anim_phase: f32,
    out_rects: &mut MusicHitRects,
) -> f32 {
    out_rects.seek_bar = RectF::new(0.0, 0.0, 0.0, 0.0);
    if !snap.has_track() {
        return 0.0;
    }

    let s = i18n::strings(cfg.language);
    let white = Rgba::rgba8(245, 245, 247, 0.96);
    let obsidian = Rgba::rgba8(10, 11, 14, 0.96);
    let transparent = Rgba::rgba8(0, 0, 0, 0.0);
    let ghost_hov = Rgba::rgba8(255, 255, 255, 0.12);

    let card_h = 76.0;
    let card_r = RectF::new(area.x, area.y, area.w, card_h);
    p.fill_round_rect(card_r, 16.0, theme.surface_elevated);
    p.stroke_round_rect(card_r, 16.0, 1.0, theme.border);

    // Left: 44×44 rounded cover with bounded smooth glow ONLY when real art exists
    let cov = RectF::new(card_r.x + 10.0, card_r.y + 8.0, 44.0, 44.0);
    if let Some(bm) = &snap.cover {
        if let Some(col) = album_color {
            p.radial_soft_glow(
                cov.x + cov.w * 0.5,
                cov.y + cov.h * 0.5,
                32.0,
                32.0,
                col.with_alpha(if snap.playing { 0.30 } else { 0.15 }),
            );
        }
        p.draw_rounded_bgra_bitmap(cov, 10.0, bm.width, bm.height, &bm.bgra);
        p.stroke_round_rect(cov, 10.0, 1.0, Rgba::rgba8(255, 255, 255, 0.12));
    } else {
        p.fill_round_rect(cov, 10.0, Rgba::rgba8(255, 255, 255, 0.08));
        p.stroke_round_rect(cov, 10.0, 1.0, Rgba::rgba8(255, 255, 255, 0.10));
        p.fluent_icon(cov, icons::MUSIC, 18.0, theme.text_secondary);
    }

    // Right side transport controls (aligned vertically with cover)
    let lyr_btn = RectF::new(card_r.x + card_r.w - 32.0, card_r.y + 18.0, 24.0, 24.0);
    let next_r = RectF::new(lyr_btn.x - 30.0, card_r.y + 17.0, 26.0, 26.0);
    let play_r = RectF::new(next_r.x - 36.0, card_r.y + 14.0, 32.0, 32.0);
    let prev_r = RectF::new(play_r.x - 30.0, card_r.y + 17.0, 26.0, 26.0);
    let mut ctrl_left_x = prev_r.x;

    if snap.playing {
        let eq_col = album_color.unwrap_or(white);
        let eq_x = prev_r.x - 20.0;
        p.equalizer_bars(
            RectF::new(eq_x, card_r.y + 24.0, 14.0, 12.0),
            anim_phase,
            0.85,
            eq_col.with_alpha(0.92),
        );
        ctrl_left_x = eq_x;
    }

    p.icon_button(
        prev_r,
        13.0,
        transparent,
        ghost_hov,
        None,
        Action::MusicPrev,
        |p, br, _| {
            p.fluent_icon(
                br,
                icons::PREV,
                12.0,
                if snap.can_prev { white } else { theme.text_muted },
            );
        },
    );
    p.icon_button(
        play_r,
        16.0,
        white,
        Rgba::rgba8(255, 255, 255, 1.0),
        None,
        Action::MusicPlayPause,
        |p, br, _| {
            let icon_r = if snap.playing {
                br
            } else {
                RectF::new(br.x + 1.5, br.y, br.w, br.h)
            };
            p.fluent_icon(
                icon_r,
                if snap.playing {
                    icons::PAUSE
                } else {
                    icons::PLAY
                },
                13.0,
                obsidian,
            );
        },
    );
    p.icon_button(
        next_r,
        13.0,
        transparent,
        ghost_hov,
        None,
        Action::MusicNext,
        |p, br, _| {
            p.fluent_icon(
                br,
                icons::NEXT,
                12.0,
                if snap.can_next { white } else { theme.text_muted },
            );
        },
    );
    let lt = lyrics_btn_t.clamp(0.0, 1.0);
    let lyr_col = Rgba {
        r: theme.text_muted.r + (white.r - theme.text_muted.r) * lt,
        g: theme.text_muted.g + (white.g - theme.text_muted.g) * lt,
        b: theme.text_muted.b + (white.b - theme.text_muted.b) * lt,
        a: theme.text_muted.a + (white.a - theme.text_muted.a) * lt,
    };
    p.icon_button(
        lyr_btn,
        12.0,
        Rgba::rgba8(255, 255, 255, 0.14 * lt),
        ghost_hov,
        None,
        Action::ToggleSyncedLyrics,
        |p, br, _| {
            p.fluent_icon(br, icons::LYRICS, 11.5, lyr_col);
        },
    );

    // Title + optional compact multi-player chips + artist / live single-line lyric
    let tx = cov.x + cov.w + 12.0;
    let avail_w = (ctrl_left_x - 8.0 - tx).max(60.0);

    let mut chip_reserve = 0.0f32;
    if snap.sessions.len() > 1 {
        let mut sx = tx + avail_w;
        for sess in snap.sessions.iter().rev().take(2) {
            let label = sess.name.as_str();
            let bw = (p.measure_text_width(label, 9.5, 500) + 12.0).clamp(32.0, 62.0);
            if chip_reserve + bw + 4.0 > avail_w * 0.45 {
                break;
            }
            sx -= bw;
            let br = RectF::new(sx, card_r.y + 9.0, bw, 17.0);
            let active = sess.index == snap.active_index;
            p.pill_button(
                br,
                label,
                if active {
                    Rgba::rgba8(255, 255, 255, 0.18)
                } else {
                    transparent
                },
                if active { white } else { theme.text_muted },
                None,
                Action::MusicSelectSession(sess.index),
            );
            sx -= 3.0;
            chip_reserve += bw + 3.0;
        }
    }

    p.text(
        RectF::new(tx, card_r.y + 8.0, (avail_w - chip_reserve - 4.0).max(40.0), 20.0),
        &snap.title,
        13.0,
        650,
        white,
        TextAlign::Left,
    );

    let artist = if snap.artist.trim().is_empty() {
        s.music_unknown_artist
    } else {
        snap.artist.trim()
    };
    let intro_label = format!("♪ {artist}");
    let (sub_txt, sub_col) = if cfg.synced_lyrics {
        if let Some(line) = active_lyric_index(lyrics, pos_ms).and_then(|i| lyrics.get(i)) {
            (line.text.as_str(), white.with_alpha(0.88))
        } else if !lyrics.is_empty() {
            (intro_label.as_str(), white.with_alpha(0.75))
        } else if lyrics_loading {
            (s.music_lyrics_loading, theme.text_muted)
        } else {
            (artist, theme.text_secondary)
        }
    } else {
        (artist, theme.text_secondary)
    };
    draw_rolling_text(
        p,
        RectF::new(tx, card_r.y + 28.0, avail_w, 18.0),
        lyric_roll,
        sub_txt,
        11.0,
        500,
        sub_col,
        TextAlign::Left,
    );

    // Thin progress scrubber along bottom of card
    let sy = card_r.y + 62.0;
    let left_ts = format_mm_ss(pos_ms);
    let right_ts = if snap.duration_ms > 0 {
        format_mm_ss(snap.duration_ms)
    } else {
        "--:--".into()
    };
    p.text(
        RectF::new(card_r.x + 12.0, sy - 6.0, 34.0, 16.0),
        &left_ts,
        10.0,
        500,
        theme.text_muted,
        TextAlign::Left,
    );
    p.text(
        RectF::new(card_r.x + card_r.w - 46.0, sy - 6.0, 34.0, 16.0),
        &right_ts,
        10.0,
        500,
        theme.text_muted,
        TextAlign::Right,
    );
    let bar_r = RectF::new(card_r.x + 48.0, sy, card_r.w - 96.0, 4.0);
    let frac = if snap.duration_ms > 0 {
        (pos_ms as f32 / snap.duration_ms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.progress_bar(bar_r, frac, Rgba::rgba8(255, 255, 255, 0.14), white, false);
    if snap.can_seek {
        let hit_r = RectF::new(bar_r.x, bar_r.y - 7.0, bar_r.w, bar_r.h + 14.0);
        out_rects.seek_bar = hit_r;
        p.hit(hit_r, Action::MusicSeekStart);
    }

    88.0
}
