//! Embedded Settings panel rendered directly inside the Dynamic Island (`536×416`).
//! Shares the same GPU concave-ear notch, frosted Acrylic glass, and 180Hz morphing
//! as every other panel — zero separate Win32 window!

use crate::config::{
    AccentMode, AiConfig, AiProvider, Backdrop, Config, IdleFace, Lang, MotionProfile, OpenTrigger,
    Rgba, Theme,
};
use crate::i18n;
use crate::presence::RectF;
use crate::ui::{Action, Painter, ScrollView, TextAlign, TextField};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    General,
    Ai,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsAiField {
    BaseUrl,
    ApiKey,
    Model,
}

impl SettingsAiField {
    pub fn from_code(code: u8) -> Self {
        match code {
            1 => Self::ApiKey,
            2 => Self::Model,
            _ => Self::BaseUrl,
        }
    }

    pub fn code(self) -> u8 {
        match self {
            Self::BaseUrl => 0,
            Self::ApiKey => 1,
            Self::Model => 2,
        }
    }
}

#[derive(Default)]
pub struct InlineSettingsState {
    pub open: bool,
    pub tab: SettingsTab,
    pub scroll: ScrollView,
    pub opacity_bar_rect: RectF,
    pub backup_note: bool,
    pub url_field: TextField,
    pub key_field: TextField,
    pub model_field: TextField,
    pub focused_ai: Option<SettingsAiField>,
    pub ai_status: Option<(bool, String)>,
    pub ai_testing: bool,
}

impl InlineSettingsState {
    pub fn sync_ai_fields(&mut self, ai: &AiConfig) {
        self.url_field.set_text(&ai.base_url);
        self.key_field.set_text(&ai.api_key);
        self.model_field.set_text(&ai.model);
    }

    pub fn active_field_mut(&mut self) -> Option<&mut TextField> {
        self.focused_ai.map(|f| match f {
            SettingsAiField::BaseUrl => &mut self.url_field,
            SettingsAiField::ApiKey => &mut self.key_field,
            SettingsAiField::Model => &mut self.model_field,
        })
    }

    pub fn field_mut(&mut self, f: SettingsAiField) -> &mut TextField {
        match f {
            SettingsAiField::BaseUrl => &mut self.url_field,
            SettingsAiField::ApiKey => &mut self.key_field,
            SettingsAiField::Model => &mut self.model_field,
        }
    }

    pub fn build_ai_config(&self, current: &AiConfig) -> AiConfig {
        AiConfig {
            provider: current.provider,
            base_url: self.url_field.text.trim().to_string(),
            api_key: self.key_field.text.trim().to_string(),
            model: self.model_field.text.trim().to_string(),
            web_search: current.web_search,
            thinking_enabled: current.thinking_enabled,
        }
    }
}

pub(crate) fn mask_secret(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    if chars.len() <= 8 {
        return "•".repeat(chars.len());
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}••••••{tail}")
}

fn intersect_rect(a: RectF, b: RectF) -> Option<RectF> {
    let left = a.x.max(b.x);
    let top = a.y.max(b.y);
    let right = (a.x + a.w).min(b.x + b.w);
    let bottom = (a.y + a.h).min(b.y + b.h);
    let w = right - left;
    let h = bottom - top;
    if w > 0.5 && h > 0.5 {
        Some(RectF::new(left, top, w, h))
    } else {
        None
    }
}

fn clipped_hit(p: &mut Painter, rect: RectF, clip: RectF, action: Action) {
    if let Some(vis) = intersect_rect(rect, clip) {
        p.hit(vis, action);
    }
}

pub fn draw_settings_panel(
    p: &mut Painter,
    area: RectF,
    cfg: &Config,
    theme: &Theme,
    st: &mut InlineSettingsState,
    caret_visible: bool,
) -> f32 {
    let s = i18n::strings(cfg.language);
    let white = Rgba::rgba8(245, 245, 247, 0.96);
    let obsidian = Rgba::rgba8(10, 11, 14, 0.96);
    let transparent = Rgba::rgba8(0, 0, 0, 0.0);

    // Top sub-tab bar (常规 / AI 模型) + subtle 返回 button
    let top_y = area.y + 2.0;
    let mut tx = area.x;
    for (label, tab, code) in [
        (s.settings_tab_general, SettingsTab::General, 0u8),
        (s.settings_tab_ai, SettingsTab::Ai, 1u8),
    ] {
        let active = st.tab == tab;
        let pw = (p.measure_text_width(label, 11.5, 550) + 26.0).max(62.0);
        let pr = RectF::new(tx, top_y, pw, 26.0);
        p.pill_button(
            pr,
            label,
            if active {
                Rgba::rgba8(255, 255, 255, 0.14)
            } else {
                transparent
            },
            if active { white } else { theme.text_muted },
            None,
            Action::SetSettingsTab(code),
        );
        tx += pw + 6.0;
    }

    let back_w = (p.measure_text_width(s.settings_back, 11.0, 500) + 22.0).max(52.0);
    let back_r = RectF::new(area.x + area.w - back_w, top_y + 1.0, back_w, 24.0);
    p.pill_button(
        back_r,
        s.settings_back,
        Rgba::rgba8(255, 255, 255, 0.06),
        theme.text_secondary,
        None,
        Action::CloseSettings,
    );

    // Scrollable body viewport (right 8px lane reserved for subtle scrollbar thumb)
    let list_r = RectF::new(area.x, area.y + 36.0, area.w - 8.0, (area.h - 38.0).max(40.0));
    let x = list_r.x;
    let w = list_r.w;
    let start_y = list_r.y - st.scroll.offset;
    let mut y = start_y;

    p.push_clip(list_r);

    match st.tab {
        SettingsTab::General => {
            let mut seg_row = |label: &str, opts: &[(&str, bool, Action)]| {
                let row_h = 34.0;
                p.text(
                    RectF::new(x, y, 160.0, 28.0),
                    label,
                    12.0,
                    450,
                    theme.text_secondary,
                    TextAlign::Left,
                );
                let count = opts.len() as f32;
                let group_w = 264.0;
                let gx = x + w - group_w;
                p.fill_round_rect(
                    RectF::new(gx, y + 1.0, group_w, 26.0),
                    13.0,
                    Rgba::rgba8(255, 255, 255, 0.07),
                );
                let sw = group_w / count;
                for (i, (txt, active, act)) in opts.iter().enumerate() {
                    let br = RectF::new(gx + i as f32 * sw + 2.0, y + 3.0, sw - 4.0, 22.0);
                    if *active {
                        p.fill_round_rect(br, 11.0, white);
                    }
                    p.text(
                        br,
                        txt,
                        11.0,
                        if *active { 600 } else { 450 },
                        if *active { obsidian } else { theme.text_secondary },
                        TextAlign::Center,
                    );
                    clipped_hit(p, br, list_r, *act);
                }
                y += row_h;
            };

            seg_row(
                s.settings_lang,
                &[
                    ("中文", cfg.language == Lang::Zh, Action::SetLang(Lang::Zh)),
                    ("English", cfg.language == Lang::En, Action::SetLang(Lang::En)),
                ],
            );
            seg_row(
                s.settings_idle_face,
                &[
                    (
                        s.face_tool,
                        cfg.idle_face == IdleFace::Tool,
                        Action::SetIdleFace(IdleFace::Tool),
                    ),
                    (
                        s.face_eyes,
                        cfg.idle_face == IdleFace::Eyes,
                        Action::SetIdleFace(IdleFace::Eyes),
                    ),
                ],
            );
            seg_row(
                s.settings_backdrop,
                &[
                    (
                        s.backdrop_glass,
                        cfg.backdrop == Backdrop::Glass,
                        Action::SetBackdrop(Backdrop::Glass),
                    ),
                    (
                        s.backdrop_solid,
                        cfg.backdrop == Backdrop::Solid,
                        Action::SetBackdrop(Backdrop::Solid),
                    ),
                ],
            );
            seg_row(
                s.settings_accent,
                &[
                    (
                        s.accent_cyan,
                        cfg.accent_mode == AccentMode::Cyan,
                        Action::SetAccent(AccentMode::Cyan),
                    ),
                    (
                        s.accent_wallpaper,
                        cfg.accent_mode == AccentMode::Wallpaper,
                        Action::SetAccent(AccentMode::Wallpaper),
                    ),
                    (
                        s.accent_windows,
                        cfg.accent_mode == AccentMode::Windows,
                        Action::SetAccent(AccentMode::Windows),
                    ),
                ],
            );
            seg_row(
                s.settings_trigger,
                &[
                    (
                        s.trigger_hover,
                        cfg.open_trigger == OpenTrigger::Hover,
                        Action::SetOpenTrigger(OpenTrigger::Hover),
                    ),
                    (
                        s.trigger_click,
                        cfg.open_trigger == OpenTrigger::Click,
                        Action::SetOpenTrigger(OpenTrigger::Click),
                    ),
                ],
            );
            seg_row(
                s.settings_motion,
                &[
                    (
                        s.motion_bouncy,
                        cfg.motion == MotionProfile::Bouncy,
                        Action::SetMotion(MotionProfile::Bouncy),
                    ),
                    (
                        s.motion_smooth,
                        cfg.motion == MotionProfile::Smooth,
                        Action::SetMotion(MotionProfile::Smooth),
                    ),
                    (
                        s.motion_reduced,
                        cfg.motion == MotionProfile::Reduced,
                        Action::SetMotion(MotionProfile::Reduced),
                    ),
                ],
            );

            // Live opacity slider (previews directly on the island itself!)
            p.text(
                RectF::new(x, y, 160.0, 28.0),
                &format!("{}  {}%", s.settings_opacity, cfg.opacity),
                12.0,
                450,
                theme.text_secondary,
                TextAlign::Left,
            );
            let bar = RectF::new(x + w - 264.0, y + 11.0, 264.0, 6.0);
            st.opacity_bar_rect = bar;
            let frac = (cfg.opacity.clamp(0, 100) as f32) / 100.0;
            p.progress_bar(bar, frac, Rgba::rgba8(255, 255, 255, 0.14), white, true);
            clipped_hit(
                p,
                RectF::new(bar.x - 4.0, y, bar.w + 8.0, 28.0),
                list_r,
                Action::SettingsOpacityStart,
            );
            y += 38.0;

            p.line(x, y, x + w, y, 1.0, Rgba::rgba8(255, 255, 255, 0.08));
            y += 10.0;

            for (label, on, act) in [
                (s.settings_show_date, cfg.clock_show_date, Action::ToggleShowDate),
                (s.settings_oled_hide, cfg.oled_hide, Action::ToggleOledHide),
                (s.settings_slim_max, cfg.slim_on_maximize, Action::ToggleSlimOnMax),
                (s.settings_hide_games, cfg.hide_in_games, Action::ToggleHideInGames),
                (
                    s.settings_synced_lyrics,
                    cfg.synced_lyrics,
                    Action::ToggleSyncedLyrics,
                ),
                (
                    s.settings_closed_lyrics,
                    cfg.closed_lyrics,
                    Action::ToggleClosedLyrics,
                ),
                (
                    s.settings_music_rhythm,
                    cfg.music_rhythm,
                    Action::ToggleMusicRhythm,
                ),
                (s.settings_osd_popups, cfg.osd_popups, Action::ToggleOsdPopups),
                (
                    s.settings_quick_search,
                    cfg.quick_search_enabled,
                    Action::ToggleQuickSearch,
                ),
                (
                    s.settings_quicklook,
                    cfg.quicklook_enabled,
                    Action::ToggleQuickLook,
                ),
                (s.settings_autostart, cfg.autostart, Action::ToggleAutostart),
            ] {
                let rr = RectF::new(x, y, w, 28.0);
                // Render visual toggle row without unclipped hit registration, then register clipped hit.
                let label_r = RectF::new(rr.x, rr.y, rr.w - 48.0, rr.h);
                p.text(label_r, label, 12.0, 450, theme.text_primary, TextAlign::Left);
                let sw = RectF::new(rr.x + rr.w - 38.0, rr.y + (rr.h - 20.0) * 0.5, 38.0, 20.0);
                let is_light_accent = (theme.accent.r + theme.accent.g + theme.accent.b) > 2.3;
                p.fill_round_rect(
                    sw,
                    10.0,
                    if on {
                        theme.accent
                    } else {
                        Rgba::rgba8(255, 255, 255, 0.16)
                    },
                );
                let knob_x = if on { sw.x + 20.0 } else { sw.x + 2.0 };
                p.fill_ellipse(
                    knob_x + 8.0,
                    sw.y + 10.0,
                    7.5,
                    7.5,
                    if on && is_light_accent {
                        obsidian
                    } else if on {
                        Rgba::rgba8(255, 255, 255, 0.98)
                    } else {
                        theme.text_muted.with_alpha(0.95)
                    },
                );
                clipped_hit(p, rr, list_r, act);
                y += 30.0;
            }

            y += 10.0;
            p.line(x, y, x + w, y, 1.0, Rgba::rgba8(255, 255, 255, 0.08));
            y += 12.0;

            let btn_w = 128.0;
            let exp_r = RectF::new(x, y, btn_w, 30.0);
            p.fill_round_rect(exp_r, 15.0, white);
            p.text(exp_r, s.settings_export, 11.5, 600, obsidian, TextAlign::Center);
            clipped_hit(p, exp_r, list_r, Action::ExportBackup);

            let dir_r = RectF::new(x + btn_w + 10.0, y, btn_w, 30.0);
            p.fill_round_rect(dir_r, 15.0, Rgba::rgba8(255, 255, 255, 0.09));
            p.text(dir_r, s.settings_open_folder, 11.5, 550, white, TextAlign::Center);
            clipped_hit(p, dir_r, list_r, Action::OpenDataFolder);

            if st.backup_note {
                p.text(
                    RectF::new(
                        x + btn_w * 2.0 + 22.0,
                        y,
                        (w - (btn_w * 2.0 + 22.0)).max(60.0),
                        30.0,
                    ),
                    s.settings_backup_ok,
                    10.5,
                    500,
                    Rgba::rgba8(110, 231, 183, 0.96),
                    TextAlign::Left,
                );
            }
            y += 40.0;
        }
        SettingsTab::Ai => {
            p.text(
                RectF::new(x, y, 160.0, 22.0),
                s.settings_ai_provider,
                12.0,
                500,
                theme.text_secondary,
                TextAlign::Left,
            );
            y += 24.0;
            let prov_bar = RectF::new(x, y, w, 32.0);
            p.fill_round_rect(prov_bar, 16.0, Rgba::rgba8(255, 255, 255, 0.07));
            let providers = [
                ("OpenAI / 兼容", AiProvider::OpenAi),
                ("Claude", AiProvider::Anthropic),
                ("Gemini", AiProvider::Gemini),
                ("Ollama", AiProvider::Ollama),
            ];
            let pw = w / 4.0;
            for (i, (label, prov)) in providers.into_iter().enumerate() {
                let br = RectF::new(x + i as f32 * pw + 3.0, y + 3.0, pw - 6.0, 26.0);
                let active = cfg.ai.provider == prov;
                if active {
                    p.fill_round_rect(br, 13.0, white);
                }
                p.text(
                    br,
                    label,
                    11.0,
                    if active { 600 } else { 450 },
                    if active { obsidian } else { theme.text_secondary },
                    TextAlign::Center,
                );
                clipped_hit(p, br, list_r, Action::SettingsAiProvider(prov));
            }
            y += 44.0;

            let fields = [
                (
                    s.settings_ai_base_url,
                    SettingsAiField::BaseUrl,
                    false,
                    &st.url_field,
                ),
                (
                    s.settings_ai_api_key,
                    SettingsAiField::ApiKey,
                    true,
                    &st.key_field,
                ),
                (
                    s.settings_ai_model,
                    SettingsAiField::Model,
                    false,
                    &st.model_field,
                ),
            ];
            for (label, fid, mask, field) in fields {
                p.text(
                    RectF::new(x, y, w, 18.0),
                    label,
                    11.5,
                    500,
                    theme.text_secondary,
                    TextAlign::Left,
                );
                y += 20.0;
                let paste_w = 56.0;
                let fr = RectF::new(x, y, w - paste_w - 8.0, 32.0);
                let focused = st.focused_ai == Some(fid);
                p.fill_round_rect(fr, 10.0, Rgba::rgba8(255, 255, 255, 0.06));
                if focused {
                    p.stroke_round_rect(fr, 10.0, 1.0, Rgba::rgba8(255, 255, 255, 0.36));
                }
                let display = if mask && !focused {
                    mask_secret(&field.text)
                } else if mask && focused {
                    "•".repeat(field.text.chars().count())
                } else {
                    field.text.clone()
                };
                let tx_in = fr.x + 12.0;
                let tw_in = fr.w - 24.0;
                p.push_clip(RectF::new(tx_in, fr.y, tw_in, fr.h));
                p.text(
                    RectF::new(tx_in, fr.y, tw_in, fr.h),
                    if display.is_empty() && !focused {
                        if fid == SettingsAiField::ApiKey && cfg.ai.is_local() {
                            "(optional for Ollama)"
                        } else {
                            ""
                        }
                    } else {
                        &display
                    },
                    11.5,
                    450,
                    if display.is_empty() {
                        theme.text_muted
                    } else {
                        white
                    },
                    TextAlign::Left,
                );
                if focused && caret_visible {
                    let pre = if mask {
                        "•".repeat(field.before_cursor().chars().count())
                    } else {
                        field.before_cursor().to_string()
                    };
                    let cw = p.measure_text_width(&pre, 11.5, 450);
                    p.text_cursor(
                        (tx_in + cw).min(fr.x + fr.w - 10.0),
                        fr.y + 8.5,
                        15.0,
                        white,
                    );
                }
                p.pop_clip();
                clipped_hit(p, fr, list_r, Action::SettingsAiFocus(fid.code()));

                let pr = RectF::new(fr.x + fr.w + 8.0, y, paste_w, 32.0);
                p.fill_round_rect(pr, 10.0, Rgba::rgba8(255, 255, 255, 0.09));
                p.text(pr, s.settings_ai_paste, 11.0, 500, white, TextAlign::Center);
                clipped_hit(p, pr, list_r, Action::SettingsAiPaste(fid.code()));

                y += 42.0;
            }

            p.line(x, y, x + w, y, 1.0, Rgba::rgba8(255, 255, 255, 0.08));
            y += 10.0;

            for (label, on, act) in [
                (
                    s.settings_ai_web,
                    cfg.ai.web_search,
                    Action::SettingsAiToggleWeb,
                ),
                (
                    s.settings_ai_thinking,
                    cfg.ai.thinking_enabled,
                    Action::SettingsAiToggleThink,
                ),
            ] {
                let rr = RectF::new(x, y, w, 28.0);
                let label_r = RectF::new(rr.x, rr.y, rr.w - 48.0, rr.h);
                p.text(label_r, label, 12.0, 450, theme.text_primary, TextAlign::Left);
                let sw = RectF::new(rr.x + rr.w - 38.0, rr.y + (rr.h - 20.0) * 0.5, 38.0, 20.0);
                let is_light_accent = (theme.accent.r + theme.accent.g + theme.accent.b) > 2.3;
                p.fill_round_rect(
                    sw,
                    10.0,
                    if on {
                        theme.accent
                    } else {
                        Rgba::rgba8(255, 255, 255, 0.16)
                    },
                );
                let knob_x = if on { sw.x + 20.0 } else { sw.x + 2.0 };
                p.fill_ellipse(
                    knob_x + 8.0,
                    sw.y + 10.0,
                    7.5,
                    7.5,
                    if on && is_light_accent {
                        obsidian
                    } else if on {
                        Rgba::rgba8(255, 255, 255, 0.98)
                    } else {
                        theme.text_muted.with_alpha(0.95)
                    },
                );
                clipped_hit(p, rr, list_r, act);
                y += 32.0;
            }

            y += 12.0;
            let save_r = RectF::new(x, y, 114.0, 32.0);
            p.fill_round_rect(save_r, 16.0, white);
            p.text(save_r, s.settings_ai_save, 12.0, 600, obsidian, TextAlign::Center);
            clipped_hit(p, save_r, list_r, Action::SettingsAiSave);

            let test_r = RectF::new(save_r.x + save_r.w + 10.0, y, 122.0, 32.0);
            p.fill_round_rect(test_r, 16.0, Rgba::rgba8(255, 255, 255, 0.09));
            p.text(
                test_r,
                if st.ai_testing {
                    s.settings_ai_testing
                } else {
                    s.settings_ai_test
                },
                11.5,
                550,
                white,
                TextAlign::Center,
            );
            clipped_hit(p, test_r, list_r, Action::SettingsAiTest);

            y += 42.0;
            if let Some((ok, msg)) = &st.ai_status {
                let box_r = RectF::new(x, y, w, 36.0);
                let tint = if *ok {
                    Rgba::rgba8(52, 211, 153, 0.14)
                } else {
                    Rgba::rgba8(244, 63, 94, 0.16)
                };
                let fg = if *ok {
                    Rgba::rgba8(110, 231, 183, 0.98)
                } else {
                    Rgba::rgba8(251, 113, 133, 0.98)
                };
                p.fill_round_rect(box_r, 10.0, tint);
                p.text_wrap(
                    RectF::new(box_r.x + 12.0, box_r.y + 4.0, box_r.w - 24.0, box_r.h - 8.0),
                    msg,
                    11.0,
                    500,
                    fg,
                    TextAlign::Left,
                );
                y += 44.0;
            }
        }
    }

    p.pop_clip();

    let total_h = (y - start_y).max(0.0);
    // Slim subtle scrollbar thumb when content overflows
    if total_h > list_r.h + 2.0 {
        let track_x = area.x + area.w - 4.0;
        let thumb_h = (list_r.h * (list_r.h / total_h)).clamp(28.0, list_r.h);
        let max_off = (total_h - list_r.h).max(1.0);
        let frac = (st.scroll.offset / max_off).clamp(0.0, 1.0);
        let thumb_y = list_r.y + (list_r.h - thumb_h) * frac;
        p.fill_round_rect(
            RectF::new(track_x, thumb_y, 3.0, thumb_h),
            1.5,
            Rgba::rgba8(255, 255, 255, 0.22),
        );
    }

    total_h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_secret_handles_empty_short_and_long() {
        assert_eq!(mask_secret(""), "");
        assert_eq!(mask_secret("1234"), "••••");
        assert_eq!(mask_secret("12345678"), "••••••••");
        assert_eq!(mask_secret("sk-1234567890abcd"), "sk-1••••••abcd");
    }

    #[test]
    fn ai_field_codes_roundtrip() {
        for f in [
            SettingsAiField::BaseUrl,
            SettingsAiField::ApiKey,
            SettingsAiField::Model,
        ] {
            assert_eq!(SettingsAiField::from_code(f.code()), f);
        }
        assert_eq!(SettingsAiField::from_code(99), SettingsAiField::BaseUrl);
    }
}
