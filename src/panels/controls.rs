//! Quick Controls tab: Master Volume, Display Brightness, 6 status tiles, per-app mixer.

use crate::config::{Config, IdleFace, Rgba, Theme};
use crate::controls::ControlsSnapshot;
use crate::i18n;
use crate::presence::RectF;
use crate::ui::{Action, Painter, TextAlign};

#[derive(Default)]
pub struct ControlsHitRects {
    pub master_vol_bar: RectF,
    pub brightness_bar: RectF,
    pub app_bars: Vec<(u32, RectF)>,
}

pub fn draw_controls_panel(
    p: &mut Painter,
    area: RectF,
    cfg: &Config,
    theme: &Theme,
    snap: &ControlsSnapshot,
    out_rects: &mut ControlsHitRects,
) {
    let s = i18n::strings(cfg.language);
    out_rects.app_bars.clear();
    out_rects.master_vol_bar = RectF::new(0.0, 0.0, 0.0, 0.0);
    out_rects.brightness_bar = RectF::new(0.0, 0.0, 0.0, 0.0);

    // Master Volume row
    let vol_card = RectF::new(area.x, area.y, area.w, 64.0);
    p.fill_round_rect(vol_card, 14.0, theme.card);
    p.stroke_round_rect(vol_card, 14.0, 1.0, theme.border);

    let mute_btn = RectF::new(vol_card.x + 10.0, vol_card.y + 6.0, 48.0, 22.0);
    p.pill_button(
        mute_btn,
        if snap.master_muted { "🔇" } else { "🔊" },
        if snap.master_muted {
            Rgba::rgba8(244, 63, 94, 0.25)
        } else {
            Rgba::rgba8(255, 255, 255, 0.08)
        },
        theme.text_primary,
        None,
        Action::ToggleMasterMute,
    );
    p.text(
        RectF::new(vol_card.x + 64.0, vol_card.y + 6.0, 120.0, 22.0),
        &format!("{}  {}%", s.controls_vol, snap.master_vol),
        11.5,
        550,
        theme.text_primary,
        TextAlign::Left,
    );
    let vol_bar = RectF::new(vol_card.x + 188.0, vol_card.y + 14.0, vol_card.w - 202.0, 6.0);
    p.progress_bar(
        vol_bar,
        if snap.master_muted {
            0.0
        } else {
            snap.master_vol as f32 / 100.0
        },
        Rgba::rgba8(255, 255, 255, 0.14),
        if snap.master_muted {
            theme.text_muted
        } else {
            theme.accent
        },
        true,
    );
    let vol_hit = RectF::new(vol_bar.x, vol_bar.y - 8.0, vol_bar.w, vol_bar.h + 16.0);
    out_rects.master_vol_bar = vol_hit;
    p.hit(vol_hit, Action::MasterVolStart);

    // Brightness row
    let br_y = vol_card.y + 34.0;
    p.text(
        RectF::new(vol_card.x + 14.0, br_y, 170.0, 22.0),
        &match snap.brightness {
            Some(v) => format!("{}  {}%", s.controls_brightness, v),
            None => format!("{} · {}", s.controls_brightness, s.controls_brightness_na),
        },
        11.5,
        500,
        if snap.brightness.is_some() {
            theme.text_secondary
        } else {
            theme.text_muted
        },
        TextAlign::Left,
    );
    let br_bar = RectF::new(vol_card.x + 188.0, br_y + 8.0, vol_card.w - 202.0, 6.0);
    p.progress_bar(
        br_bar,
        snap.brightness.unwrap_or(0) as f32 / 100.0,
        Rgba::rgba8(255, 255, 255, 0.12),
        if snap.brightness.is_some() {
            Rgba::rgba8(251, 191, 36, 0.92)
        } else {
            theme.text_muted
        },
        snap.brightness.is_some(),
    );
    if snap.brightness.is_some() {
        let br_hit = RectF::new(br_bar.x, br_bar.y - 8.0, br_bar.w, br_bar.h + 16.0);
        out_rects.brightness_bar = br_hit;
        p.hit(br_hit, Action::BrightnessStart);
    }

    // 3x2 toggle tile grid
    let gap = 8.0;
    let cols = 3.0;
    let tw = (area.w - gap * (cols - 1.0)) / cols;
    let th = 42.0;
    let grid_y = vol_card.y + vol_card.h + 10.0;

    let tiles = [
        (
            s.controls_wifi,
            if !snap.wifi.supported {
                s.controls_unavailable
            } else if snap.wifi.on {
                s.on
            } else {
                s.off
            },
            snap.wifi.supported && snap.wifi.on,
            snap.wifi.supported,
            Action::ToggleWifi,
        ),
        (
            s.controls_bluetooth,
            if !snap.bluetooth.supported {
                s.controls_unavailable
            } else if snap.bluetooth.on {
                s.on
            } else {
                s.off
            },
            snap.bluetooth.supported && snap.bluetooth.on,
            snap.bluetooth.supported,
            Action::ToggleBluetooth,
        ),
        (
            s.controls_night_light,
            match snap.night_light {
                Some(true) => s.on,
                Some(false) => s.off,
                None => s.controls_unavailable,
            },
            snap.night_light == Some(true),
            true,
            Action::ToggleNightLight,
        ),
        (
            s.controls_dnd,
            match snap.dnd {
                Some(true) => s.on,
                Some(false) => s.off,
                None => s.controls_unavailable,
            },
            snap.dnd == Some(true),
            true,
            Action::ToggleDnd,
        ),
        (
            s.controls_keep_awake,
            if snap.keep_awake { s.on } else { s.off },
            snap.keep_awake,
            true,
            Action::ToggleKeepAwake,
        ),
        (
            s.settings_idle_face,
            match cfg.idle_face {
                IdleFace::Tool => s.face_tool,
                IdleFace::Eyes => s.face_eyes,
            },
            cfg.idle_face == IdleFace::Eyes,
            true,
            Action::ToggleIdleFace,
        ),
    ];

    for (idx, (label, val, active, enabled, action)) in tiles.iter().enumerate() {
        let col = (idx % 3) as f32;
        let row = (idx / 3) as f32;
        let tr = RectF::new(
            area.x + col * (tw + gap),
            grid_y + row * (th + gap),
            tw,
            th,
        );
        let bg = if *active { theme.accent_soft } else { theme.card };
        let bc = if *active {
            theme.accent.with_alpha(0.55)
        } else {
            theme.border
        };
        p.fill_round_rect(tr, 12.0, bg);
        p.stroke_round_rect(tr, 12.0, 1.0, bc);
        p.text(
            RectF::new(tr.x + 12.0, tr.y + 5.0, tr.w - 24.0, 16.0),
            label,
            10.5,
            500,
            if *enabled {
                theme.text_secondary
            } else {
                theme.text_muted
            },
            TextAlign::Left,
        );
        p.text(
            RectF::new(tr.x + 12.0, tr.y + 20.0, tr.w - 24.0, 18.0),
            val,
            12.0,
            650,
            if *active {
                theme.text_primary
            } else {
                theme.text_muted
            },
            TextAlign::Left,
        );
        if *enabled {
            p.hit(tr, *action);
        }
    }

    // Per-app audio mixer card
    let mixer_y = grid_y + th * 2.0 + gap + 10.0;
    let mixer_h = (area.y + area.h - mixer_y).max(60.0);
    let mixer = RectF::new(area.x, mixer_y, area.w, mixer_h);
    p.fill_round_rect(mixer, 14.0, theme.card);
    p.stroke_round_rect(mixer, 14.0, 1.0, theme.border);
    p.text(
        RectF::new(mixer.x + 14.0, mixer.y + 6.0, 200.0, 18.0),
        s.controls_mixer_title,
        11.0,
        600,
        theme.text_secondary,
        TextAlign::Left,
    );

    if snap.apps.is_empty() {
        p.text(
            RectF::new(mixer.x + 14.0, mixer.y + 26.0, mixer.w - 28.0, mixer.h - 32.0),
            s.controls_mixer_empty,
            11.5,
            450,
            theme.text_muted,
            TextAlign::Center,
        );
        return;
    }

    let mut ry = mixer.y + 26.0;
    for app in snap.apps.iter().take(4) {
        if ry + 20.0 > mixer.y + mixer.h {
            break;
        }
        let mbtn = RectF::new(mixer.x + 12.0, ry, 24.0, 18.0);
        p.pill_button(
            mbtn,
            if app.muted { "🔇" } else { "♪" },
            Rgba::rgba8(255, 255, 255, 0.08),
            if app.muted {
                theme.text_muted
            } else {
                theme.accent
            },
            None,
            Action::ToggleAppMute(app.pid),
        );
        p.text(
            RectF::new(mixer.x + 42.0, ry, 130.0, 18.0),
            &app.name,
            11.5,
            500,
            theme.text_primary,
            TextAlign::Left,
        );
        let pct_r = RectF::new(mixer.x + mixer.w - 46.0, ry, 34.0, 18.0);
        p.text(
            pct_r,
            &format!("{}%", app.volume),
            10.5,
            450,
            theme.text_muted,
            TextAlign::Right,
        );
        let bar = RectF::new(mixer.x + 180.0, ry + 6.5, mixer.w - 234.0, 5.0);
        p.progress_bar(
            bar,
            if app.muted {
                0.0
            } else {
                app.volume as f32 / 100.0
            },
            Rgba::rgba8(255, 255, 255, 0.14),
            if app.muted {
                theme.text_muted
            } else {
                theme.accent
            },
            true,
        );
        let hit = RectF::new(bar.x, bar.y - 6.0, bar.w, bar.h + 12.0);
        out_rects.app_bars.push((app.pid, hit));
        p.hit(hit, Action::AppVolStart(app.pid));
        ry += 22.0;
    }
}
