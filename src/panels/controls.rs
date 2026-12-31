//! Quick Controls tab (`492×278`): Authentic Apple Control Center —
//! 1:1 pixel-accurate full-width white capsule sliders (zero cursor offset!),
//! 3×2 borderless tiles with pure-white active fill + obsidian icons, and slim mixer.

use crate::anim::Spring;
use crate::config::{Config, MotionProfile, Rgba, Theme};
use crate::controls::ControlsSnapshot;
use crate::i18n;
use crate::presence::RectF;
use crate::ui::{icons, Action, Painter, TextAlign};

fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let k = t.clamp(0.0, 1.0);
    Rgba {
        r: a.r + (b.r - a.r) * k,
        g: a.g + (b.g - a.g) * k,
        b: a.b + (b.b - a.b) * k,
        a: a.a + (b.a - a.a) * k,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioPickerKind {
    Output,
    Input,
}

pub struct ControlsAnimState {
    pub tile_springs: [Spring; 5],
    pub vol_spring: Spring,
    pub brightness_spring: Spring,
    pub lyrics_btn_spring: Spring,
    pub lyrics_stage_open: bool,
    pub lyrics_stage_spring: Spring,
    pub audio_picker: Option<AudioPickerKind>,
    pub last_audio_picker: AudioPickerKind,
    pub audio_picker_spring: Spring,
    pub initialized: bool,
}

impl Default for ControlsAnimState {
    fn default() -> Self {
        Self {
            tile_springs: [Spring::new(0.0); 5],
            vol_spring: Spring::new(0.0),
            brightness_spring: Spring::new(0.0),
            lyrics_btn_spring: Spring::new(0.0),
            lyrics_stage_open: false,
            lyrics_stage_spring: Spring::new(0.0),
            audio_picker: None,
            last_audio_picker: AudioPickerKind::Output,
            audio_picker_spring: Spring::new(0.0),
            initialized: false,
        }
    }
}

impl ControlsAnimState {
    pub fn set_audio_picker(&mut self, picker: Option<AudioPickerKind>, reduced: bool) {
        if let Some(k) = picker {
            self.last_audio_picker = k;
            if self.lyrics_stage_open {
                self.lyrics_stage_open = false;
                self.lyrics_stage_spring.set_target(0.0);
                self.lyrics_btn_spring.set_target(0.0);
                if reduced {
                    self.lyrics_stage_spring.snap();
                    self.lyrics_btn_spring.snap();
                }
            }
        }
        self.audio_picker = picker;
        self.audio_picker_spring
            .set_target(if picker.is_some() { 1.0 } else { 0.0 });
        if reduced {
            self.audio_picker_spring.snap();
        }
    }

    pub fn set_lyrics_stage(&mut self, open: bool, reduced: bool) {
        self.lyrics_stage_open = open;
        self.lyrics_stage_spring
            .set_target(if open { 1.0 } else { 0.0 });
        self.lyrics_btn_spring
            .set_target(if open { 1.0 } else { 0.0 });
        if open && self.audio_picker.is_some() {
            self.audio_picker = None;
            self.audio_picker_spring.set_target(0.0);
            if reduced {
                self.audio_picker_spring.snap();
            }
        }
        if reduced {
            self.lyrics_stage_spring.snap();
            self.lyrics_btn_spring.snap();
        }
    }

    pub fn sync_targets(
        &mut self,
        snap: &ControlsSnapshot,
        snap_vol: bool,
        snap_brightness: bool,
        snap_all: bool,
    ) {
        let tiles = [
            (snap.wifi.supported && snap.wifi.on) as u8 as f32,
            (snap.bluetooth.supported && snap.bluetooth.on) as u8 as f32,
            (snap.night_light == Some(true)) as u8 as f32,
            (snap.dnd == Some(true)) as u8 as f32,
            snap.keep_awake as u8 as f32,
        ];
        for (sp, t) in self.tile_springs.iter_mut().zip(tiles) {
            sp.set_target(t);
        }
        self.vol_spring.set_target(if snap.master_muted {
            0.0
        } else {
            snap.master_vol as f32 / 100.0
        });
        self.brightness_spring
            .set_target(snap.brightness.unwrap_or(0) as f32 / 100.0);
        self.lyrics_btn_spring
            .set_target(self.lyrics_stage_open as u8 as f32);

        if snap_all || !self.initialized {
            for sp in &mut self.tile_springs {
                sp.snap();
            }
            self.vol_spring.snap();
            self.brightness_spring.snap();
            self.lyrics_btn_spring.snap();
            self.lyrics_stage_spring.snap();
            self.initialized = true;
        } else {
            if snap_vol {
                self.vol_spring.snap();
            }
            if snap_brightness {
                self.brightness_spring.snap();
            }
        }
    }

    pub fn is_animating(&self) -> bool {
        self.tile_springs.iter().any(|s| !s.is_settled(0.003))
            || !self.vol_spring.is_settled(0.003)
            || !self.brightness_spring.is_settled(0.003)
            || !self.lyrics_btn_spring.is_settled(0.003)
            || !self.lyrics_stage_spring.is_settled(0.004)
            || !self.audio_picker_spring.is_settled(0.004)
    }

    pub fn step(&mut self, dt: f32, profile: MotionProfile) {
        if profile == MotionProfile::Reduced {
            for sp in &mut self.tile_springs {
                sp.snap();
            }
            self.vol_spring.snap();
            self.brightness_spring.snap();
            self.lyrics_btn_spring.snap();
            self.lyrics_stage_spring.snap();
            self.audio_picker_spring.snap();
            return;
        }
        let tile_zeta = if profile == MotionProfile::Bouncy {
            0.78
        } else {
            0.96
        };
        for sp in &mut self.tile_springs {
            sp.step(dt, 26.0, tile_zeta);
            if sp.is_settled(0.003) {
                sp.snap();
            }
        }
        self.lyrics_btn_spring.step(dt, 26.0, tile_zeta);
        if self.lyrics_btn_spring.is_settled(0.003) {
            self.lyrics_btn_spring.snap();
        }
        let picker_zeta = if profile == MotionProfile::Bouncy {
            0.84
        } else {
            0.98
        };
        self.lyrics_stage_spring.step(dt, 22.0, picker_zeta);
        if self.lyrics_stage_spring.is_settled(0.004) {
            self.lyrics_stage_spring.snap();
        }
        self.audio_picker_spring.step(dt, 22.0, picker_zeta);
        if self.audio_picker_spring.is_settled(0.004) {
            self.audio_picker_spring.snap();
        }
        self.vol_spring.step(dt, 28.0, 0.94);
        if self.vol_spring.is_settled(0.003) {
            self.vol_spring.snap();
        }
        self.brightness_spring.step(dt, 28.0, 0.94);
        if self.brightness_spring.is_settled(0.003) {
            self.brightness_spring.snap();
        }
    }
}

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
    anim: &ControlsAnimState,
    out_rects: &mut ControlsHitRects,
) {
    let s = i18n::strings(cfg.language);
    out_rects.app_bars.clear();
    out_rects.master_vol_bar = RectF::new(0.0, 0.0, 0.0, 0.0);
    out_rects.brightness_bar = RectF::new(0.0, 0.0, 0.0, 0.0);

    let white = Rgba::rgba8(245, 245, 247, 0.96);
    let warm_white = Rgba::rgba8(255, 244, 214, 0.96);
    let obsidian = Rgba::rgba8(10, 11, 14, 0.96);
    let track_bg = theme.surface_elevated;

    // 1. Pixel-accurate full-width Volume capsule slider (0..100% maps across ENTIRE pill!)
    let pill_h = 34.0;
    let vol_r = RectF::new(area.x, area.y + 2.0, area.w, pill_h);
    let vol_frac = if anim.initialized {
        anim.vol_spring.pos.clamp(0.0, 1.0)
    } else if snap.master_muted {
        0.0
    } else {
        snap.master_vol as f32 / 100.0
    };
    p.fill_round_rect(vol_r, pill_h * 0.5, track_bg);
    p.stroke_round_rect(vol_r, pill_h * 0.5, 1.0, theme.border);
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

    // 1b. Compact dual Output / Input audio device selector pills
    let dev_gap = 8.0;
    let dev_y = vol_r.y + pill_h + 6.0;
    let dev_h = 28.0;
    let dev_w = (area.w - dev_gap) * 0.5;
    let out_r = RectF::new(area.x, dev_y, dev_w, dev_h);
    let in_r = RectF::new(area.x + dev_w + dev_gap, dev_y, dev_w, dev_h);
    let out_open = anim.audio_picker == Some(AudioPickerKind::Output);
    let in_open = anim.audio_picker == Some(AudioPickerKind::Input);

    let out_name = snap
        .output_devices
        .iter()
        .find(|d| d.is_default)
        .or_else(|| snap.output_devices.first())
        .map(|d| d.name.as_str())
        .unwrap_or(s.controls_audio_output);
    let in_name = snap
        .input_devices
        .iter()
        .find(|d| d.is_default)
        .or_else(|| snap.input_devices.first())
        .map(|d| d.name.as_str())
        .unwrap_or(s.controls_audio_input);

    let out_act = Action::ToggleAudioPicker(0);
    let out_hov = p.is_hovered(out_act);
    p.fill_round_rect(
        out_r,
        14.0,
        if out_open {
            Rgba::rgba8(255, 255, 255, 0.14)
        } else if out_hov {
            Rgba::rgba8(255, 255, 255, 0.10)
        } else {
            theme.surface_elevated
        },
    );
    p.stroke_round_rect(
        out_r,
        14.0,
        1.0,
        if out_open {
            Rgba::rgba8(255, 255, 255, 0.34)
        } else {
            theme.border
        },
    );
    p.fluent_icon(
        RectF::new(out_r.x + 8.0, out_r.y + 4.0, 20.0, 20.0),
        icons::VOLUME,
        12.0,
        if out_open { white } else { theme.text_secondary },
    );
    p.text(
        RectF::new(out_r.x + 30.0, out_r.y, out_r.w - 52.0, out_r.h),
        out_name,
        11.0,
        500,
        if out_open { white } else { theme.text_secondary },
        TextAlign::Left,
    );
    p.fluent_icon(
        RectF::new(out_r.x + out_r.w - 22.0, out_r.y + 4.0, 16.0, 20.0),
        icons::CHEVRON_DOWN,
        9.5,
        if out_open { white } else { theme.text_muted },
    );
    p.hit(out_r, out_act);

    let in_act = Action::ToggleAudioPicker(1);
    let in_hov = p.is_hovered(in_act);
    let mic_muted = snap.mic_muted == Some(true);
    let mic_btn = RectF::new(in_r.x + 2.0, in_r.y + 1.0, 26.0, 26.0);
    let mic_hov = p.is_hovered(Action::ToggleMicMute);
    p.fill_round_rect(
        in_r,
        14.0,
        if in_open {
            Rgba::rgba8(255, 255, 255, 0.14)
        } else if in_hov {
            Rgba::rgba8(255, 255, 255, 0.10)
        } else {
            theme.surface_elevated
        },
    );
    p.stroke_round_rect(
        in_r,
        14.0,
        1.0,
        if in_open {
            Rgba::rgba8(255, 255, 255, 0.34)
        } else {
            theme.border
        },
    );
    if mic_hov {
        p.fill_ellipse(
            mic_btn.x + 13.0,
            mic_btn.y + 13.0,
            11.0,
            11.0,
            Rgba::rgba8(255, 255, 255, 0.12),
        );
    }
    p.fluent_icon(
        mic_btn,
        if mic_muted { icons::MIC_OFF } else { icons::MIC },
        12.0,
        if mic_muted {
            Rgba::rgba8(251, 113, 133, 0.96)
        } else if in_open {
            white
        } else {
            theme.text_secondary
        },
    );
    p.text(
        RectF::new(in_r.x + 30.0, in_r.y, in_r.w - 52.0, in_r.h),
        in_name,
        11.0,
        500,
        if in_open { white } else { theme.text_secondary },
        TextAlign::Left,
    );
    p.fluent_icon(
        RectF::new(in_r.x + in_r.w - 22.0, in_r.y + 4.0, 16.0, 20.0),
        icons::CHEVRON_DOWN,
        9.5,
        if in_open { white } else { theme.text_muted },
    );
    p.hit(in_r, in_act);
    p.hit(mic_btn, Action::ToggleMicMute);

    // 1c. Spring-animated expandable audio device list
    let mut next_y = dev_y + dev_h + 8.0;
    let picker_t = anim.audio_picker_spring.pos.clamp(0.0, 1.0);
    if picker_t > 0.01 {
        let active_kind = anim.audio_picker.unwrap_or(anim.last_audio_picker);
        let devices = match active_kind {
            AudioPickerKind::Output => &snap.output_devices,
            AudioPickerKind::Input => &snap.input_devices,
        };
        let vis_rows = devices.len().clamp(1, 5);
        let full_h = 6.0 + vis_rows as f32 * 28.0;
        let cur_h = full_h * picker_t;
        let list_r = RectF::new(area.x, dev_y + dev_h + 6.0, area.w, cur_h);
        p.fill_round_rect(
            list_r,
            12.0,
            Rgba::rgba8(255, 255, 255, 0.055 * picker_t),
        );
        p.stroke_round_rect(
            list_r,
            12.0,
            1.0,
            theme.border.with_alpha(theme.border.a * picker_t),
        );
        p.push_clip(list_r);
        if devices.is_empty() {
            p.text(
                list_r,
                s.controls_audio_no_devices,
                11.0,
                450,
                theme.text_muted.with_alpha(theme.text_muted.a * picker_t),
                TextAlign::Center,
            );
        } else {
            for (idx, dev) in devices.iter().take(5).enumerate() {
                let row_slide = (1.0 - picker_t) * (6.0 + idx as f32 * 2.5);
                let rr = RectF::new(
                    list_r.x + 5.0,
                    list_r.y + 4.0 + idx as f32 * 28.0 + row_slide,
                    list_r.w - 10.0,
                    26.0,
                );
                let act = match active_kind {
                    AudioPickerKind::Output => Action::SelectOutputDevice(idx),
                    AudioPickerKind::Input => Action::SelectInputDevice(idx),
                };
                let hov = anim.audio_picker.is_some() && p.is_hovered(act);
                if dev.is_default {
                    p.fill_round_rect(
                        rr,
                        9.0,
                        Rgba::rgba8(255, 255, 255, (if hov { 0.16 } else { 0.11 }) * picker_t),
                    );
                } else if hov {
                    p.fill_round_rect(rr, 9.0, Rgba::rgba8(255, 255, 255, 0.08 * picker_t));
                }
                if dev.is_default {
                    p.fluent_icon(
                        RectF::new(rr.x + 6.0, rr.y + 3.0, 20.0, 20.0),
                        icons::CHECK,
                        11.0,
                        white.with_alpha(picker_t),
                    );
                }
                p.text(
                    RectF::new(rr.x + 28.0, rr.y, rr.w - 36.0, rr.h),
                    &dev.name,
                    11.2,
                    if dev.is_default { 600 } else { 450 },
                    if dev.is_default {
                        white.with_alpha(picker_t)
                    } else {
                        theme.text_secondary.with_alpha(theme.text_secondary.a * picker_t)
                    },
                    TextAlign::Left,
                );
                if anim.audio_picker.is_some() {
                    p.hit(rr, act);
                }
            }
        }
        p.pop_clip();
        next_y += cur_h + 6.0 * picker_t;
    }

    // 2. Pixel-accurate full-width Brightness capsule slider
    let br_r = RectF::new(area.x, next_y, area.w, pill_h);
    let br_avail = snap.brightness.is_some();
    let br_pct = snap.brightness.unwrap_or(0);
    let br_frac = if anim.initialized {
        anim.brightness_spring.pos.clamp(0.0, 1.0)
    } else {
        br_pct as f32 / 100.0
    };
    p.fill_round_rect(br_r, pill_h * 0.5, track_bg);
    p.stroke_round_rect(br_r, pill_h * 0.5, 1.0, theme.border);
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
            s.controls_snip_tile,
            "Alt+Shift+S",
            false,
            true,
            Action::StartRegionSnip,
            icons::SNIP,
        ),
    ];

    for (idx, (label, val, active, enabled, action, glyph)) in tiles.iter().enumerate() {
        let col = (idx % 3) as f32;
        let row = (idx / 3) as f32;
        let tr = RectF::new(area.x + col * (tw + gap), grid_y + row * (th + gap), tw, th);
        let hov = *enabled && p.is_hovered(*action);
        let act_t = if idx < 5 {
            if anim.initialized {
                anim.tile_springs[idx].pos.clamp(0.0, 1.0)
            } else if *active {
                1.0
            } else {
                0.0
            }
        } else {
            0.0
        };
        let off_bg = if hov {
            Rgba::rgba8(255, 255, 255, 0.14)
        } else {
            theme.surface_elevated
        };
        let on_bg = if hov {
            Rgba::rgba8(255, 255, 255, 1.0)
        } else {
            white
        };
        let bg = lerp_rgba(off_bg, on_bg, act_t);
        p.fill_round_rect(tr, 14.0, bg);
        if act_t < 0.98 {
            p.stroke_round_rect(
                tr,
                14.0,
                1.0,
                theme.border.with_alpha(theme.border.a * (1.0 - act_t)),
            );
        }

        let off_fg = if *enabled { white } else { theme.text_muted };
        let icon_fg = lerp_rgba(off_fg, obsidian, act_t);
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
            lerp_rgba(off_fg, obsidian, act_t),
            TextAlign::Left,
        );
        p.text(
            RectF::new(tr.x + 40.0, tr.y + 24.0, tr.w - 48.0, 15.0),
            val,
            10.0,
            500,
            lerp_rgba(theme.text_muted, obsidian.with_alpha(0.65), act_t),
            TextAlign::Left,
        );
        if *enabled {
            p.hit(tr, *action);
        }
    }

    // 4. Clean borderless per-app audio mixer (up to 3 active streams)
    let mut ry = grid_y + th * 2.0 + gap + 8.0;
    for app in snap.apps.iter().take(3) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_anim_state_converges_and_snaps_on_drag() {
        let mut snap = ControlsSnapshot::default();
        snap.wifi.supported = true;
        snap.wifi.on = false;
        snap.master_vol = 50;
        snap.brightness = Some(40);

        let mut anim = ControlsAnimState::default();
        anim.sync_targets(&snap, false, false, false);
        assert!(!anim.is_animating());
        assert_eq!(anim.vol_spring.pos, 0.5);

        snap.wifi.on = true;
        snap.master_vol = 80;
        snap.brightness = Some(75);
        anim.sync_targets(&snap, true, false, false);
        // Active drag snaps volume immediately while wifi & brightness glide smoothly
        assert_eq!(anim.vol_spring.pos, 0.8);
        assert!(anim.is_animating());

        for _ in 0..80 {
            anim.step(1.0 / 60.0, MotionProfile::Bouncy);
        }
        assert!(!anim.is_animating());
        assert_eq!(anim.tile_springs[0].pos, 1.0);
        assert_eq!(anim.brightness_spring.pos, 0.75);

        // Lyrics stage opens smoothly and mutually excludes audio picker.
        anim.set_audio_picker(Some(AudioPickerKind::Output), false);
        assert!(anim.is_animating());
        for _ in 0..80 {
            anim.step(1.0 / 60.0, MotionProfile::Bouncy);
        }
        assert!(!anim.is_animating());
        assert_eq!(anim.audio_picker_spring.pos, 1.0);

        anim.set_lyrics_stage(true, false);
        assert!(anim.lyrics_stage_open);
        assert_eq!(anim.audio_picker, None);
        for _ in 0..80 {
            anim.step(1.0 / 60.0, MotionProfile::Bouncy);
        }
        assert!(!anim.is_animating());
        assert_eq!(anim.lyrics_stage_spring.pos, 1.0);
        assert_eq!(anim.lyrics_btn_spring.pos, 1.0);
        assert_eq!(anim.audio_picker_spring.pos, 0.0);

        anim.set_audio_picker(Some(AudioPickerKind::Input), true);
        assert!(!anim.lyrics_stage_open);
        assert_eq!(anim.lyrics_stage_spring.pos, 0.0);
        assert_eq!(anim.audio_picker_spring.pos, 1.0);
        anim.set_audio_picker(None, true);
        assert_eq!(anim.audio_picker_spring.pos, 0.0);
    }
}
