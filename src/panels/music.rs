//! Music tab (`492×222`): Borderless hero album stage with extracted album-dominant
//! ambient wash, crisp Fluent transport controls, pure-white Play/Pause, thin scrubber,
//! and floating single-line karaoke lyrics.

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
    album_color: Option<Rgba>,
    lyrics: &[LyricLine],
    lyrics_loading: bool,
    anim_phase: f32,
    out_rects: &mut MusicHitRects,
) {
    let s = i18n::strings(cfg.language);
    out_rects.seek_bar = RectF::new(0.0, 0.0, 0.0, 0.0);

    let white = Rgba::rgba8(245, 245, 247, 0.96);
    let obsidian = Rgba::rgba8(10, 11, 14, 0.96);
    let glow_rgb = album_color.unwrap_or(Rgba::rgba8(210, 214, 224, 1.0));

    if !snap.has_track() {
        let cx = area.x + area.w * 0.5;
        let cy = area.y + area.h * 0.44;
        p.fill_ellipse(cx, cy, 24.0, 24.0, Rgba::rgba8(255, 255, 255, 0.07));
        p.fluent_icon(
            RectF::new(cx - 14.0, cy - 14.0, 28.0, 28.0),
            icons::MUSIC,
            19.0,
            theme.text_secondary,
        );
        p.text(
            RectF::new(area.x + 20.0, cy + 32.0, area.w - 40.0, 22.0),
            s.music_empty_hint,
            12.5,
            450,
            theme.text_muted,
            TextAlign::Center,
        );
        return;
    }

    // Album cover with bounded smooth radial ambient halo (no glow on empty placeholder!)
    let cov = RectF::new(area.x + 8.0, area.y + 8.0, 92.0, 92.0);
    if let Some(bm) = &snap.cover {
        if let Some(col) = album_color {
            p.radial_soft_glow(
                cov.x + cov.w * 0.5,
                cov.y + cov.h * 0.5,
                54.0,
                54.0,
                col.with_alpha(if snap.playing { 0.32 } else { 0.16 }),
            );
        }
        p.draw_rounded_bgra_bitmap(cov, 14.0, bm.width, bm.height, &bm.bgra);
        p.stroke_round_rect(cov, 14.0, 1.0, Rgba::rgba8(255, 255, 255, 0.12));
    } else {
        p.fill_round_rect(cov, 14.0, Rgba::rgba8(255, 255, 255, 0.07));
        p.stroke_round_rect(cov, 14.0, 1.0, Rgba::rgba8(255, 255, 255, 0.10));
        p.fluent_icon(cov, icons::MUSIC, 30.0, theme.text_secondary);
    }

    // Right column: title, artist, multi-player chips, transport, scrubber
    let rx = cov.x + cov.w + 18.0;
    let rw = (area.x + area.w - rx - 4.0).max(120.0);

    // Optional multi-player subtle chips top-right
    let mut title_right_reserve = 0.0f32;
    if snap.sessions.len() > 1 {
        let mut sx = area.x + area.w - 4.0;
        for sess in snap.sessions.iter().rev().take(3) {
            let label = sess.name.as_str();
            let bw = (p.measure_text_width(label, 10.0, 500) + 14.0).clamp(36.0, 74.0);
            sx -= bw;
            let br = RectF::new(sx, area.y + 8.0, bw, 19.0);
            let active = sess.index == snap.active_index;
            p.pill_button(
                br,
                label,
                if active {
                    Rgba::rgba8(255, 255, 255, 0.16)
                } else {
                    Rgba::rgba8(0, 0, 0, 0.0)
                },
                if active { white } else { theme.text_muted },
                None,
                Action::MusicSelectSession(sess.index),
            );
            sx -= 3.0;
            title_right_reserve += bw + 3.0;
        }
    }

    p.text(
        RectF::new(rx, area.y + 10.0, (rw - title_right_reserve - 6.0).max(80.0), 24.0),
        &snap.title,
        16.0,
        650,
        white,
        TextAlign::Left,
    );
    let artist = if snap.artist.trim().is_empty() {
        s.music_unknown_artist
    } else {
        snap.artist.trim()
    };
    p.text(
        RectF::new(rx, area.y + 34.0, rw, 18.0),
        artist,
        12.5,
        450,
        theme.text_secondary,
        TextAlign::Left,
    );

    // Transport controls: ghost prev, pure white circle play/pause, ghost next
    let ty = area.y + 62.0;
    let transparent = Rgba::rgba8(0, 0, 0, 0.0);
    let ghost_hov = Rgba::rgba8(255, 255, 255, 0.11);

    let prev_r = RectF::new(rx - 4.0, ty + 3.0, 32.0, 32.0);
    let play_r = RectF::new(rx + 36.0, ty, 38.0, 38.0);
    let next_r = RectF::new(rx + 82.0, ty + 3.0, 32.0, 32.0);

    p.icon_button(prev_r, 16.0, transparent, ghost_hov, None, Action::MusicPrev, |p, br, _| {
        p.fluent_icon(
            br,
            icons::PREV,
            13.5,
            if snap.can_prev { white } else { theme.text_muted },
        );
    });
    p.icon_button(
        play_r,
        19.0,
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
                if snap.playing { icons::PAUSE } else { icons::PLAY },
                14.5,
                obsidian,
            );
        },
    );
    p.icon_button(next_r, 16.0, transparent, ghost_hov, None, Action::MusicNext, |p, br, _| {
        p.fluent_icon(
            br,
            icons::NEXT,
            13.5,
            if snap.can_next { white } else { theme.text_muted },
        );
    });

    if snap.playing {
        p.equalizer_bars(
            RectF::new(next_r.x + next_r.w + 16.0, ty + 12.0, 18.0, 14.0),
            anim_phase,
            0.85,
            glow_rgb.with_alpha(0.92),
        );
    }

    // Lyrics toggle ghost icon on far right of transport row
    let lyr_btn = RectF::new(area.x + area.w - 30.0, ty + 6.0, 26.0, 26.0);
    p.icon_button(
        lyr_btn,
        13.0,
        if cfg.synced_lyrics {
            Rgba::rgba8(255, 255, 255, 0.12)
        } else {
            transparent
        },
        ghost_hov,
        None,
        Action::ToggleSyncedLyrics,
        |p, br, _| {
            p.fluent_icon(
                br,
                icons::LYRICS,
                12.5,
                if cfg.synced_lyrics { white } else { theme.text_muted },
            );
        },
    );

    // Thin borderless progress scrubber across full width below hero row
    let sy = area.y + 120.0;
    let left_ts = format_mm_ss(pos_ms);
    let right_ts = if snap.duration_ms > 0 {
        format_mm_ss(snap.duration_ms)
    } else {
        "--:--".into()
    };
    p.text(
        RectF::new(area.x + 2.0, sy - 6.0, 38.0, 16.0),
        &left_ts,
        10.5,
        500,
        theme.text_muted,
        TextAlign::Left,
    );
    p.text(
        RectF::new(area.x + area.w - 40.0, sy - 6.0, 38.0, 16.0),
        &right_ts,
        10.5,
        500,
        theme.text_muted,
        TextAlign::Right,
    );

    let bar_r = RectF::new(area.x + 44.0, sy, area.w - 88.0, 4.0);
    let frac = if snap.duration_ms > 0 {
        (pos_ms as f32 / snap.duration_ms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.progress_bar(bar_r, frac, Rgba::rgba8(255, 255, 255, 0.14), white, false);
    if snap.can_seek {
        let hit_r = RectF::new(bar_r.x, bar_r.y - 8.0, bar_r.w, bar_r.h + 16.0);
        out_rects.seek_bar = hit_r;
        p.hit(hit_r, Action::MusicSeekStart);
    }

    // Floating borderless single-line karaoke lyric
    let lyr_r = RectF::new(area.x + 12.0, area.y + 138.0, area.w - 24.0, 26.0);
    if !cfg.synced_lyrics {
        return;
    }
    let line_txt = if lyrics.is_empty() {
        if lyrics_loading {
            s.music_lyrics_loading
        } else {
            s.music_no_lyrics
        }
    } else {
        active_lyric_index(lyrics, pos_ms)
            .and_then(|i| lyrics.get(i))
            .map(|l| l.text.as_str())
            .unwrap_or("…")
    };
    p.text(
        lyr_r,
        line_txt,
        13.0,
        550,
        if lyrics.is_empty() {
            theme.text_muted
        } else {
            white.with_alpha(0.92)
        },
        TextAlign::Center,
    );
}
