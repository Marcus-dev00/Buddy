//! Embedded Settings panel rendered directly inside the Dynamic Island (`536×416` / `536×392`).
//! Shares the same GPU concave-ear notch, frosted Acrylic glass, and 180Hz morphing
//! as every other panel — plus spring-sliding sub-tab pill, directional slide-fade body
//! transitions, spring-sliding segmented thumbs, animated toggle switches, and smooth scroll.

use crate::ai::{match_preset, AI_PRESETS};
use crate::anim::Spring;
use crate::config::{
    AccentMode, AiConfig, AiProvider, Backdrop, ClockFont, Config, IdleFace, IslandSize, Lang,
    MotionProfile, OpenTrigger, PillWidget, Rgba, Theme,
};
use crate::i18n;
use crate::presence::RectF;
use crate::ui::{Action, Painter, ScrollView, TextAlign, TextField};
use crate::updater::{AvailableUpdate, CURRENT_VERSION};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateUiState {
    #[default]
    Idle,
    Checking,
    UpToDate(String),
    Available(AvailableUpdate),
    Downloading {
        version: String,
        percent: u8,
    },
    Error(String),
}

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

pub struct InlineSettingsState {
    pub open: bool,
    pub tab: SettingsTab,
    pub scroll: ScrollView,
    pub scroll_target: f32,
    pub opacity_bar_rect: RectF,
    pub backup_note: bool,
    pub url_field: TextField,
    pub key_field: TextField,
    pub model_field: TextField,
    pub weather_city_field: TextField,
    pub focused_ai: Option<SettingsAiField>,
    pub focused_weather_city: bool,
    pub ai_status: Option<(bool, String)>,
    pub ai_testing: bool,
    pub update_state: UpdateUiState,
    // Spring animation states (on-demand 10ms timer for controls/scroll ONLY — sub-tab pill runs 180Hz on GPU!)
    anim_initialized: bool,
    pub seg_springs: [Spring; 10],
    pub toggle_springs: [Spring; 16],
}

impl Default for InlineSettingsState {
    fn default() -> Self {
        Self {
            open: false,
            tab: SettingsTab::General,
            scroll: ScrollView::default(),
            scroll_target: 0.0,
            opacity_bar_rect: RectF::default(),
            backup_note: false,
            url_field: TextField::default(),
            key_field: TextField::default(),
            model_field: TextField::default(),
            weather_city_field: TextField::default(),
            focused_ai: None,
            focused_weather_city: false,
            ai_status: None,
            ai_testing: false,
            update_state: UpdateUiState::Idle,
            anim_initialized: false,
            seg_springs: [Spring::new(0.0); 10],
            toggle_springs: [Spring::new(0.0); 16],
        }
    }
}

impl InlineSettingsState {
    fn config_seg_targets(cfg: &Config) -> [f32; 10] {
        [
            match cfg.language {
                Lang::Zh => 0.0,
                Lang::En => 1.0,
            },
            match cfg.idle_face {
                IdleFace::Tool => 0.0,
                IdleFace::Eyes => 1.0,
            },
            match cfg.backdrop {
                Backdrop::Glass => 0.0,
                Backdrop::Solid => 1.0,
            },
            match cfg.accent_mode {
                AccentMode::Cyan => 0.0,
                AccentMode::Wallpaper => 1.0,
                AccentMode::Windows => 2.0,
            },
            match cfg.open_trigger {
                OpenTrigger::Hover => 0.0,
                OpenTrigger::Click => 1.0,
            },
            match cfg.motion {
                MotionProfile::Bouncy => 0.0,
                MotionProfile::Smooth => 1.0,
                MotionProfile::Reduced => 2.0,
            },
            match cfg.ai.provider {
                AiProvider::OpenAi => 0.0,
                AiProvider::Anthropic => 1.0,
                AiProvider::Gemini => 2.0,
                AiProvider::Ollama => 3.0,
            },
            cfg.clock_font.code() as f32,
            cfg.pill_widget.code() as f32,
            cfg.island_size.code() as f32,
        ]
    }

    fn config_toggle_targets(cfg: &Config) -> [f32; 16] {
        [
            cfg.clock_show_date as u8 as f32,
            cfg.oled_hide as u8 as f32,
            cfg.slim_on_maximize as u8 as f32,
            cfg.hide_in_games as u8 as f32,
            cfg.synced_lyrics as u8 as f32,
            cfg.closed_lyrics as u8 as f32,
            cfg.music_rhythm as u8 as f32,
            cfg.osd_popups as u8 as f32,
            cfg.quick_search_enabled as u8 as f32,
            cfg.quicklook_enabled as u8 as f32,
            cfg.autostart as u8 as f32,
            cfg.ai.web_search as u8 as f32,
            cfg.ai.thinking_enabled as u8 as f32,
            cfg.clock_show_seconds as u8 as f32,
            cfg.notif_takeover as u8 as f32,
            cfg.notif_sound as u8 as f32,
        ]
    }

    pub fn sync_anim_targets(&mut self, cfg: &Config, snap: bool) {
        let segs = Self::config_seg_targets(cfg);
        for (sp, t) in self.seg_springs.iter_mut().zip(segs) {
            sp.set_target(t);
        }
        let toggles = Self::config_toggle_targets(cfg);
        for (sp, t) in self.toggle_springs.iter_mut().zip(toggles) {
            sp.set_target(t);
        }
        if snap || !self.anim_initialized {
            for sp in &mut self.seg_springs {
                sp.snap();
            }
            for sp in &mut self.toggle_springs {
                sp.snap();
            }
            self.scroll_target = self.scroll.offset;
            self.anim_initialized = true;
        }
    }

    pub fn wheel_smooth(&mut self, delta: f32, profile: MotionProfile) {
        self.scroll_target = (self.scroll_target - delta).clamp(0.0, self.scroll.max_offset());
        if profile == MotionProfile::Reduced {
            self.scroll.offset = self.scroll_target;
        }
    }

    pub fn is_animating(&self) -> bool {
        self.seg_springs.iter().any(|s| !s.is_settled(0.002))
            || self.toggle_springs.iter().any(|s| !s.is_settled(0.003))
            || (self.scroll.offset - self.scroll_target).abs() > 0.35
    }

    pub fn step_animations(&mut self, dt: f32, profile: MotionProfile) {
        if profile == MotionProfile::Reduced {
            for sp in &mut self.seg_springs {
                sp.snap();
            }
            for sp in &mut self.toggle_springs {
                sp.snap();
            }
            self.scroll.offset = self.scroll_target;
            return;
        }

        let (omega, zeta) = match profile {
            MotionProfile::Bouncy => (24.0, 0.68),
            MotionProfile::Smooth => (26.0, 0.96),
            MotionProfile::Reduced => unreachable!(),
        };
        let tog_zeta = if profile == MotionProfile::Bouncy {
            0.72
        } else {
            0.96
        };

        for sp in &mut self.seg_springs {
            sp.step(dt, omega, zeta);
            if sp.is_settled(0.002) {
                sp.snap();
            }
        }

        for sp in &mut self.toggle_springs {
            sp.step(dt, 28.0, tog_zeta);
            if sp.is_settled(0.003) {
                sp.snap();
            }
        }

        let diff = self.scroll_target - self.scroll.offset;
        if diff.abs() <= 0.35 {
            self.scroll.offset = self.scroll_target;
        } else {
            let k = 1.0 - (-dt.clamp(0.0, 0.05) * 18.0).exp();
            self.scroll.offset += diff * k;
        }
    }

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

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let k = t.clamp(0.0, 1.0);
    Rgba {
        r: lerp_f32(a.r, b.r, k),
        g: lerp_f32(a.g, b.g, k),
        b: lerp_f32(a.b, b.b, k),
        a: lerp_f32(a.a, b.a, k),
    }
}

fn brighten(c: Rgba, add: f32) -> Rgba {
    Rgba {
        r: (c.r + add).min(1.0),
        g: (c.g + add).min(1.0),
        b: (c.b + add).min(1.0),
        a: (c.a + add * 0.8).min(1.0),
    }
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

#[allow(clippy::too_many_arguments)]
fn draw_animated_toggle_row(
    p: &mut Painter,
    rr: RectF,
    list_r: RectF,
    label: &str,
    spring: Spring,
    accent: Rgba,
    obsidian: Rgba,
    fg: Rgba,
    muted: Rgba,
    act: Action,
) {
    let hov = p.is_hovered(act);
    if hov {
        p.fill_round_rect(
            RectF::new(rr.x - 4.0, rr.y, rr.w + 8.0, rr.h),
            8.0,
            Rgba::rgba8(255, 255, 255, 0.045),
        );
    }
    let label_r = RectF::new(rr.x, rr.y, rr.w - 48.0, rr.h);
    p.text(label_r, label, 12.0, 450, fg, TextAlign::Left);

    let t = spring.pos.clamp(0.0, 1.0);
    let sw = RectF::new(rr.x + rr.w - 38.0, rr.y + (rr.h - 20.0) * 0.5, 38.0, 20.0);
    let off_track = Rgba::rgba8(255, 255, 255, 0.16);
    p.fill_round_rect(sw, 10.0, lerp_rgba(off_track, accent, t));

    let is_light_accent = (accent.r + accent.g + accent.b) > 2.3;
    let on_knob = if is_light_accent {
        obsidian
    } else {
        Rgba::rgba8(255, 255, 255, 0.98)
    };
    let knob_col = lerp_rgba(muted.with_alpha(0.95), on_knob, t);
    let stretch = (spring.vel.abs() * 0.35).clamp(0.0, 2.2);
    let knob_cx = sw.x + 10.0 + spring.pos.clamp(-0.08, 1.08) * 18.0;
    p.fill_ellipse(knob_cx, sw.y + 10.0, 7.5 + stretch, 7.5, knob_col);

    clipped_hit(p, rr, list_r, act);
}

#[allow(clippy::too_many_arguments)]
fn draw_seg_row(
    p: &mut Painter,
    x: f32,
    y: &mut f32,
    w: f32,
    list_r: RectF,
    theme: &Theme,
    seg_springs: &[Spring],
    label: &str,
    seg_idx: usize,
    opts: &[(&str, Action)],
    white: Rgba,
    obsidian: Rgba,
) {
    let row_h = 34.0;
    p.text(
        RectF::new(x, *y, 160.0, 28.0),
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
        RectF::new(gx, *y + 1.0, group_w, 26.0),
        13.0,
        theme.surface_elevated,
    );
    let sw = group_w / count;
    let sp_pos = seg_springs[seg_idx].pos.clamp(-0.08, count - 0.92);
    let thumb_x = (gx + sp_pos * sw + 2.0).clamp(gx + 1.0, gx + group_w - sw + 1.0);
    p.fill_round_rect(
        RectF::new(thumb_x, *y + 3.0, sw - 4.0, 22.0),
        11.0,
        white,
    );

    for (i, (txt, act)) in opts.iter().enumerate() {
        let br = RectF::new(gx + i as f32 * sw + 2.0, *y + 3.0, sw - 4.0, 22.0);
        let active_w = (1.0 - (seg_springs[seg_idx].pos - i as f32).abs()).clamp(0.0, 1.0);
        let base = if p.is_hovered(*act) {
            white.with_alpha(0.85)
        } else {
            theme.text_secondary
        };
        p.text(
            br,
            txt,
            if opts.len() >= 5 { 10.0 } else { 11.0 },
            if active_w > 0.5 { 600 } else { 450 },
            lerp_rgba(base, obsidian, active_w),
            TextAlign::Center,
        );
        clipped_hit(p, br, list_r, *act);
    }
    *y += row_h;
}

pub fn draw_settings_panel(
    p: &mut Painter,
    area: RectF,
    cfg: &Config,
    theme: &Theme,
    st: &mut InlineSettingsState,
    caret_visible: bool,
    ollama_models: &[String],
) -> f32 {
    let s = i18n::strings(cfg.language);
    let white = Rgba::rgba8(245, 245, 247, 0.96);
    let obsidian = Rgba::rgba8(10, 11, 14, 0.96);

    // Top sub-tab bar (常规 / AI 模型) — active pill glides at 180Hz on GPU `sub_pill_visual`!
    let top_y = area.y + 2.0;
    let r0 = RectF::new(area.x + 2.0, top_y + 2.0, 76.0, 24.0);
    let r1 = RectF::new(area.x + 82.0, top_y + 2.0, 84.0, 24.0);

    // Hollow outline so the GPU `sub_pill_visual` behind `content_visual` shines through cleanly
    let track_r = RectF::new(area.x, top_y, 168.0, 28.0);
    p.stroke_round_rect(track_r, 14.0, 1.0, theme.border);

    for (r, label, tab, act) in [
        (r0, s.settings_tab_general, SettingsTab::General, Action::SetSettingsTab(0)),
        (r1, s.settings_tab_ai, SettingsTab::Ai, Action::SetSettingsTab(1)),
    ] {
        let active = st.tab == tab;
        let hov = p.is_hovered(act);
        p.text(
            r,
            label,
            11.5,
            if active { 600 } else { 500 },
            if active {
                white
            } else if hov {
                theme.text_secondary
            } else {
                theme.text_muted
            },
            TextAlign::Center,
        );
        p.hit(r, act);
    }

    let back_w = (p.measure_text_width(s.settings_back, 11.0, 500) + 22.0).max(52.0);
    let back_r = RectF::new(area.x + area.w - back_w, top_y + 2.0, back_w, 24.0);
    p.pill_button(
        back_r,
        s.settings_back,
        theme.surface_elevated,
        theme.text_secondary,
        None,
        Action::CloseSettings,
    );

    // Scrollable body viewport (right 8px lane reserved for subtle scrollbar thumb)
    let list_r = RectF::new(area.x, area.y + 38.0, area.w - 8.0, (area.h - 40.0).max(40.0));
    let x = list_r.x;
    let w = list_r.w;
    let start_y = list_r.y - st.scroll.offset;
    let mut y = start_y;

    p.push_clip(list_r);

    match st.tab {
        SettingsTab::General => {
            let mut seg_row = |label: &str, seg_idx: usize, opts: &[(&str, Action)]| {
                draw_seg_row(
                    p,
                    x,
                    &mut y,
                    w,
                    list_r,
                    theme,
                    &st.seg_springs,
                    label,
                    seg_idx,
                    opts,
                    white,
                    obsidian,
                );
            };

            seg_row(
                s.settings_lang,
                0,
                &[
                    ("中文", Action::SetLang(Lang::Zh)),
                    ("English", Action::SetLang(Lang::En)),
                ],
            );
            seg_row(
                s.settings_idle_face,
                1,
                &[
                    (s.face_tool, Action::SetIdleFace(IdleFace::Tool)),
                    (s.face_eyes, Action::SetIdleFace(IdleFace::Eyes)),
                ],
            );
            seg_row(
                s.settings_island_size,
                9,
                &[
                    (s.size_compact, Action::SetIslandSize(IslandSize::Compact)),
                    (s.size_normal, Action::SetIslandSize(IslandSize::Normal)),
                    (s.size_large, Action::SetIslandSize(IslandSize::Large)),
                ],
            );
            seg_row(
                s.settings_backdrop,
                2,
                &[
                    (s.backdrop_glass, Action::SetBackdrop(Backdrop::Glass)),
                    (s.backdrop_solid, Action::SetBackdrop(Backdrop::Solid)),
                ],
            );
            seg_row(
                s.settings_accent,
                3,
                &[
                    (s.accent_cyan, Action::SetAccent(AccentMode::Cyan)),
                    (
                        s.accent_wallpaper,
                        Action::SetAccent(AccentMode::Wallpaper),
                    ),
                    (s.accent_windows, Action::SetAccent(AccentMode::Windows)),
                ],
            );
            seg_row(
                s.settings_trigger,
                4,
                &[
                    (s.trigger_hover, Action::SetOpenTrigger(OpenTrigger::Hover)),
                    (s.trigger_click, Action::SetOpenTrigger(OpenTrigger::Click)),
                ],
            );
            seg_row(
                s.settings_motion,
                5,
                &[
                    (s.motion_bouncy, Action::SetMotion(MotionProfile::Bouncy)),
                    (s.motion_smooth, Action::SetMotion(MotionProfile::Smooth)),
                    (s.motion_reduced, Action::SetMotion(MotionProfile::Reduced)),
                ],
            );
            seg_row(
                s.settings_clock_font,
                7,
                &[
                    (s.font_modern, Action::SetClockFont(ClockFont::Modern)),
                    (s.font_geometric, Action::SetClockFont(ClockFont::Geometric)),
                    (s.font_mono, Action::SetClockFont(ClockFont::Mono)),
                    (s.font_serif, Action::SetClockFont(ClockFont::Serif)),
                ],
            );
            seg_row(
                s.settings_pill_widget,
                8,
                &[
                    (s.widget_none, Action::SetPillWidget(PillWidget::None)),
                    (s.widget_weather, Action::SetPillWidget(PillWidget::Weather)),
                    (s.widget_system, Action::SetPillWidget(PillWidget::System)),
                    (s.widget_network, Action::SetPillWidget(PillWidget::Network)),
                    (s.widget_battery, Action::SetPillWidget(PillWidget::Battery)),
                ],
            );

            if cfg.pill_widget == PillWidget::Weather {
                p.text(
                    RectF::new(x, y, 160.0, 28.0),
                    s.settings_weather_city,
                    12.0,
                    450,
                    theme.text_secondary,
                    TextAlign::Left,
                );
                let gx = x + w - 264.0;
                let btn_w = 56.0;
                let box_w = 264.0 - btn_w - 6.0;
                let box_r = RectF::new(gx, y + 1.0, box_w, 26.0);
                p.fill_round_rect(box_r, 8.0, Rgba::rgba8(255, 255, 255, 0.06));
                if st.focused_weather_city {
                    p.stroke_round_rect(box_r, 8.0, 1.0, white.with_alpha(0.55));
                } else {
                    p.stroke_round_rect(box_r, 8.0, 1.0, theme.border);
                }
                let txt = if st.weather_city_field.text.is_empty() {
                    s.settings_weather_city_hint
                } else {
                    st.weather_city_field.text.as_str()
                };
                let col = if st.weather_city_field.text.is_empty() {
                    theme.text_muted
                } else {
                    white
                };
                let txt_r = RectF::new(box_r.x + 10.0, box_r.y, box_r.w - 20.0, box_r.h);
                p.text(txt_r, txt, 11.0, 450, col, TextAlign::Left);
                if st.focused_weather_city && caret_visible {
                    let before = st.weather_city_field.before_cursor();
                    let cw = p
                        .measure_text_width(before, 11.0, 450)
                        .min(txt_r.w - 2.0);
                    p.text_cursor(txt_r.x + cw, box_r.y + 6.0, 14.0, white);
                }
                clipped_hit(p, box_r, list_r, Action::SettingsWeatherCityFocus);

                let apply_r = RectF::new(gx + box_w + 6.0, y + 1.0, btn_w, 26.0);
                let apply_bg = if p.is_hovered(Action::SettingsWeatherCityApply) {
                    brighten(white, 0.04)
                } else {
                    white
                };
                p.fill_round_rect(apply_r, 13.0, apply_bg);
                p.text(
                    apply_r,
                    s.settings_weather_apply,
                    11.0,
                    600,
                    obsidian,
                    TextAlign::Center,
                );
                clipped_hit(p, apply_r, list_r, Action::SettingsWeatherCityApply);
                y += 34.0;
            }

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
            st.opacity_bar_rect = RectF::new(list_r.x + w - 264.0, bar.y, bar.w, bar.h);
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

            for (spring_idx, label, act) in [
                (0usize, s.settings_show_date, Action::ToggleShowDate),
                (13usize, s.settings_show_seconds, Action::ToggleShowSeconds),
                (1usize, s.settings_oled_hide, Action::ToggleOledHide),
                (2usize, s.settings_slim_max, Action::ToggleSlimOnMax),
                (3usize, s.settings_hide_games, Action::ToggleHideInGames),
                (4usize, s.settings_synced_lyrics, Action::ToggleSyncedLyrics),
                (5usize, s.settings_closed_lyrics, Action::ToggleClosedLyrics),
                (6usize, s.settings_music_rhythm, Action::ToggleMusicRhythm),
                (7usize, s.settings_osd_popups, Action::ToggleOsdPopups),
                (14usize, s.settings_notif_takeover, Action::ToggleNotifTakeover),
                (15usize, s.settings_notif_sound, Action::ToggleNotifSound),
                (8usize, s.settings_quick_search, Action::ToggleQuickSearch),
                (9usize, s.settings_quicklook, Action::ToggleQuickLook),
                (10usize, s.settings_autostart, Action::ToggleAutostart),
            ] {
                draw_animated_toggle_row(
                    p,
                    RectF::new(x, y, w, 28.0),
                    list_r,
                    label,
                    st.toggle_springs[spring_idx],
                    theme.accent,
                    obsidian,
                    theme.text_primary,
                    theme.text_muted,
                    act,
                );
                y += 30.0;
            }

            y += 10.0;
            p.line(x, y, x + w, y, 1.0, Rgba::rgba8(255, 255, 255, 0.08));
            y += 12.0;

            let btn_w = 128.0;
            let exp_r = RectF::new(x, y, btn_w, 30.0);
            let exp_bg = if p.is_hovered(Action::ExportBackup) {
                brighten(white, 0.04)
            } else {
                white
            };
            p.fill_round_rect(exp_r, 15.0, exp_bg);
            p.text(exp_r, s.settings_export, 11.5, 600, obsidian, TextAlign::Center);
            clipped_hit(p, exp_r, list_r, Action::ExportBackup);

            let dir_r = RectF::new(x + btn_w + 10.0, y, btn_w, 30.0);
            let dir_bg = if p.is_hovered(Action::OpenDataFolder) {
                Rgba::rgba8(255, 255, 255, 0.16)
            } else {
                Rgba::rgba8(255, 255, 255, 0.09)
            };
            p.fill_round_rect(dir_r, 15.0, dir_bg);
            p.text(
                dir_r,
                s.settings_open_folder,
                11.5,
                550,
                white,
                TextAlign::Center,
            );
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

            p.line(x, y, x + w, y, 1.0, Rgba::rgba8(255, 255, 255, 0.08));
            y += 12.0;

            // Version & Updates card
            let is_downloading = matches!(st.update_state, UpdateUiState::Downloading { .. });
            let card_h = if is_downloading { 88.0 } else { 74.0 };
            let card_r = RectF::new(x, y, w, card_h);
            p.fill_round_rect(card_r, 12.0, Rgba::rgba8(255, 255, 255, 0.045));
            p.stroke_round_rect(card_r, 12.0, 1.0, theme.border);

            let top_row_y = y + 10.0;
            p.text(
                RectF::new(x + 14.0, top_row_y, 50.0, 26.0),
                "Buddy",
                12.5,
                600,
                white,
                TextAlign::Left,
            );
            let ver_label = format!("v{CURRENT_VERSION}");
            let ver_w = (p.measure_text_width(&ver_label, 10.5, 600) + 16.0).max(46.0);
            let badge_x = x + 62.0;
            let badge_r = RectF::new(badge_x, top_row_y + 3.0, ver_w, 20.0);
            p.fill_round_rect(badge_r, 10.0, Rgba::rgba8(56, 189, 248, 0.16));
            p.text(
                badge_r,
                &ver_label,
                10.5,
                600,
                Rgba::rgba8(125, 211, 252, 0.96),
                TextAlign::Center,
            );
            p.text(
                RectF::new(badge_x + ver_w + 8.0, top_row_y, 72.0, 26.0),
                "Pure Rust",
                10.5,
                450,
                theme.text_muted,
                TextAlign::Left,
            );

            // Right action buttons: [Releases] [Check / Update Now / Checking]
            let primary_w = 92.0;
            let rel_w = 64.0;
            let primary_r = RectF::new(x + w - 12.0 - primary_w, top_row_y, primary_w, 26.0);
            let rel_r = RectF::new(primary_r.x - 8.0 - rel_w, top_row_y, rel_w, 26.0);

            let rel_bg = if p.is_hovered(Action::SettingsOpenReleases) {
                Rgba::rgba8(255, 255, 255, 0.16)
            } else {
                Rgba::rgba8(255, 255, 255, 0.08)
            };
            p.fill_round_rect(rel_r, 13.0, rel_bg);
            p.text(
                rel_r,
                s.settings_open_releases,
                11.0,
                500,
                theme.text_secondary,
                TextAlign::Center,
            );
            clipped_hit(p, rel_r, list_r, Action::SettingsOpenReleases);

            match &st.update_state {
                UpdateUiState::Available(_) => {
                    let act = Action::SettingsInstallUpdate;
                    let bg = if p.is_hovered(act) {
                        Rgba::rgba8(125, 211, 252, 0.98)
                    } else {
                        Rgba::rgba8(56, 189, 248, 0.94)
                    };
                    p.fill_round_rect(primary_r, 13.0, bg);
                    p.text(
                        primary_r,
                        s.settings_install_update,
                        11.0,
                        650,
                        obsidian,
                        TextAlign::Center,
                    );
                    clipped_hit(p, primary_r, list_r, act);
                }
                UpdateUiState::Checking => {
                    p.fill_round_rect(primary_r, 13.0, Rgba::rgba8(255, 255, 255, 0.1));
                    p.text(
                        primary_r,
                        s.settings_checking_update,
                        11.0,
                        500,
                        theme.text_muted,
                        TextAlign::Center,
                    );
                }
                UpdateUiState::Downloading { percent, .. } => {
                    let txt = format!("{} {}%", s.settings_downloading_update, percent);
                    p.fill_round_rect(primary_r, 13.0, Rgba::rgba8(56, 189, 248, 0.16));
                    p.text(
                        primary_r,
                        &txt,
                        10.5,
                        600,
                        Rgba::rgba8(125, 211, 252, 0.96),
                        TextAlign::Center,
                    );
                }
                UpdateUiState::Idle | UpdateUiState::UpToDate(_) | UpdateUiState::Error(_) => {
                    let act = Action::SettingsCheckUpdate;
                    let bg = if p.is_hovered(act) {
                        brighten(white, 0.04)
                    } else {
                        white
                    };
                    p.fill_round_rect(primary_r, 13.0, bg);
                    p.text(
                        primary_r,
                        s.settings_check_update,
                        11.0,
                        600,
                        obsidian,
                        TextAlign::Center,
                    );
                    clipped_hit(p, primary_r, list_r, act);
                }
            }

            // Status line
            let status_r = RectF::new(x + 14.0, y + 42.0, w - 28.0, 20.0);
            match &st.update_state {
                UpdateUiState::Idle => {
                    let mode_lbl = if crate::config::is_portable_mode() {
                        "Portable"
                    } else {
                        "Installed"
                    };
                    p.text(
                        status_r,
                        &format!("{} · {}", s.settings_version_tag, mode_lbl),
                        10.5,
                        450,
                        theme.text_muted,
                        TextAlign::Left,
                    );
                }
                UpdateUiState::Checking => {
                    p.text(
                        status_r,
                        s.settings_checking_update,
                        10.5,
                        450,
                        theme.text_muted,
                        TextAlign::Left,
                    );
                }
                UpdateUiState::UpToDate(v) => {
                    p.text(
                        status_r,
                        &format!("✓ {} (v{v})", s.settings_up_to_date),
                        10.5,
                        500,
                        Rgba::rgba8(110, 231, 183, 0.96),
                        TextAlign::Left,
                    );
                }
                UpdateUiState::Available(u) => {
                    let snippet: String = u
                        .notes
                        .lines()
                        .map(|l| l.trim().trim_start_matches(['#', '-', '*', ' ']))
                        .find(|l| !l.is_empty())
                        .unwrap_or("")
                        .chars()
                        .take(36)
                        .collect();
                    let msg = if snippet.is_empty() {
                        format!("● {} v{}", s.settings_update_available, u.version)
                    } else {
                        format!(
                            "● {} v{} · {snippet}",
                            s.settings_update_available, u.version
                        )
                    };
                    p.text(
                        status_r,
                        &msg,
                        10.5,
                        500,
                        Rgba::rgba8(125, 211, 252, 0.96),
                        TextAlign::Left,
                    );
                }
                UpdateUiState::Downloading { version, percent } => {
                    p.text(
                        status_r,
                        &format!(
                            "{} v{version} ({percent}%)",
                            s.settings_downloading_update
                        ),
                        10.5,
                        500,
                        Rgba::rgba8(125, 211, 252, 0.96),
                        TextAlign::Left,
                    );
                    let pbar = RectF::new(x + 14.0, y + 68.0, w - 28.0, 5.0);
                    p.progress_bar(
                        pbar,
                        (*percent as f32 / 100.0).clamp(0.0, 1.0),
                        Rgba::rgba8(255, 255, 255, 0.14),
                        Rgba::rgba8(56, 189, 248, 0.96),
                        false,
                    );
                }
                UpdateUiState::Error(msg) => {
                    let short: String = msg.chars().take(48).collect();
                    p.text(
                        status_r,
                        &format!("⚠ {}: {short}", s.settings_update_failed),
                        10.5,
                        500,
                        Rgba::rgba8(251, 113, 133, 0.96),
                        TextAlign::Left,
                    );
                }
            }
            y += card_h + 12.0;
        }
        SettingsTab::Ai => {
            let is_zh = cfg.language == Lang::Zh;
            let matched = match_preset(cfg.ai.provider, &st.url_field.text);

            // Quick Presets (2×3 pills)
            p.text(
                RectF::new(x, y, w, 18.0),
                s.settings_ai_presets,
                11.5,
                500,
                theme.text_secondary,
                TextAlign::Left,
            );
            y += 22.0;

            let p_gap = 6.0;
            let p_w = (w - p_gap * 2.0) / 3.0;
            let p_h = 28.0;
            for (idx, preset) in AI_PRESETS.iter().enumerate() {
                let col = (idx % 3) as f32;
                let row = (idx / 3) as f32;
                let pr = RectF::new(x + col * (p_w + p_gap), y + row * (p_h + p_gap), p_w, p_h);
                let act = Action::SettingsAiPreset(preset.id);
                let active = matched.is_some_and(|m| m.id == preset.id);
                let hov = p.is_hovered(act);
                let bg = if active {
                    Rgba::rgba8(56, 189, 248, 0.20)
                } else if hov {
                    Rgba::rgba8(255, 255, 255, 0.12)
                } else {
                    theme.surface_elevated
                };
                p.fill_round_rect(pr, 10.0, bg);
                p.stroke_round_rect(
                    pr,
                    10.0,
                    1.0,
                    if active {
                        Rgba::rgba8(56, 189, 248, 0.56)
                    } else {
                        theme.border
                    },
                );
                let name = if is_zh { preset.label_zh } else { preset.label_en };
                let tag = if is_zh {
                    preset.short_tag_zh
                } else {
                    preset.short_tag_en
                };
                let pill_txt = format!("{name} · {tag}");
                p.text(
                    RectF::new(pr.x + 6.0, pr.y, pr.w - 12.0, pr.h),
                    &pill_txt,
                    10.5,
                    if active { 600 } else { 450 },
                    if active {
                        Rgba::rgba8(224, 242, 254, 0.98)
                    } else {
                        theme.text_secondary
                    },
                    TextAlign::Center,
                );
                clipped_hit(p, pr, list_r, act);
            }
            y += p_h * 2.0 + p_gap + 10.0;

            if !cfg.ai.is_ready() {
                let guide_r = RectF::new(x, y, w, 26.0);
                p.fill_round_rect(guide_r, 8.0, Rgba::rgba8(56, 189, 248, 0.12));
                p.text(
                    RectF::new(guide_r.x + 10.0, guide_r.y, guide_r.w - 20.0, guide_r.h),
                    s.settings_ai_step_guide,
                    10.0,
                    500,
                    Rgba::rgba8(186, 230, 253, 0.96),
                    TextAlign::Left,
                );
                y += 34.0;
            }

            if cfg.ai.provider == AiProvider::Ollama {
                if let Some(first_model) = ollama_models.first() {
                    let ok_r = RectF::new(x, y, w, 26.0);
                    p.fill_round_rect(ok_r, 8.0, Rgba::rgba8(52, 211, 153, 0.13));
                    p.text(
                        RectF::new(ok_r.x + 10.0, ok_r.y, ok_r.w - 92.0, ok_r.h),
                        &format!("⚡ {}: {first_model}", s.settings_ai_ollama_ready),
                        10.5,
                        500,
                        Rgba::rgba8(167, 243, 208, 0.98),
                        TextAlign::Left,
                    );
                    let use_r = RectF::new(ok_r.x + ok_r.w - 76.0, ok_r.y + 3.0, 70.0, 20.0);
                    let act = Action::AiQuickConnectOllama;
                    p.fill_round_rect(
                        use_r,
                        10.0,
                        if p.is_hovered(act) {
                            Rgba::rgba8(52, 211, 153, 0.38)
                        } else {
                            Rgba::rgba8(52, 211, 153, 0.24)
                        },
                    );
                    p.text(
                        use_r,
                        s.ai_onboard_ollama_use,
                        10.0,
                        600,
                        white,
                        TextAlign::Center,
                    );
                    clipped_hit(p, use_r, list_r, act);
                    y += 34.0;
                }
            }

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
            p.fill_round_rect(prov_bar, 16.0, theme.surface_elevated);
            let providers = [
                ("OpenAI / 兼容", AiProvider::OpenAi),
                ("Claude", AiProvider::Anthropic),
                ("Gemini", AiProvider::Gemini),
                ("Ollama", AiProvider::Ollama),
            ];
            let pw = w / 4.0;
            let sp_pos = st.seg_springs[6].pos.clamp(-0.08, 3.08);
            let thumb_x = (x + sp_pos * pw + 3.0).clamp(x + 2.0, x + w - pw + 2.0);
            p.fill_round_rect(RectF::new(thumb_x, y + 3.0, pw - 6.0, 26.0), 13.0, white);
            for (i, (label, prov)) in providers.into_iter().enumerate() {
                let br = RectF::new(x + i as f32 * pw + 3.0, y + 3.0, pw - 6.0, 26.0);
                let act = Action::SettingsAiProvider(prov);
                let active_w = (1.0 - (st.seg_springs[6].pos - i as f32).abs()).clamp(0.0, 1.0);
                let base = if p.is_hovered(act) {
                    white.with_alpha(0.85)
                } else {
                    theme.text_secondary
                };
                p.text(
                    br,
                    label,
                    11.0,
                    if active_w > 0.5 { 600 } else { 450 },
                    lerp_rgba(base, obsidian, active_w),
                    TextAlign::Center,
                );
                clipped_hit(p, br, list_r, act);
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
                    RectF::new(x, y, 160.0, 18.0),
                    label,
                    11.5,
                    500,
                    theme.text_secondary,
                    TextAlign::Left,
                );
                if fid == SettingsAiField::ApiKey {
                    if cfg.ai.provider == AiProvider::Ollama {
                        let dl_lbl = s.settings_ai_download_ollama;
                        let dl_w = (p.measure_text_width(dl_lbl, 10.0, 550) + 16.0).max(76.0);
                        let dl_r = RectF::new(x + w - dl_w, y - 1.0, dl_w, 19.0);
                        p.fill_round_rect(
                            dl_r,
                            9.5,
                            if p.is_hovered(Action::SettingsAiOpenKeyUrl) {
                                Rgba::rgba8(56, 189, 248, 0.24)
                            } else {
                                Rgba::rgba8(56, 189, 248, 0.14)
                            },
                        );
                        p.text(
                            dl_r,
                            dl_lbl,
                            10.0,
                            550,
                            Rgba::rgba8(125, 211, 252, 0.98),
                            TextAlign::Center,
                        );
                        clipped_hit(p, dl_r, list_r, Action::SettingsAiOpenKeyUrl);

                        let det_lbl = s.settings_ai_detect_ollama;
                        let det_w = (p.measure_text_width(det_lbl, 10.0, 550) + 16.0).max(76.0);
                        let det_r = RectF::new(dl_r.x - 6.0 - det_w, y - 1.0, det_w, 19.0);
                        p.fill_round_rect(
                            det_r,
                            9.5,
                            if p.is_hovered(Action::SettingsAiDetectOllama) {
                                Rgba::rgba8(255, 255, 255, 0.16)
                            } else {
                                Rgba::rgba8(255, 255, 255, 0.08)
                            },
                        );
                        p.text(
                            det_r,
                            det_lbl,
                            10.0,
                            550,
                            theme.text_secondary,
                            TextAlign::Center,
                        );
                        clipped_hit(p, det_r, list_r, Action::SettingsAiDetectOllama);
                    } else {
                        let key_lbl = if matched.is_some_and(|m| m.is_free) {
                            s.settings_ai_get_free_key
                        } else {
                            s.settings_ai_get_key
                        };
                        let kw = (p.measure_text_width(key_lbl, 10.0, 600) + 16.0).max(74.0);
                        let kr = RectF::new(x + w - kw, y - 1.0, kw, 19.0);
                        p.fill_round_rect(
                            kr,
                            9.5,
                            if p.is_hovered(Action::SettingsAiOpenKeyUrl) {
                                Rgba::rgba8(56, 189, 248, 0.28)
                            } else {
                                Rgba::rgba8(56, 189, 248, 0.16)
                            },
                        );
                        p.text(
                            kr,
                            key_lbl,
                            10.0,
                            600,
                            Rgba::rgba8(125, 211, 252, 0.98),
                            TextAlign::Center,
                        );
                        clipped_hit(p, kr, list_r, Action::SettingsAiOpenKeyUrl);
                    }
                }
                y += 20.0;
                let paste_w = 56.0;
                let fr = RectF::new(x, y, w - paste_w - 8.0, 32.0);
                let focused = st.focused_ai == Some(fid);
                let focus_act = Action::SettingsAiFocus(fid.code());
                p.fill_round_rect(
                    fr,
                    10.0,
                    if focused {
                        Rgba::rgba8(255, 255, 255, 0.09)
                    } else if p.is_hovered(focus_act) {
                        Rgba::rgba8(255, 255, 255, 0.08)
                    } else {
                        theme.surface_elevated
                    },
                );
                p.stroke_round_rect(
                    fr,
                    10.0,
                    1.0,
                    if focused {
                        Rgba::rgba8(255, 255, 255, 0.36)
                    } else {
                        theme.border
                    },
                );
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
                clipped_hit(p, fr, list_r, focus_act);

                let paste_act = Action::SettingsAiPaste(fid.code());
                let pr = RectF::new(fr.x + fr.w + 8.0, y, paste_w, 32.0);
                p.fill_round_rect(
                    pr,
                    10.0,
                    if p.is_hovered(paste_act) {
                        Rgba::rgba8(255, 255, 255, 0.16)
                    } else {
                        Rgba::rgba8(255, 255, 255, 0.09)
                    },
                );
                p.text(pr, s.settings_ai_paste, 11.0, 500, white, TextAlign::Center);
                clipped_hit(p, pr, list_r, paste_act);

                y += 42.0;
            }

            p.line(x, y, x + w, y, 1.0, Rgba::rgba8(255, 255, 255, 0.08));
            y += 10.0;

            for (idx, (label, act)) in [
                (s.settings_ai_web, Action::SettingsAiToggleWeb),
                (s.settings_ai_thinking, Action::SettingsAiToggleThink),
            ]
            .into_iter()
            .enumerate()
            {
                draw_animated_toggle_row(
                    p,
                    RectF::new(x, y, w, 28.0),
                    list_r,
                    label,
                    st.toggle_springs[11 + idx],
                    theme.accent,
                    obsidian,
                    theme.text_primary,
                    theme.text_muted,
                    act,
                );
                y += 32.0;
            }

            y += 12.0;
            let save_r = RectF::new(x, y, 108.0, 32.0);
            p.fill_round_rect(
                save_r,
                16.0,
                if p.is_hovered(Action::SettingsAiSave) {
                    brighten(white, 0.04)
                } else {
                    white
                },
            );
            p.text(
                save_r,
                s.settings_ai_save,
                12.0,
                600,
                obsidian,
                TextAlign::Center,
            );
            clipped_hit(p, save_r, list_r, Action::SettingsAiSave);

            let test_r = RectF::new(save_r.x + save_r.w + 10.0, y, 114.0, 32.0);
            p.fill_round_rect(
                test_r,
                16.0,
                if p.is_hovered(Action::SettingsAiTest) {
                    Rgba::rgba8(255, 255, 255, 0.16)
                } else {
                    Rgba::rgba8(255, 255, 255, 0.09)
                },
            );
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

            let prompts_r = RectF::new(test_r.x + test_r.w + 10.0, y, 124.0, 32.0);
            p.fill_round_rect(
                prompts_r,
                16.0,
                if p.is_hovered(Action::SettingsAiOpenPrompts) {
                    Rgba::rgba8(255, 255, 255, 0.16)
                } else {
                    Rgba::rgba8(255, 255, 255, 0.09)
                },
            );
            p.text(
                prompts_r,
                s.settings_ai_prompts_btn,
                11.5,
                550,
                white,
                TextAlign::Center,
            );
            clipped_hit(p, prompts_r, list_r, Action::SettingsAiOpenPrompts);

            y += 38.0;
            p.text(
                RectF::new(x, y, w, 16.0),
                s.settings_ai_prompts_hint,
                10.0,
                450,
                theme.text_muted,
                TextAlign::Left,
            );
            y += 22.0;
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
    p.draw_slim_scrollbar(area.x + area.w, list_r.y, list_r.h, total_h, st.scroll.offset);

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

    #[test]
    fn settings_scroll_and_control_springs_converge() {
        let cfg = Config::default();
        let mut st = InlineSettingsState::default();
        st.scroll.content_h = 600.0;
        st.scroll.view_h = 300.0;
        st.sync_anim_targets(&cfg, true);
        assert!(!st.is_animating());

        st.wheel_smooth(-120.0, MotionProfile::Bouncy);
        assert!(st.is_animating());
        for _ in 0..80 {
            st.step_animations(1.0 / 60.0, MotionProfile::Bouncy);
        }
        assert!(!st.is_animating());
        assert_eq!(st.scroll.offset, 120.0);
    }

    #[test]
    fn settings_toggle_and_seg_springs_track_config() {
        let mut cfg = Config {
            language: Lang::Zh,
            ..Config::default()
        };
        let mut st = InlineSettingsState::default();
        st.sync_anim_targets(&cfg, true);
        assert_eq!(st.seg_springs[0].pos, 0.0);

        cfg.language = Lang::En;
        cfg.oled_hide = !cfg.oled_hide;
        cfg.clock_font = ClockFont::Mono;
        cfg.pill_widget = PillWidget::Network;
        cfg.clock_show_seconds = true;
        cfg.island_size = IslandSize::Large;
        cfg.notif_takeover = false;
        cfg.notif_sound = false;
        st.sync_anim_targets(&cfg, false);
        assert!(st.is_animating());

        for _ in 0..60 {
            st.step_animations(1.0 / 60.0, MotionProfile::Smooth);
        }
        assert!(!st.is_animating());
        assert_eq!(st.seg_springs[0].pos, 1.0);
        assert_eq!(st.seg_springs[7].pos, ClockFont::Mono.code() as f32);
        assert_eq!(st.seg_springs[8].pos, PillWidget::Network.code() as f32);
        assert_eq!(st.seg_springs[9].pos, IslandSize::Large.code() as f32);
        assert_eq!(st.toggle_springs[1].pos, cfg.oled_hide as u8 as f32);
        assert_eq!(st.toggle_springs[13].pos, 1.0);
        assert_eq!(st.toggle_springs[14].pos, 0.0);
        assert_eq!(st.toggle_springs[15].pos, 0.0);
    }
}
