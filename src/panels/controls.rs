//! Quick Controls tab (`492×278`): Authentic Apple Control Center —
//! 1:1 pixel-accurate full-width white capsule sliders (zero cursor offset!),
//! 3×2 borderless tiles with pure-white active fill + obsidian icons, and slim mixer.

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

    let white = Rgba::rgba8(245, 245, 247, 0.96);
    let warm_white = Rgba::rgba8(255, 244, 214, 0.96);
    let obsidian = Rgba::rgba8(10, 11, 14, 0.96);
    let track_bg = Rgba::rgba8(255, 255, 255, 0.09);

    // 1. Pixel-accurate full-width Volume capsule slider (0..100% maps across ENTIRE pill!)
    let pill_h = 34.0;
    let vol_r = RectF::new(area.x, area.y + 2.0, area.w, pill_h);
    let vol_frac = if snap.master_muted {
        0.0
    } else {
        snap.master_vol as f32 / 100.0
    };
    p.fill_round_rect(vol_r, pill_h * 0.5, track_bg);
    if vol_frac > 0.01 {
        let fw = (vol_r.w * vol_frac).max(pill_h);
        p.fill_round_rect(RectF::new(vol_r.x, vol_r.y, fw, pill_h), pill_h * 0.5, white);
    }
    let vol_icon_dark = vol_frac > 0.02;
    let vol_label_dark = vol_frac > 0.24;
    let vol_pct_dark = vol_frac > 0.90;
    let mute_r = RectF::new(vol_r.x, vol_r.y, 36.0, pill_h);
    p.fluent_icon(
        mute_r,
        if snap.master_muted { icons::MUTE } else { icons::VOLUME },
        14.0,
        if vol_icon_dark { obsidian } else { white },
    );
    p.text(
        RectF::new(vol_r.x + 38.0, vol_r.y, 120.0, pill_h),
        s.controls_vol,
        12.0,
        600,
        if vol_label_dark { obsidian } else { white },
        TextAlign::Left,
    );
    p.text(
        RectF::new(vol_r.x + vol_r.w - 64.0, vol_r.y, 48.0, pill_h),
        &if snap.master_muted {
            s.osd_muted.to_string()
        } else {
            format!("{}%", snap.master_vol)
        },
        11.5,
        600,
        if vol_pct_dark { obsidian } else { theme.text_secondary },
        TextAlign::Right,
    );
    // Register full-pill drag first, then left-icon mute click on top
    out_rects.master_vol_bar = vol_r;
    p.hit(vol_r, Action::MasterVolStart);
    p.hit(mute_r, Action::ToggleMasterMute);

    // 2. Pixel-accurate full-width Brightness capsule slider
    let br_r = RectF::new(area.x, vol_r.y + pill_h + 8.0, area.w, pill_h);
    let br_avail = snap.brightness.is_some();
    let br_pct = snap.brightness.unwrap_or(0);
    let br_frac = br_pct as f32 / 100.0;
    p.fill_round_rect(br_r, pill_h * 0.5, track_bg);
    if br_avail && br_frac > 0.01 {
        let fw = (br_r.w * br_frac).max(pill_h);
        p.fill_round_rect(RectF::new(br_r.x, br_r.y, fw, pill_h), pill_h * 0.5, warm_white);
    }
    let br_icon_dark = br_avail && br_frac > 0.02;
    let br_label_dark = br_avail && br_frac > 0.24;
    let br_pct_dark = br_avail && br_frac > 0.90;
    p.fluent_icon(
        RectF::new(br_r.x, br_r.y, 36.0, pill_h),
        icons::BRIGHTNESS,
        14.0,
        if br_icon_dark {
            obsidian
        } else if br_avail {
            white
        } else {
            theme.text_muted
        },
    );
    p.text(
        RectF::new(br_r.x + 38.0, br_r.y, 160.0, pill_h),
        s.controls_brightness,
        12.0,
        600,
        if br_label_dark {
            obsidian
        } else if br_avail {
            white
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
        11.5,
        600,
        if br_pct_dark {
            obsidian
        } else if br_avail {
            theme.text_secondary
        } else {
            theme.text_muted
        },
        TextAlign::Right,
    );
    if br_avail {
        out_rects.brightness_bar = br_r;
        p.hit(br_r, Action::BrightnessStart);
    }

    // 3. 3×2 borderless Apple Control Center tiles (pure-white active fill!)
    let gap = 8.0;
    let tw = (area.w - gap * 2.0) / 3.0;
    let th = 48.0;
    let grid_y = br_r.y + pill_h + 12.0;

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
            icons::WIFI,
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
            icons::BLUETOOTH,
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
            icons::NIGHT_LIGHT,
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
            icons::DND,
        ),
        (
            s.controls_keep_awake,
            if snap.keep_awake { s.on } else { s.off },
            snap.keep_awake,
            true,
            Action::ToggleKeepAwake,
            icons::KEEP_AWAKE,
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
            if cfg.idle_face == IdleFace::Eyes {
                icons::EYES
            } else {
                icons::CLOCK
            },
        ),
    ];

    for (idx, (label, val, active, enabled, action, glyph)) in tiles.iter().enumerate() {
        let col = (idx % 3) as f32;
        let row = (idx / 3) as f32;
        let tr = RectF::new(area.x + col * (tw + gap), grid_y + row * (th + gap), tw, th);
        let hov = *enabled && p.is_hovered(*action);
        let bg = if *active {
            if hov { Rgba::rgba8(255, 255, 255, 1.0) } else { white }
        } else if hov {
            Rgba::rgba8(255, 255, 255, 0.12)
        } else {
            Rgba::rgba8(255, 255, 255, 0.065)
        };
        p.fill_round_rect(tr, 14.0, bg);

        let icon_fg = if *active {
            obsidian
        } else if *enabled {
            white
        } else {
            theme.text_muted
        };
        p.fluent_icon(
            RectF::new(tr.x + 8.0, tr.y + (tr.h - 28.0) * 0.5, 28.0, 28.0),
            glyph,
            15.0,
            icon_fg,
        );
        p.text(
            RectF::new(tr.x + 40.0, tr.y + 8.0, tr.w - 48.0, 17.0),
            label,
            11.5,
            600,
            if *active {
                obsidian
            } else if *enabled {
                white
            } else {
                theme.text_muted
            },
            TextAlign::Left,
        );
        p.text(
            RectF::new(tr.x + 40.0, tr.y + 24.0, tr.w - 48.0, 15.0),
            val,
            10.0,
            500,
            if *active {
                obsidian.with_alpha(0.65)
            } else {
                theme.text_muted
            },
            TextAlign::Left,
        );
        if *enabled {
            p.hit(tr, *action);
        }
    }

    // 4. Clean borderless per-app audio mixer
    let mut ry = grid_y + th * 2.0 + gap + 12.0;
    for app in snap.apps.iter().take(2) {
        if ry + 20.0 > area.y + area.h {
            break;
        }
        let mbtn = RectF::new(area.x, ry - 2.0, 24.0, 22.0);
        p.icon_button(
            mbtn,
            11.0,
            Rgba::rgba8(0, 0, 0, 0.0),
            Rgba::rgba8(255, 255, 255, 0.10),
            None,
            Action::ToggleAppMute(app.pid),
            |p, br, _| {
                p.fluent_icon(
                    br,
                    if app.muted { icons::MUTE } else { icons::VOLUME },
                    11.5,
                    if app.muted { theme.text_muted } else { white },
                );
            },
        );
        p.text(
            RectF::new(area.x + 30.0, ry, 128.0, 18.0),
            &app.name,
            11.0,
            500,
            theme.text_secondary,
            TextAlign::Left,
        );
        p.text(
            RectF::new(area.x + area.w - 42.0, ry, 38.0, 18.0),
            &format!("{}%", app.volume),
            10.5,
            500,
            theme.text_muted,
            TextAlign::Right,
        );
        let bar = RectF::new(area.x + 166.0, ry + 7.0, area.w - 216.0, 4.0);
        p.progress_bar(
            bar,
            if app.muted {
                0.0
            } else {
                app.volume as f32 / 100.0
            },
            Rgba::rgba8(255, 255, 255, 0.13),
            if app.muted { theme.text_muted } else { white },
            false,
        );
        let hit = RectF::new(bar.x, bar.y - 7.0, bar.w, bar.h + 14.0);
        out_rects.app_bars.push((app.pid, hit));
        p.hit(hit, Action::AppVolStart(app.pid));
        ry += 24.0;
    }
}
