//! Compact adaptive Music Strip rendered at the top of `Home` (`76 + 12 = 88`),
//! smoothly expandable into an Apple Music-style 3-line immersive lyrics stage (`+112`).
//! Automatically collapses to `0px` when no active media session exists.

use crate::config::{Config, Rgba, Theme};
use crate::i18n;
use crate::music::{compute_lyric_context, LyricLine, MusicSnapshot};
use crate::panels::{draw_rolling_marquee_text, draw_rolling_text, LyricRollState};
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

fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let k = t.clamp(0.0, 1.0);
    Rgba {
        r: a.r + (b.r - a.r) * k,
        g: a.g + (b.g - a.g) * k,
        b: a.b + (b.b - a.b) * k,
        a: a.a + (b.a - a.a) * k,
    }
}

/// Draws the compact glass media control strip at the top of the `Home` panel.
/// Returns the vertical height consumed including bottom spacing (`88.0 + 112.0 * stage_t` or `0.0`).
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
    lyric_roll: &mut LyricRollState,
    lyrics_btn_t: f32,
    stage_t: f32,
    rhythm_level: f32,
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

    let st = stage_t.clamp(0.0, 1.0);
    let extra_h = 112.0 * st;
    let card_h = 76.0 + extra_h;
    let card_r = RectF::new(area.x, area.y, area.w, card_h);
    p.fill_round_rect(card_r, 16.0, theme.surface_elevated);
    p.stroke_round_rect(card_r, 16.0, 1.0, theme.border);

    let wave_col = album_color.unwrap_or(white);
    let luminous_wave = lerp_rgba(wave_col, white, 0.25);

    // Subtle Apple Music drifting album-color backdrop aura inside the expanded lyrics stage.
    if st > 0.02 {
        p.push_clip(card_r);
        let dx = (anim_phase * 0.45).sin() * 24.0;
        let dy = (anim_phase * 0.35).cos() * 14.0;
        p.radial_soft_glow(
            card_r.x + card_r.w * 0.22 + dx,
            card_r.y + card_r.h * 0.38 + dy,
            card_r.w * 0.46,
            card_r.h * 0.72,
            wave_col.with_alpha((0.14 + rhythm_level * 0.08) * st),
        );
        p.radial_soft_glow(
            card_r.x + card_r.w * 0.80 - dx * 0.7,
            card_r.y + card_r.h * 0.72 - dy * 0.6,
            card_r.w * 0.42,
            card_r.h * 0.62,
            luminous_wave.with_alpha(0.10 * st),
        );
        p.pop_clip();
    }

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
        let eq_x = prev_r.x - 20.0;
        p.equalizer_bars(
            RectF::new(eq_x, card_r.y + 24.0, 14.0, 12.0),
            anim_phase,
            0.32 + rhythm_level * 0.68,
            wave_col.with_alpha(0.92),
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
    let lyr_col = lerp_rgba(theme.text_muted, white, lt);
    p.icon_button(
        lyr_btn,
        12.0,
        Rgba::rgba8(255, 255, 255, 0.16 * lt),
        ghost_hov,
        None,
        Action::ToggleMusicLyricsStage,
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
    let lctx = compute_lyric_context(lyrics, pos_ms);
    if st > 0.35 {
        p.text(
            RectF::new(tx, card_r.y + 28.0, avail_w, 18.0),
            artist,
            11.0,
            500,
            theme.text_secondary,
            TextAlign::Left,
        );
    } else {
        let intro_label = format!("♪ {artist}");
        let (sub_txt, sub_col) = if cfg.synced_lyrics {
            if let Some(line) = lctx.current {
                (line, white.with_alpha(0.88))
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
    }

    // Expandable Apple Music 3-line focused lyrics stage
    if st > 0.04 {
        let stage_y = card_r.y + 56.0;
        p.line(
            card_r.x + 12.0,
            stage_y,
            card_r.x + card_r.w - 12.0,
            stage_y,
            1.0,
            Rgba::rgba8(255, 255, 255, 0.08 * st),
        );
        let stage_r = RectF::new(
            card_r.x + 12.0,
            stage_y + 2.0,
            card_r.w - 24.0,
            (extra_h - 8.0).max(1.0),
        );
        p.push_clip(stage_r);
        if lyrics_loading && lyrics.is_empty() {
            p.text(
                stage_r,
                s.music_lyrics_loading,
                12.0,
                450,
                theme.text_muted.with_alpha(theme.text_muted.a * st),
                TextAlign::Center,
            );
        } else if lyrics.is_empty() {
            p.text(
                stage_r,
                s.music_no_lyrics,
                12.5,
                450,
                theme.text_muted.with_alpha(theme.text_muted.a * st),
                TextAlign::Center,
            );
        } else {
            let t = lyric_roll.progress.clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t).powi(3);
            let shift_y = (1.0 - ease) * 14.0;

            if let Some(prev_txt) = lctx.prev {
                p.text(
                    RectF::new(stage_r.x, stage_r.y + 6.0 + shift_y * 0.65, stage_r.w, 22.0),
                    prev_txt,
                    12.0,
                    500,
                    Rgba::rgba8(245, 245, 250, 0.28 * st),
                    TextAlign::Center,
                );
            }

            let hero_r = RectF::new(stage_r.x, stage_r.y + 32.0, stage_r.w, 34.0);
            if let Some(cur_txt) = lctx.current {
                draw_rolling_marquee_text(
                    p,
                    hero_r,
                    lyric_roll,
                    cur_txt,
                    16.5,
                    700,
                    white.with_alpha(st),
                );
            } else {
                // Intro breathing dots before the first lyric timestamp
                let cx = hero_r.x + hero_r.w * 0.5;
                let cy = hero_r.y + hero_r.h * 0.5;
                for i in 0..3 {
                    let phase = anim_phase * 2.8 + i as f32 * 0.85;
                    let pulse = phase.sin() * 0.5 + 0.5;
                    let r_dot = 2.8 + pulse * 1.4;
                    p.fill_ellipse(
                        cx + (i as f32 - 1.0) * 14.0,
                        cy,
                        r_dot,
                        r_dot,
                        white.with_alpha((0.28 + pulse * 0.48) * st),
                    );
                }
            }

            if let Some(next_txt) = lctx.next {
                let next_a = 0.44 * st * (0.30 + 0.70 * ease);
                p.text(
                    RectF::new(stage_r.x, stage_r.y + 72.0 + shift_y * 0.75, stage_r.w, 22.0),
                    next_txt,
                    12.5,
                    500,
                    Rgba::rgba8(245, 245, 250, next_a),
                    TextAlign::Center,
                );
            }
        }
        p.pop_clip();
    }

    // Thin progress scrubber along bottom of card
    let sy = card_r.y + card_h - 14.0;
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

    card_h + 12.0
}
