//! Quick Controls tab: macOS Control Center wide pill sliders for Volume & Brightness,
//! 3×2 icon-badge toggle tiles, and sleek per-app audio mixer rows.

use crate::config::{Config, IdleFace, Rgba, Theme};
use crate::controls::ControlsSnapshot;
use crate::i18n;
use crate::presence::RectF;
use crate::ui::{icons, Action, Painter, TextAlign};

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

    // 1. Wide macOS Control Center Volume Pill
    let pill_h = 34.0;
    let vol_r = RectF::new(area.x, area.y, area.w, pill_h);
    let vol_frac = if snap.master_muted {
        0.0
    } else {
        snap.master_vol as f32 / 100.0
    };
    p.fill_round_rect(vol_r, pill_h * 0.5, theme.card);
    if vol_frac > 0.01 {
        let fw = (vol_r.w * vol_frac).max(pill_h);
        p.fill_round_rect(
            RectF::new(vol_r.x, vol_r.y, fw, pill_h),
            pill_h * 0.5,
            theme.accent.with_alpha(0.32),
        );
    }
    p.stroke_round_rect(vol_r, pill_h * 0.5, 1.0, theme.border);

    let mute_r = RectF::new(vol_r.x + 2.0, vol_r.y + 2.0, 34.0, pill_h - 4.0);
    p.icon_button(
        mute_r,
        15.0,
        if snap.master_muted {
            Rgba::rgba8(244, 63, 94, 0.25)
        } else {
            Rgba::rgba8(255, 255, 255, 0.0)
        },
        Rgba::rgba8(255, 255, 255, 0.12),
        None,
        Action::ToggleMasterMute,
        |p, br, _| {
            icons::volume(
                p,
                br.x + br.w * 0.5,
                br.y + br.h * 0.5,
                16.0,
                snap.master_muted,
                vol_frac,
                if snap.master_muted {
                    Rgba::rgba8(251, 113, 133, 0.96)
                } else {
                    theme.text_primary
                },
            );
        },
    );
    p.text(
        RectF::new(vol_r.x + 42.0, vol_r.y, 160.0, pill_h),
        s.controls_vol,
        12.5,
        600,
        theme.text_primary,
        TextAlign::Left,
    );
    p.text(
        RectF::new(vol_r.x + vol_r.w - 64.0, vol_r.y, 48.0, pill_h),
        &if snap.master_muted {
            s.osd_muted.to_string()
        } else {
            format!("{}%", snap.master_vol)
        },
        12.0,
        600,
        theme.text_primary,
        TextAlign::Right,
    );
    let vol_track = RectF::new(vol_r.x + 38.0, vol_r.y, vol_r.w - 38.0, pill_h);
    out_rects.master_vol_bar = vol_track;
    p.hit(vol_track, Action::MasterVolStart);

    // 2. Wide macOS Control Center Brightness Pill
    let br_r = RectF::new(area.x, vol_r.y + pill_h + 8.0, area.w, pill_h);
    let br_avail = snap.brightness.is_some();
    let br_pct = snap.brightness.unwrap_or(0);
    let br_frac = br_pct as f32 / 100.0;
    p.fill_round_rect(br_r, pill_h * 0.5, theme.card);
    if br_avail && br_frac > 0.01 {
        let fw = (br_r.w * br_frac).max(pill_h);
        p.fill_round_rect(
            RectF::new(br_r.x, br_r.y, fw, pill_h),
            pill_h * 0.5,
            Rgba::rgba8(251, 191, 36, 0.28),
        );
    }
    p.stroke_round_rect(br_r, pill_h * 0.5, 1.0, theme.border);
    icons::sun(
        p,
        br_r.x + 19.0,
        br_r.y + pill_h * 0.5,
        16.0,
        if br_avail {
            Rgba::rgba8(253, 224, 71, 0.96)
        } else {
            theme.text_muted
        },
    );
    p.text(
        RectF::new(br_r.x + 42.0, br_r.y, 180.0, pill_h),
        s.controls_brightness,
        12.5,
        600,
        if br_avail {
            theme.text_primary
        } else {
            theme.text_muted
        },
        TextAlign::Left,
    );
    p.text(
        RectF::new(br_r.x + br_r.w - 96.0, br_r.y, 80.0, pill_h),
        &match snap.brightness {
            Some(v) => format!("{v}%"),
            None => s.controls_brightness_na.to_string(),
        },
        12.0,
        600,
        if br_avail {
            theme.text_primary
        } else {
            theme.text_muted
        },
        TextAlign::Right,
    );
    if br_avail {
        let br_track = RectF::new(br_r.x + 38.0, br_r.y, br_r.w - 38.0, pill_h);
        out_rects.brightness_bar = br_track;
        p.hit(br_track, Action::BrightnessStart);
    }

    // 3. 3×2 icon-badge toggle tiles
    let gap = 8.0;
    let tw = (area.w - gap * 2.0) / 3.0;
    let th = 50.0;
    let grid_y = br_r.y + pill_h + 12.0;

    let tile_specs: [(&str, &str, bool, bool, Action, u8); 6] = [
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
            0,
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
            1,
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
            2,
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
            3,
        ),
        (
            s.controls_keep_awake,
            if snap.keep_awake { s.on } else { s.off },
            snap.keep_awake,
            true,
            Action::ToggleKeepAwake,
            4,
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
            5,
        ),
    ];

    for (idx, (label, val, active, enabled, action, icon_id)) in tile_specs.iter().enumerate() {
        let col = (idx % 3) as f32;
        let row = (idx / 3) as f32;
        let tr = RectF::new(area.x + col * (tw + gap), grid_y + row * (th + gap), tw, th);
        let hov = *enabled && p.is_hovered(*action);
        let bg = if *active {
            theme.accent_soft.with_alpha(if hov { 0.28 } else { 0.20 })
        } else if hov {
            theme.card_hover
        } else {
            theme.card
        };
        let bc = if *active {
            theme.accent.with_alpha(0.50)
        } else {
            theme.border
        };
        p.fill_round_rect(tr, 14.0, bg);
        p.stroke_round_rect(tr, 14.0, 1.0, bc);

        // 30×30 circular icon badge
        let badge_cx = tr.x + 25.0;
        let badge_cy = tr.y + tr.h * 0.5;
        p.fill_ellipse(
            badge_cx,
            badge_cy,
            15.0,
            15.0,
            if *active {
                theme.accent
            } else {
                Rgba::rgba8(255, 255, 255, 0.10)
            },
        );
        let icon_fg = if *active {
            Rgba::rgba8(10, 14, 20, 0.96)
        } else if *enabled {
            theme.text_primary
        } else {
            theme.text_muted
        };
        match icon_id {
            0 => icons::wifi(p, badge_cx, badge_cy, 15.0, icon_fg),
            1 => icons::bluetooth(p, badge_cx, badge_cy, 15.0, icon_fg),
            2 => icons::moon(p, badge_cx, badge_cy, 14.0, icon_fg),
            3 => icons::bell_off(p, badge_cx, badge_cy, 14.0, icon_fg),
            4 => icons::bolt(p, badge_cx, badge_cy, 14.0, icon_fg),
            _ => {
                if cfg.idle_face == IdleFace::Eyes {
                    icons::eyes(p, badge_cx, badge_cy, 14.0, icon_fg);
                } else {
                    icons::clock(p, badge_cx, badge_cy, 14.0, icon_fg);
                }
            }
        }

        p.text(
            RectF::new(tr.x + 48.0, tr.y + 8.0, tr.w - 56.0, 18.0),
            label,
            12.0,
            600,
            if *enabled {
                theme.text_primary
            } else {
                theme.text_muted
            },
            TextAlign::Left,
        );
        p.text(
            RectF::new(tr.x + 48.0, tr.y + 25.0, tr.w - 56.0, 16.0),
            val,
            10.5,
            500,
            if *active {
                theme.accent
            } else {
                theme.text_muted
            },
            TextAlign::Left,
        );
        if *enabled {
            p.hit(tr, *action);
        }
    }

    // 4. Per-app audio mixer card
    let mixer_y = grid_y + th * 2.0 + gap + 12.0;
    let mixer_h = (area.y + area.h - mixer_y).max(60.0);
    let mixer = RectF::new(area.x, mixer_y, area.w, mixer_h);
    p.fill_round_rect(mixer, 16.0, theme.card);
    p.stroke_round_rect(mixer, 16.0, 1.0, theme.border);
    p.text(
        RectF::new(mixer.x + 14.0, mixer.y + 8.0, 220.0, 18.0),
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

    let mut ry = mixer.y + 30.0;
    for app in snap.apps.iter().take(4) {
        if ry + 22.0 > mixer.y + mixer.h {
            break;
        }
        let mbtn = RectF::new(mixer.x + 10.0, ry - 1.0, 24.0, 22.0);
        p.icon_button(
            mbtn,
            7.0,
            Rgba::rgba8(255, 255, 255, 0.06),
            Rgba::rgba8(255, 255, 255, 0.14),
            None,
            Action::ToggleAppMute(app.pid),
            |p, br, _| {
                icons::volume(
                    p,
                    br.x + 12.0,
                    br.y + 11.0,
                    12.5,
                    app.muted,
                    app.volume as f32 / 100.0,
                    if app.muted { theme.text_muted } else { theme.accent },
                );
            },
        );
        p.text(
            RectF::new(mixer.x + 42.0, ry, 134.0, 20.0),
            &app.name,
            11.5,
            500,
            theme.text_primary,
            TextAlign::Left,
        );
        p.text(
            RectF::new(mixer.x + mixer.w - 48.0, ry, 34.0, 20.0),
            &format!("{}%", app.volume),
            10.5,
            500,
            theme.text_muted,
            TextAlign::Right,
        );
        let bar = RectF::new(mixer.x + 184.0, ry + 7.5, mixer.w - 240.0, 5.0);
        p.progress_bar(
            bar,
            if app.muted {
                0.0
            } else {
                app.volume as f32 / 100.0
            },
            Rgba::rgba8(255, 255, 255, 0.14),
            if app.muted { theme.text_muted } else { theme.accent },
            true,
        );
        let hit = RectF::new(bar.x, bar.y - 7.0, bar.w, bar.h + 14.0);
        out_rects.app_bars.push((app.pid, hit));
        p.hit(hit, Action::AppVolStart(app.pid));
        ry += 25.0;
    }
}
