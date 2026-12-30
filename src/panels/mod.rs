//! Apple/macOS Dynamic Island renderer orchestrating the pitch-black collapsed notch,
//! OSD popups, frameless monochrome top bar, and 5 adaptive-height borderless panels.

mod ai;
mod controls;
mod memory;
mod music;
mod settings;
mod shelf;

use chrono::{Datelike, Local, Timelike, Weekday};
use std::collections::HashMap;

use crate::ai::ChatMessage;
use crate::anim::Spring;
use crate::config::{ClockFont, Config, IdleFace, Lang, MotionProfile, PillWidget, Rgba, Theme};
use crate::controls::ControlsSnapshot;
use crate::i18n;
use crate::memory::{BgraImage, MemoryFilter, MemoryItem};
use crate::music::{active_lyric_index, LyricLine, MusicSnapshot};
use crate::osd::OsdKind;
use crate::pilot::PilotStatus;
use crate::presence::{IslandMode, IslandShape, RectF};
use crate::shelf::ShelfItem;
use crate::timer::{FocusTimer, TimerKind, TimerPhase};
use crate::ui::{icons, Action, Painter, PanelId, ScrollView, TextAlign, TextField};
use crate::vitals::{format_speed, map_wmo_code, SystemVitals, WeatherKind, WeatherSnapshot};

pub use ai::SlashCandidate;
pub use controls::{ControlsAnimState, ControlsHitRects};
pub use music::MusicHitRects;
pub use settings::{InlineSettingsState, SettingsAiField, SettingsTab, UpdateUiState};

// All header constants are multiples of 4 DIPs -> exact integer physical pixels at 125% DPI!
const HEADER_PAD_X: f32 = 20.0;
const HEADER_TOP: f32 = 12.0;
const HEADER_H: f32 = 28.0;
const TAB_SLOT_W: f32 = 60.0;
const TAB_PILL_W: f32 = 52.0;

/// Returns the active tab highlight pill rectangle in **canvas DIP coordinates**
/// (shared verbatim between D2D text placement and GPU `IslandVisual::set_tab_pill`).
pub fn tab_pill_canvas_rect(expanded_shape: IslandShape, tab_idx: usize) -> RectF {
    let idx = tab_idx.min(PanelId::ALL.len() - 1) as f32;
    let slot_x = expanded_shape.rect.x + HEADER_PAD_X + idx * TAB_SLOT_W;
    RectF::new(
        slot_x + (TAB_SLOT_W - TAB_PILL_W) * 0.5,
        expanded_shape.rect.y + HEADER_TOP,
        TAB_PILL_W,
        HEADER_H,
    )
}

/// Shared canvas DIP rect for the 180Hz GPU sliding pill in Settings (`常规 | AI 模型`).
pub fn settings_sub_pill_canvas_rect(expanded_shape: IslandShape, tab: SettingsTab) -> RectF {
    let cx = expanded_shape.rect.x + HEADER_PAD_X;
    let cy = expanded_shape.rect.y + HEADER_TOP + HEADER_H + 8.0;
    match tab {
        SettingsTab::General => RectF::new(cx + 2.0, cy + 4.0, 76.0, 24.0),
        SettingsTab::Ai => RectF::new(cx + 82.0, cy + 4.0, 84.0, 24.0),
    }
}

/// Shared canvas DIP rect for the 180Hz GPU sliding pill in File Shelf (`复制拖出 | 移动拖出`).
pub fn shelf_mode_pill_canvas_rect(expanded_shape: IslandShape, move_mode: bool) -> RectF {
    let cx = expanded_shape.rect.x + HEADER_PAD_X;
    let cy = expanded_shape.rect.y + HEADER_TOP + HEADER_H + 8.0;
    if move_mode {
        RectF::new(cx + 76.0, cy + 4.0, 70.0, 24.0)
    } else {
        RectF::new(cx + 2.0, cy + 4.0, 70.0, 24.0)
    }
}

/// Shared canvas DIP rect for the 180Hz GPU sliding pill in Memory (`全部 | 文本 | 图片 | 收藏`).
pub fn memory_filter_pill_canvas_rect(
    expanded_shape: IslandShape,
    filter: MemoryFilter,
    lang: Lang,
) -> RectF {
    let cx = expanded_shape.rect.x + HEADER_PAD_X;
    let cy = expanded_shape.rect.y + HEADER_TOP + HEADER_H + 8.0;
    let (_, slots) = memory::memory_filter_slots(lang);
    let (_, rx, rw) = slots
        .iter()
        .copied()
        .find(|(f, _, _)| *f == filter)
        .unwrap_or(slots[0]);
    RectF::new(cx + rx, cy + 40.0, rw, 22.0)
}

/// Smooth vertical slide-fade & smart fade marquee state for live lyric replacement.
#[derive(Clone, Debug)]
pub struct LyricRollState {
    pub current: String,
    pub outgoing: String,
    pub progress: f32,
    pub elapsed: f32,
    pub line_dur_s: f32,
    pub outgoing_scroll_x: f32,
    pub last_scroll_x: f32,
    pub marquee_active: bool,
}

impl Default for LyricRollState {
    fn default() -> Self {
        Self {
            current: String::new(),
            outgoing: String::new(),
            progress: 1.0,
            elapsed: 0.0,
            line_dur_s: 5.5,
            outgoing_scroll_x: 0.0,
            last_scroll_x: 0.0,
            marquee_active: false,
        }
    }
}

impl LyricRollState {
    /// Updates target text using a default 5.5s line duration.
    pub fn sync(&mut self, next: &str) -> bool {
        self.sync_with_duration(next, 5.5)
    }

    /// Updates target text with the actual duration until the next lyric line.
    /// Returns `true` when a smooth roll animation started.
    pub fn sync_with_duration(&mut self, next: &str, line_dur_s: f32) -> bool {
        let dur = line_dur_s.clamp(2.2, 12.0);
        if self.current == next {
            return false;
        }
        if self.current.is_empty() || next.is_empty() {
            self.outgoing.clear();
            self.current = next.to_string();
            self.progress = 1.0;
            self.elapsed = 0.0;
            self.line_dur_s = dur;
            self.outgoing_scroll_x = 0.0;
            self.last_scroll_x = 0.0;
            self.marquee_active = false;
            return false;
        }
        self.outgoing_scroll_x = self.last_scroll_x;
        self.outgoing = std::mem::replace(&mut self.current, next.to_string());
        self.progress = 0.0;
        self.elapsed = 0.0;
        self.line_dur_s = dur;
        self.last_scroll_x = 0.0;
        self.marquee_active = false;
        true
    }

    pub fn step(&mut self, dt: f32) {
        let step_dt = dt.clamp(0.0, 0.06);
        if !self.current.is_empty() {
            self.elapsed = (self.elapsed + step_dt).min(60.0);
        }
        if self.progress < 1.0 {
            self.progress = (self.progress + step_dt / 0.32).min(1.0);
            if self.progress >= 1.0 {
                self.outgoing.clear();
                self.outgoing_scroll_x = 0.0;
            }
        }
    }

    pub fn is_animating(&self) -> bool {
        self.progress < 0.999
    }
}

/// Computes `(scroll_x, max_scroll)` for Apple Dynamic Island-style smart marquee scrolling.
/// Short lines return `(0.0, 0.0)`. Long lines dwell briefly, then smoothly glide to the end.
pub fn compute_marquee_offset(
    text_w: f32,
    view_w: f32,
    elapsed: f32,
    line_dur_s: f32,
) -> (f32, f32) {
    let pad = 6.0;
    let max_scroll = (text_w + pad * 2.0 - view_w).max(0.0);
    if max_scroll <= 1.0 {
        return (0.0, 0.0);
    }
    let dwell_start = 0.75;
    let min_dur = (max_scroll / 75.0).max(1.6).min(8.5);
    let max_dur = (max_scroll / 22.0).max(2.2).min(8.5);
    let scroll_dur = (line_dur_s - 1.30).clamp(min_dur, max_dur);
    let t = ((elapsed - dwell_start) / scroll_dur).clamp(0.0, 1.0);
    let ease = t * t * (3.0 - 2.0 * t);
    (max_scroll * ease, max_scroll)
}

#[allow(clippy::too_many_arguments)]
fn draw_rolling_marquee_text(
    p: &Painter,
    r: RectF,
    roll: &mut LyricRollState,
    fallback: &str,
    size: f32,
    weight: u16,
    color: Rgba,
) {
    let active = if roll.current.is_empty() {
        fallback
    } else {
        roll.current.as_str()
    };
    let text_w = p.measure_text_width(active, size, weight);
    let (scroll_x, max_scroll) = compute_marquee_offset(text_w, r.w, roll.elapsed, roll.line_dur_s);
    let t = roll.progress.clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - t).powi(3);
    let marquee_moving = max_scroll > 0.0 && scroll_x > 0.01 && scroll_x < max_scroll - 0.01;
    let is_moving = t < 0.999 || marquee_moving;

    // Snap clip bounds to exact physical pixels so zero sub-pixel glyph sliver bleeds past the edge.
    let clip_l = p.snap(r.x);
    let clip_r = p.snap(r.x + r.w);
    let clip_t = p.snap(r.y);
    let clip_b = p.snap(r.y + r.h);
    let clip = RectF::new(
        clip_l,
        clip_t,
        (clip_r - clip_l).max(1.0),
        (clip_b - clip_t).max(1.0),
    );

    let out_w = if t < 1.0 && !roll.outgoing.is_empty() {
        p.measure_text_width(&roll.outgoing, size, weight)
    } else {
        0.0
    };
    let fade_left = scroll_x > 0.5 || (t < 1.0 && roll.outgoing_scroll_x > 0.5);
    let fade_right = (max_scroll > 0.0 && scroll_x < max_scroll - 0.5)
        || (t < 1.0 && !roll.outgoing.is_empty() && out_w + 12.0 > clip.w);

    p.push_clip(clip);
    p.with_horizontal_fade_mask(clip, fade_left, fade_right, || {
        if t < 1.0 && !roll.outgoing.is_empty() {
            let out_a = color.a * (1.0 - t).powf(1.6);
            let out_y = clip.y - ease * 13.0;
            if roll.outgoing_scroll_x > 0.5 || out_w + 12.0 > clip.w {
                p.text_untrimmed(
                    RectF::new(clip.x + 6.0 - roll.outgoing_scroll_x, out_y, out_w + 20.0, clip.h),
                    &roll.outgoing,
                    size,
                    weight,
                    color.with_alpha(out_a),
                    TextAlign::Left,
                    true,
                );
            } else {
                p.text_untrimmed(
                    RectF::new(clip.x, out_y, clip.w, clip.h),
                    &roll.outgoing,
                    size,
                    weight,
                    color.with_alpha(out_a),
                    TextAlign::Center,
                    true,
                );
            }
        }

        let in_a = color.a * if t >= 0.999 { 1.0 } else { t.powf(0.85) };
        let in_y = clip.y + (1.0 - ease) * 14.0;
        if max_scroll > 0.0 {
            p.text_untrimmed(
                RectF::new(clip.x + 6.0 - scroll_x, in_y, text_w + 20.0, clip.h),
                active,
                size,
                weight,
                color.with_alpha(in_a),
                TextAlign::Left,
                is_moving,
            );
        } else {
            p.text_untrimmed(
                RectF::new(clip.x, in_y, clip.w, clip.h),
                active,
                size,
                weight,
                color.with_alpha(in_a),
                TextAlign::Center,
                is_moving,
            );
        }
    });
    p.pop_clip();

    roll.last_scroll_x = scroll_x;
    roll.marquee_active = marquee_moving;
}

#[allow(clippy::too_many_arguments)]
pub fn draw_rolling_text(
    p: &Painter,
    r: RectF,
    roll: &LyricRollState,
    fallback: &str,
    size: f32,
    weight: u16,
    color: Rgba,
    align: TextAlign,
) {
    p.push_clip(r);
    let t = roll.progress.clamp(0.0, 1.0);
    let is_moving = t < 0.999;
    let ease = 1.0 - (1.0 - t).powi(3);
    if t < 1.0 && !roll.outgoing.is_empty() {
        let out_r = RectF::new(r.x, r.y - ease * 13.0, r.w, r.h);
        let out_a = color.a * (1.0 - t).powf(1.6);
        p.text_smooth(out_r, &roll.outgoing, size, weight, color.with_alpha(out_a), align, true);
    }
    let active = if roll.current.is_empty() {
        fallback
    } else {
        roll.current.as_str()
    };
    let in_r = RectF::new(r.x, r.y + (1.0 - ease) * 14.0, r.w, r.h);
    let in_a = color.a * if t >= 0.999 { 1.0 } else { t.powf(0.85) };
    p.text_smooth(in_r, active, size, weight, color.with_alpha(in_a), align, is_moving);
    p.pop_clip();
}

pub struct IslandUiState {
    pub active_tab: PanelId,
    pub hovered_action: Option<Action>,
    pub hovered_memory_id: Option<i64>,
    pub expanded_memory_id: Option<i64>,
    pub hovered_shelf_idx: Option<usize>,
    pub ai_input: TextField,
    pub ai_scroll: ScrollView,
    pub ai_pilot_mode: bool,
    pub memory_search: TextField,
    pub memory_scroll: ScrollView,
    pub shelf_scroll: ScrollView,
    pub hover_dx: f32,
    pub hover_dy: f32,
    pub hover_x: f32,
    pub is_hovered: bool,
    pub is_sleeping: bool,
    pub caret_visible: bool,
    pub rhythm_level: f32,
    pub ambient_phase: f32,
    pub pill_lyric_roll: LyricRollState,
    pub home_lyric_roll: LyricRollState,
    pub active_osd: Option<OsdKind>,
    pub music_rects: MusicHitRects,
    pub controls_rects: ControlsHitRects,
    pub memory_row_rects: Vec<(i64, RectF)>,
    pub shelf_tile_rects: Vec<(usize, RectF)>,
    pub settings: InlineSettingsState,
    pub controls_anim: ControlsAnimState,
    pub memory_list_reveal: f32,
    pub memory_list_reveal_dir: f32,
    pub memory_expand_open: bool,
    pub memory_expand_spring: Spring,
    pub ai_pilot_spring: Spring,
    pub ai_web_spring: Spring,
    pub ai_anim_initialized: bool,
    pub ai_slash_candidates: Vec<SlashCandidate>,
    pub ai_slash_selected: usize,
    pub ai_slash_spring: Spring,
}

impl Default for IslandUiState {
    fn default() -> Self {
        Self {
            active_tab: PanelId::Home,
            hovered_action: None,
            hovered_memory_id: None,
            expanded_memory_id: None,
            hovered_shelf_idx: None,
            ai_input: TextField::default(),
            ai_scroll: ScrollView::default(),
            ai_pilot_mode: false,
            memory_search: TextField::default(),
            memory_scroll: ScrollView::default(),
            shelf_scroll: ScrollView::default(),
            hover_dx: 0.0,
            hover_dy: 0.0,
            hover_x: 0.0,
            is_hovered: false,
            is_sleeping: false,
            caret_visible: true,
            rhythm_level: 0.0,
            ambient_phase: 0.0,
            pill_lyric_roll: LyricRollState::default(),
            home_lyric_roll: LyricRollState::default(),
            active_osd: None,
            music_rects: MusicHitRects::default(),
            controls_rects: ControlsHitRects::default(),
            memory_row_rects: Vec::new(),
            shelf_tile_rects: Vec::new(),
            settings: InlineSettingsState::default(),
            controls_anim: ControlsAnimState::default(),
            memory_list_reveal: 1.0,
            memory_list_reveal_dir: 1.0,
            memory_expand_open: false,
            memory_expand_spring: Spring::new(0.0),
            ai_pilot_spring: Spring::new(0.0),
            ai_web_spring: Spring::new(0.0),
            ai_anim_initialized: false,
            ai_slash_candidates: Vec::new(),
            ai_slash_selected: 0,
            ai_slash_spring: Spring::new(0.0),
        }
    }
}

impl IslandUiState {
    pub fn is_panel_animating(&self, active_tab: PanelId) -> bool {
        if self.settings.open {
            return self.settings.is_animating();
        }
        match active_tab {
            PanelId::Home => self.controls_anim.is_animating(),
            PanelId::Ai => {
                self.ai_scroll.is_animating()
                    || !self.ai_pilot_spring.is_settled(0.004)
                    || !self.ai_web_spring.is_settled(0.004)
                    || !self.ai_slash_spring.is_settled(0.004)
            }
            PanelId::Memory => {
                self.memory_scroll.is_animating()
                    || self.memory_list_reveal < 0.999
                    || !self.memory_expand_spring.is_settled(0.004)
            }
            PanelId::Shelf => self.shelf_scroll.is_animating(),
        }
    }

    pub fn step_panel_animations(&mut self, active_tab: PanelId, dt: f32, profile: MotionProfile) {
        if self.settings.open {
            let max_off = self.settings.scroll.max_offset();
            self.settings.scroll_target = self.settings.scroll_target.clamp(0.0, max_off);
            self.settings.step_animations(dt, profile);
            return;
        }
        match active_tab {
            PanelId::Home => {
                self.controls_anim.step(dt, profile);
            }
            PanelId::Ai => {
                self.ai_scroll.step_smooth(dt, profile);
                if profile == MotionProfile::Reduced {
                    self.ai_pilot_spring.snap();
                    self.ai_web_spring.snap();
                    self.ai_slash_spring.snap();
                } else {
                    let zeta = if profile == MotionProfile::Bouncy {
                        0.78
                    } else {
                        0.96
                    };
                    self.ai_pilot_spring.step(dt, 26.0, zeta);
                    if self.ai_pilot_spring.is_settled(0.004) {
                        self.ai_pilot_spring.snap();
                    }
                    self.ai_web_spring.step(dt, 26.0, zeta);
                    if self.ai_web_spring.is_settled(0.004) {
                        self.ai_web_spring.snap();
                    }
                    self.ai_slash_spring.step(dt, 28.0, 0.86);
                    if self.ai_slash_spring.is_settled(0.004) {
                        self.ai_slash_spring.snap();
                    }
                }
            }
            PanelId::Memory => {
                self.memory_scroll.step_smooth(dt, profile);
                if profile == MotionProfile::Reduced {
                    self.memory_list_reveal = 1.0;
                    self.memory_expand_spring.snap();
                    if !self.memory_expand_open {
                        self.expanded_memory_id = None;
                    }
                } else {
                    if self.memory_list_reveal < 1.0 {
                        self.memory_list_reveal = (self.memory_list_reveal + dt / 0.17).min(1.0);
                    }
                    let zeta = if profile == MotionProfile::Bouncy {
                        0.80
                    } else {
                        0.96
                    };
                    self.memory_expand_spring.step(dt, 26.0, zeta);
                    if self.memory_expand_spring.is_settled(0.004) {
                        self.memory_expand_spring.snap();
                    }
                    if !self.memory_expand_open && self.memory_expand_spring.pos <= 0.004 {
                        self.expanded_memory_id = None;
                        self.memory_expand_spring.snap();
                    }
                }
            }
            PanelId::Shelf => {
                self.shelf_scroll.step_smooth(dt, profile);
            }
        }
    }
}

pub struct IslandRenderData<'a> {
    pub music: &'a MusicSnapshot,
    pub music_pos_ms: u64,
    pub album_color: Option<Rgba>,
    pub lyrics: &'a [LyricLine],
    pub lyrics_loading: bool,
    pub controls: &'a ControlsSnapshot,
    pub shelf_items: &'a [ShelfItem],
    pub memory_items: &'a [MemoryItem],
    pub memory_filter: MemoryFilter,
    pub memory_thumbs: &'a HashMap<i64, BgraImage>,
    pub ai_messages: &'a [ChatMessage],
    pub ai_streaming: bool,
    pub ai_attachment_label: Option<&'a str>,
    pub pilot_status: &'a PilotStatus,
    pub ollama_models: &'a [String],
    pub vitals: &'a SystemVitals,
    pub weather: Option<&'a WeatherSnapshot>,
    pub weather_loading: bool,
    pub timer: &'a FocusTimer,
}

pub fn draw_island(
    p: &mut Painter,
    mode: IslandMode,
    shape: IslandShape,
    cfg: &Config,
    theme: &Theme,
    ui: &mut IslandUiState,
    data: &IslandRenderData<'_>,
) {
    ui.memory_row_rects.clear();
    ui.shelf_tile_rects.clear();
    let r = shape.rect;
    match mode {
        IslandMode::Hidden => {}
        IslandMode::Slim => {
            p.fill_round_rect(r, shape.radius, Rgba::rgba8(245, 245, 247, 0.28));
            p.hit(
                RectF::new(r.x - 16.0, 0.0, r.w + 32.0, 22.0),
                Action::OpenIsland,
            );
        }
        IslandMode::Osd => {
            if let Some(osd) = &ui.active_osd {
                draw_osd_pill(p, r, cfg, theme, osd);
            }
            p.hit(r, Action::OpenIsland);
        }
        IslandMode::TimerBar => {
            draw_timer_bar(p, r, cfg, theme, data.timer, ui.ambient_phase);
        }
        IslandMode::Collapsed => {
            if data.timer.is_live() || cfg.idle_face == IdleFace::Tool {
                draw_tool_pill(p, r, cfg, theme, ui, data);
            } else {
                draw_buddy_eyes_pill(p, r, theme, ui);
            }
            p.hit(r, Action::OpenIsland);
        }
        IslandMode::Expanded => {
            draw_expanded(p, shape, cfg, theme, ui, data);
        }
    }
}

fn draw_osd_pill(p: &mut Painter, r: RectF, cfg: &Config, theme: &Theme, osd: &OsdKind) {
    let s = i18n::strings(cfg.language);
    let cy = r.y + r.h * 0.5;
    let white = Rgba::rgba8(245, 245, 247, 0.96);
    match osd {
        OsdKind::Volume { percent, muted } => {
            p.fluent_icon(
                RectF::new(r.x + 14.0, cy - 10.0, 20.0, 20.0),
                if *muted { icons::MUTE } else { icons::VOLUME },
                14.5,
                if *muted { theme.text_muted } else { white },
            );
            let label = if *muted {
                s.osd_muted.to_string()
            } else {
                format!("{percent}%")
            };
            let bar = RectF::new(r.x + 42.0, cy - 2.5, r.w - 98.0, 5.0);
            p.progress_bar(
                bar,
                if *muted { 0.0 } else { *percent as f32 / 100.0 },
                Rgba::rgba8(255, 255, 255, 0.16),
                if *muted { theme.text_muted } else { white },
                false,
            );
            p.text(
                RectF::new(r.x + r.w - 50.0, r.y, 36.0, r.h),
                &label,
                11.5,
                600,
                if *muted { theme.text_secondary } else { white },
                TextAlign::Right,
            );
        }
        OsdKind::Brightness { percent } => {
            let warm = Rgba::rgba8(255, 244, 214, 0.96);
            p.fluent_icon(
                RectF::new(r.x + 14.0, cy - 10.0, 20.0, 20.0),
                icons::BRIGHTNESS,
                14.5,
                warm,
            );
            let bar = RectF::new(r.x + 42.0, cy - 2.5, r.w - 98.0, 5.0);
            p.progress_bar(
                bar,
                *percent as f32 / 100.0,
                Rgba::rgba8(255, 255, 255, 0.16),
                warm,
                false,
            );
            p.text(
                RectF::new(r.x + r.w - 50.0, r.y, 36.0, r.h),
                &format!("{percent}%"),
                11.5,
                600,
                white,
                TextAlign::Right,
            );
        }
        OsdKind::Mic { muted } => {
            p.fluent_icon(
                RectF::new(r.x + 14.0, cy - 10.0, 20.0, 20.0),
                icons::MIC_OFF,
                14.0,
                if *muted {
                    Rgba::rgba8(251, 113, 133, 0.96)
                } else {
                    white
                },
            );
            p.text(
                RectF::new(r.x + 40.0, r.y, r.w - 54.0, r.h),
                if *muted { s.osd_mic_muted } else { s.osd_mic_on },
                12.0,
                550,
                white,
                TextAlign::Left,
            );
        }
        OsdKind::CapsLock { on } => {
            p.fluent_icon(
                RectF::new(r.x + 14.0, cy - 10.0, 20.0, 20.0),
                icons::KEEP_AWAKE,
                13.5,
                if *on { white } else { theme.text_muted },
            );
            p.text(
                RectF::new(r.x + 40.0, r.y, r.w - 54.0, r.h),
                if *on { s.osd_caps_on } else { s.osd_caps_off },
                12.0,
                550,
                white,
                TextAlign::Left,
            );
        }
        OsdKind::Bluetooth { name, connected } => {
            p.fluent_icon(
                RectF::new(r.x + 14.0, cy - 10.0, 20.0, 20.0),
                icons::BLUETOOTH,
                14.0,
                if *connected { white } else { theme.text_muted },
            );
            let txt = format!(
                "{name} · {}",
                if *connected {
                    s.osd_bt_connected
                } else {
                    s.osd_bt_disconnected
                }
            );
            p.text(
                RectF::new(r.x + 40.0, r.y, r.w - 54.0, r.h),
                &txt,
                12.0,
                550,
                white,
                TextAlign::Left,
            );
        }
        OsdKind::Toast { title, subtitle } => {
            p.fluent_icon(
                RectF::new(r.x + 14.0, cy - 10.0, 20.0, 20.0),
                icons::SPARKLE,
                13.5,
                white,
            );
            if subtitle.is_empty() {
                p.text(
                    RectF::new(r.x + 38.0, r.y, r.w - 52.0, r.h),
                    title,
                    12.0,
                    550,
                    white,
                    TextAlign::Left,
                );
            } else {
                p.text(
                    RectF::new(r.x + 38.0, r.y + 4.0, r.w - 52.0, 17.0),
                    title,
                    11.5,
                    600,
                    white,
                    TextAlign::Left,
                );
                p.text(
                    RectF::new(r.x + 38.0, r.y + 20.0, r.w - 52.0, 16.0),
                    subtitle,
                    10.5,
                    450,
                    theme.text_secondary,
                    TextAlign::Left,
                );
            }
        }
    }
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

fn localized_weekday(wd: Weekday, lang: Lang) -> &'static str {
    match (lang, wd) {
        (Lang::Zh, Weekday::Mon) => "周一",
        (Lang::Zh, Weekday::Tue) => "周二",
        (Lang::Zh, Weekday::Wed) => "周三",
        (Lang::Zh, Weekday::Thu) => "周四",
        (Lang::Zh, Weekday::Fri) => "周五",
        (Lang::Zh, Weekday::Sat) => "周六",
        (Lang::Zh, Weekday::Sun) => "周日",
        (Lang::En, Weekday::Mon) => "MON",
        (Lang::En, Weekday::Tue) => "TUE",
        (Lang::En, Weekday::Wed) => "WED",
        (Lang::En, Weekday::Thu) => "THU",
        (Lang::En, Weekday::Fri) => "FRI",
        (Lang::En, Weekday::Sat) => "SAT",
        (Lang::En, Weekday::Sun) => "SUN",
    }
}

fn localized_date_full(now: chrono::DateTime<Local>, lang: Lang) -> String {
    match lang {
        Lang::Zh => format!("{}月{}日", now.month(), now.day()),
        Lang::En => now.format("%b %e").to_string().replace("  ", " "),
    }
}

fn metric_tint(pct: u8, base: Rgba) -> Rgba {
    if pct >= 85 {
        Rgba::rgba8(251, 113, 133, 0.96)
    } else if pct >= 65 {
        Rgba::rgba8(251, 191, 36, 0.95)
    } else {
        base
    }
}

fn draw_compact_date_block(
    p: &Painter,
    x: f32,
    r: RectF,
    max_w: f32,
    now: chrono::DateTime<Local>,
    lang: Lang,
    theme: &Theme,
) {
    if max_w < 34.0 {
        return;
    }
    let wd = localized_weekday(now.weekday(), lang);
    let md = format!("{}/{}", now.month(), now.day());
    p.text(
        RectF::new(x, r.y + 9.0, max_w, 13.0),
        wd,
        9.0,
        500,
        theme.text_muted,
        TextAlign::Left,
    );
    p.text(
        RectF::new(x, r.y + 22.0, max_w, 16.0),
        &md,
        11.0,
        550,
        theme.text_secondary,
        TextAlign::Left,
    );
}

fn draw_tool_pill(
    p: &mut Painter,
    r: RectF,
    cfg: &Config,
    theme: &Theme,
    ui: &mut IslandUiState,
    data: &IslandRenderData<'_>,
) {
    let now = Local::now();
    let cy = r.y + r.h * 0.5;
    let pure_white = Rgba::rgba8(248, 248, 252, 0.96);
    let live_media = cfg.closed_lyrics && data.music.playing && data.music.has_track();
    let live_timer = data.timer.is_live();

    if live_media && live_timer {
        let wave_col = data.album_color.unwrap_or(pure_white);
        let luminous_wave = lerp_rgba(wave_col, pure_white, 0.25);

        let cov = RectF::new(r.x + 14.0, cy - 19.0, 38.0, 38.0);
        if let Some(bm) = &data.music.cover {
            p.draw_rounded_bgra_bitmap(cov, 10.0, bm.width, bm.height, &bm.bgra);
        } else {
            p.fill_round_rect(cov, 10.0, Rgba::rgba8(255, 255, 255, 0.12));
            p.fluent_icon(cov, icons::MUSIC, 16.0, pure_white);
        }

        let lyric = active_lyric_index(data.lyrics, data.music_pos_ms)
            .and_then(|i| data.lyrics.get(i))
            .map(|l| l.text.as_str());
        let fallback_txt = lyric.unwrap_or(data.music.title.as_str());
        let text_r = RectF::new(r.x + 60.0, r.y + 4.0, r.w - 192.0, r.h - 8.0);
        draw_rolling_marquee_text(
            p,
            text_r,
            &mut ui.pill_lyric_roll,
            fallback_txt,
            13.5,
            550,
            pure_white,
        );

        p.equalizer_bars_5(
            RectF::new(r.x + r.w - 124.0, cy - 9.0, 20.0, 18.0),
            ui.ambient_phase,
            0.55 + ui.rhythm_level * 0.45,
            luminous_wave,
        );
        p.line(
            r.x + r.w - 96.0,
            cy - 10.0,
            r.x + r.w - 96.0,
            cy + 10.0,
            1.0,
            theme.border,
        );

        let is_paused = data.timer.phase == TimerPhase::Paused;
        let ring_col = if is_paused {
            theme.text_muted
        } else if data.timer.kind == TimerKind::Break {
            Rgba::rgba8(52, 211, 153, 0.96)
        } else {
            Rgba::rgba8(245, 158, 11, 0.98)
        };
        p.progress_ring(
            r.x + r.w - 79.0,
            cy,
            8.0,
            2.2,
            data.timer.progress(),
            Rgba::rgba8(255, 255, 255, 0.16),
            ring_col,
        );
        p.clock_text(
            RectF::new(r.x + r.w - 66.0, r.y, 52.0, r.h),
            &data.timer.format_remaining(),
            cfg.clock_font,
            13.5,
            650,
            if is_paused {
                theme.text_secondary
            } else {
                pure_white
            },
            TextAlign::Right,
        );
        return;
    }

    if live_timer {
        let s = i18n::strings(cfg.language);
        if ui.is_hovered {
            p.push_clip(r);
            let sheen_x = ui.hover_x.clamp(r.x + 24.0, r.x + r.w - 24.0);
            p.radial_soft_glow(
                sheen_x,
                r.y + r.h,
                72.0,
                30.0,
                Rgba::rgba8(255, 255, 255, 0.08),
            );
            p.pop_clip();
        }
        let is_paused = data.timer.phase == TimerPhase::Paused;
        let accent = if data.timer.kind == TimerKind::Break {
            Rgba::rgba8(52, 211, 153, 0.98)
        } else {
            Rgba::rgba8(245, 158, 11, 0.98)
        };
        let ring_col = if is_paused { theme.text_muted } else { accent };
        if !is_paused {
            p.radial_soft_glow(r.x + 26.0, cy, 18.0, 18.0, accent.with_alpha(0.24));
        }
        p.progress_ring(
            r.x + 26.0,
            cy,
            10.5,
            2.6,
            data.timer.progress(),
            Rgba::rgba8(255, 255, 255, 0.16),
            ring_col,
        );
        let lbl = if is_paused {
            s.timer_paused
        } else if data.timer.kind == TimerKind::Break {
            s.timer_break
        } else {
            s.timer_focus
        };
        p.text(
            RectF::new(r.x + 46.0, r.y, 92.0, r.h),
            lbl,
            12.0,
            550,
            if is_paused {
                theme.text_muted
            } else {
                theme.text_secondary
            },
            TextAlign::Left,
        );
        p.clock_text(
            RectF::new(r.x + r.w - 124.0, r.y, 106.0, r.h),
            &data.timer.format_remaining(),
            cfg.clock_font,
            21.0,
            700,
            if is_paused {
                theme.text_secondary
            } else {
                pure_white
            },
            TextAlign::Right,
        );
        return;
    }

    if live_media {
        let wave_col = data.album_color.unwrap_or(pure_white);
        let luminous_wave = lerp_rgba(wave_col, pure_white, 0.25);

        // Left: enlarged 38×38 rounded album cover (14px margin matching the right equalizer).
        let cov = RectF::new(r.x + 14.0, cy - 19.0, 38.0, 38.0);
        if let Some(bm) = &data.music.cover {
            p.draw_rounded_bgra_bitmap(cov, 10.0, bm.width, bm.height, &bm.bgra);
        } else {
            p.fill_round_rect(cov, 10.0, Rgba::rgba8(255, 255, 255, 0.12));
            p.fluent_icon(cov, icons::MUSIC, 16.0, pure_white);
        }

        // Right: larger luminous 28×24 5-bar animated waveform.
        p.equalizer_bars_5(
            RectF::new(r.x + r.w - 42.0, cy - 12.0, 28.0, 24.0),
            ui.ambient_phase,
            0.55 + ui.rhythm_level * 0.45,
            luminous_wave,
        );

        let lyric = active_lyric_index(data.lyrics, data.music_pos_ms)
            .and_then(|i| data.lyrics.get(i))
            .map(|l| l.text.as_str());
        let fallback_txt = lyric.unwrap_or(data.music.title.as_str());
        let text_r = RectF::new(r.x + 60.0, r.y + 4.0, r.w - 110.0, r.h - 8.0);
        draw_rolling_marquee_text(
            p,
            text_r,
            &mut ui.pill_lyric_roll,
            fallback_txt,
            14.5,
            550,
            pure_white,
        );
        return;
    }

    // Subtle cursor-tracked hover sheen (outer rim is rendered continuously by GPU border_visual).
    if ui.is_hovered {
        p.push_clip(r);
        let sheen_x = ui.hover_x.clamp(r.x + 24.0, r.x + r.w - 24.0);
        p.radial_soft_glow(
            sheen_x,
            r.y + r.h,
            72.0,
            30.0,
            Rgba::rgba8(255, 255, 255, 0.08),
        );
        p.pop_clip();
    }

    // Optional App Pilot watching pulse on the far right edge.
    let pilot_pad = if data.pilot_status.is_watching() { 18.0 } else { 0.0 };
    if data.pilot_status.is_watching() {
        let pulse = (ui.ambient_phase * 3.2).sin() * 0.5 + 0.5;
        let em = Rgba::rgba8(52, 211, 153, 1.0);
        p.fill_ellipse(
            r.x + r.w - 14.0,
            cy,
            4.0 + pulse * 2.5,
            4.0 + pulse * 2.5,
            em.with_alpha(0.28 * (1.0 - pulse * 0.55)),
        );
        p.fill_ellipse(r.x + r.w - 14.0, cy, 2.8, 2.8, em);
    }

    // Right Zone: Hero display clock with tabular figures & 1Hz breathing colon.
    let font = cfg.clock_font;
    let main_size = 22.5;
    let main_weight = if font == ClockFont::Mono { 600 } else { 700 };
    let hh = format!("{:02}", now.hour());
    let mm = format!("{:02}", now.minute());
    let ss = if cfg.clock_show_seconds {
        Some(format!("{:02}", now.second()))
    } else {
        None
    };

    let hh_w = p.measure_clock_text_width(&hh, font, main_size, main_weight);
    let colon_w = p.measure_clock_text_width(":", font, 21.0, 600) + 2.0;
    let mm_w = p.measure_clock_text_width(&mm, font, main_size, main_weight);
    let ss_w = ss
        .as_deref()
        .map(|s| p.measure_clock_text_width(s, font, 11.5, 500) + 4.0)
        .unwrap_or(0.0);

    let total_clock_w = hh_w + colon_w + mm_w + ss_w;
    let right_x = r.x + r.w - 18.0 - pilot_pad;
    let clock_left_x = right_x - total_clock_w;

    p.clock_text(
        RectF::new(clock_left_x, r.y, hh_w + 1.0, r.h),
        &hh,
        font,
        main_size,
        main_weight,
        pure_white,
        TextAlign::Left,
    );
    let colon_alpha = if now.second() % 2 == 0 { 0.90 } else { 0.32 };
    p.clock_text(
        RectF::new(clock_left_x + hh_w, r.y - 1.5, colon_w, r.h),
        ":",
        font,
        21.0,
        600,
        pure_white.with_alpha(colon_alpha),
        TextAlign::Center,
    );
    p.clock_text(
        RectF::new(clock_left_x + hh_w + colon_w, r.y, mm_w + 1.0, r.h),
        &mm,
        font,
        main_size,
        main_weight,
        pure_white,
        TextAlign::Left,
    );
    if let Some(sec_str) = ss.as_deref() {
        p.clock_text(
            RectF::new(clock_left_x + hh_w + colon_w + mm_w + 3.0, r.y + 18.0, ss_w, 18.0),
            sec_str,
            font,
            11.5,
            500,
            theme.text_muted,
            TextAlign::Left,
        );
    }

    // Left Zone: Celestial calendar OR selected micro-widget (clipped safely left of clock).
    let left_limit = (clock_left_x - 10.0).max(r.x + 20.0);
    let left_clip = RectF::new(r.x + 6.0, r.y, (left_limit - (r.x + 6.0)).max(0.0), r.h);
    let s = i18n::strings(cfg.language);
    p.push_clip(left_clip);

    match cfg.pill_widget {
        PillWidget::None => {
            p.celestial_icon(r.x + 26.0, cy, now.hour());
            if cfg.clock_show_date {
                let text_x = r.x + 44.0;
                let max_w = (left_limit - text_x).max(0.0);
                let wd = localized_weekday(now.weekday(), cfg.language);
                let date_str = localized_date_full(now, cfg.language);
                p.text(
                    RectF::new(text_x, r.y + 8.0, max_w, 14.0),
                    wd,
                    9.5,
                    500,
                    theme.text_muted,
                    TextAlign::Left,
                );
                p.text(
                    RectF::new(text_x, r.y + 21.0, max_w, 18.0),
                    &date_str,
                    12.0,
                    550,
                    theme.text_secondary.with_alpha((theme.text_secondary.a + 0.08).min(0.95)),
                    TextAlign::Left,
                );
            }
        }
        PillWidget::Weather => {
            let mut next_x = r.x + 92.0;
            if let Some(w) = data.weather {
                let (_, zh_desc, en_desc) = map_wmo_code(w.wmo_code, w.kind != WeatherKind::ClearNight);
                let top_lbl = if !w.city.is_empty() && w.city.chars().count() <= 5 {
                    w.city.as_str()
                } else if cfg.language == Lang::Zh {
                    zh_desc
                } else {
                    en_desc
                };
                p.weather_icon(r.x + 25.0, cy, w.kind);
                p.text(
                    RectF::new(r.x + 42.0, r.y + 8.0, 56.0, 14.0),
                    top_lbl,
                    9.5,
                    500,
                    theme.text_muted,
                    TextAlign::Left,
                );
                p.clock_text(
                    RectF::new(r.x + 42.0, r.y + 20.0, 56.0, 20.0),
                    &format!("{}°", w.temp_c),
                    font,
                    13.5,
                    650,
                    pure_white,
                    TextAlign::Left,
                );
                next_x = r.x + 96.0;
            } else {
                p.weather_icon(r.x + 25.0, cy, WeatherKind::PartlyCloudy);
                let status_txt = if data.weather_loading {
                    s.weather_loading
                } else {
                    "--°"
                };
                p.text(
                    RectF::new(r.x + 42.0, r.y, 58.0, r.h),
                    status_txt,
                    10.5,
                    500,
                    theme.text_muted,
                    TextAlign::Left,
                );
            }
            if cfg.clock_show_date && next_x + 42.0 <= left_limit {
                p.line(
                    next_x,
                    cy - 10.0,
                    next_x,
                    cy + 10.0,
                    1.0,
                    theme.border,
                );
                draw_compact_date_block(
                    p,
                    next_x + 10.0,
                    r,
                    left_limit - (next_x + 10.0),
                    now,
                    cfg.language,
                    theme,
                );
            }
        }
        PillWidget::System => {
            let x0 = r.x + 18.0;
            let bar_x = x0 + 68.0;
            let bar_w = 28.0;
            let rows = [
                (
                    r.y + 10.0,
                    "CPU",
                    data.vitals.cpu_percent,
                    metric_tint(data.vitals.cpu_percent, Rgba::rgba8(56, 189, 248, 0.95)),
                ),
                (
                    r.y + 25.0,
                    "RAM",
                    data.vitals.ram_percent,
                    metric_tint(data.vitals.ram_percent, Rgba::rgba8(167, 139, 250, 0.95)),
                ),
            ];
            for (ry, label, pct, col) in rows {
                p.fill_ellipse(x0 + 3.0, ry + 6.5, 2.5, 2.5, col);
                p.text(
                    RectF::new(x0 + 9.0, ry, 28.0, 13.0),
                    label,
                    9.0,
                    500,
                    theme.text_muted,
                    TextAlign::Left,
                );
                p.clock_text(
                    RectF::new(x0 + 34.0, ry, 31.0, 13.0),
                    &format!("{pct:>2}%"),
                    font,
                    10.5,
                    600,
                    pure_white,
                    TextAlign::Right,
                );
                p.progress_bar(
                    RectF::new(bar_x, ry + 4.75, bar_w, 3.5),
                    pct as f32 / 100.0,
                    Rgba::rgba8(255, 255, 255, 0.14),
                    col,
                    false,
                );
            }
            let div_x = x0 + 106.0;
            if cfg.clock_show_date && div_x + 42.0 <= left_limit {
                p.line(
                    div_x,
                    cy - 10.0,
                    div_x,
                    cy + 10.0,
                    1.0,
                    theme.border,
                );
                draw_compact_date_block(
                    p,
                    div_x + 10.0,
                    r,
                    left_limit - (div_x + 10.0),
                    now,
                    cfg.language,
                    theme,
                );
            }
        }
        PillWidget::Network => {
            let x0 = r.x + 18.0;
            let down_s = format_speed(data.vitals.net_down_bps);
            let up_s = format_speed(data.vitals.net_up_bps);

            p.text(
                RectF::new(x0, r.y + 10.0, 12.0, 13.0),
                "↓",
                10.5,
                600,
                Rgba::rgba8(52, 211, 153, 0.96),
                TextAlign::Left,
            );
            p.clock_text(
                RectF::new(x0 + 13.0, r.y + 10.0, 74.0, 13.0),
                &down_s,
                font,
                11.0,
                600,
                pure_white,
                TextAlign::Left,
            );
            p.text(
                RectF::new(x0, r.y + 25.0, 12.0, 13.0),
                "↑",
                10.5,
                550,
                Rgba::rgba8(56, 189, 248, 0.92),
                TextAlign::Left,
            );
            p.clock_text(
                RectF::new(x0 + 13.0, r.y + 25.0, 74.0, 13.0),
                &up_s,
                font,
                10.5,
                500,
                theme.text_secondary,
                TextAlign::Left,
            );

            let div_x = x0 + 92.0;
            if cfg.clock_show_date && div_x + 42.0 <= left_limit {
                p.line(
                    div_x,
                    cy - 10.0,
                    div_x,
                    cy + 10.0,
                    1.0,
                    theme.border,
                );
                draw_compact_date_block(
                    p,
                    div_x + 10.0,
                    r,
                    left_limit - (div_x + 10.0),
                    now,
                    cfg.language,
                    theme,
                );
            }
        }
        PillWidget::Battery => {
            p.battery_icon(
                RectF::new(r.x + 18.0, cy - 6.5, 24.0, 13.0),
                data.vitals.battery_percent,
                data.vitals.battery_charging,
            );
            let (status_lbl, val_str, val_col) = match (data.vitals.battery_percent, data.vitals.battery_charging) {
                (Some(pct), true) => (
                    s.battery_charging,
                    format!("{pct}%"),
                    Rgba::rgba8(52, 211, 153, 0.96),
                ),
                (Some(pct), false) if pct <= 20 => (
                    s.battery_on_batt,
                    format!("{pct}%"),
                    Rgba::rgba8(251, 146, 60, 0.96),
                ),
                (Some(pct), false) => (s.battery_on_batt, format!("{pct}%"), pure_white),
                (None, _) => (
                    s.battery_ac,
                    "AC".to_string(),
                    Rgba::rgba8(52, 211, 153, 0.96),
                ),
            };
            p.text(
                RectF::new(r.x + 48.0, r.y + 8.0, 56.0, 14.0),
                status_lbl,
                9.0,
                500,
                theme.text_muted,
                TextAlign::Left,
            );
            p.clock_text(
                RectF::new(r.x + 48.0, r.y + 21.0, 56.0, 18.0),
                &val_str,
                font,
                12.5,
                650,
                val_col,
                TextAlign::Left,
            );
            let div_x = r.x + 104.0;
            if cfg.clock_show_date && div_x + 42.0 <= left_limit {
                p.line(
                    div_x,
                    cy - 10.0,
                    div_x,
                    cy + 10.0,
                    1.0,
                    theme.border,
                );
                draw_compact_date_block(
                    p,
                    div_x + 10.0,
                    r,
                    left_limit - (div_x + 10.0),
                    now,
                    cfg.language,
                    theme,
                );
            }
        }
    }

    p.pop_clip();
}

fn draw_timer_bar(
    p: &mut Painter,
    r: RectF,
    cfg: &Config,
    theme: &Theme,
    timer: &FocusTimer,
    phase: f32,
) {
    let s = i18n::strings(cfg.language);
    let white = Rgba::rgba8(248, 248, 252, 0.96);
    let obsidian = Rgba::rgba8(10, 11, 14, 0.96);
    let amber = Rgba::rgba8(245, 158, 11, 0.98);
    let emerald = Rgba::rgba8(52, 211, 153, 0.98);
    let transparent = Rgba::rgba8(0, 0, 0, 0.0);
    let ghost_hov = Rgba::rgba8(255, 255, 255, 0.12);

    let close_r = RectF::new(r.x + r.w - 36.0, r.y + 10.0, 24.0, 24.0);
    let close_act = if timer.is_finished() {
        Action::TimerDismiss
    } else {
        Action::CloseTimerBar
    };
    p.icon_button(
        close_r,
        12.0,
        transparent,
        ghost_hov,
        None,
        close_act,
        |p, br, hov| {
            p.fluent_icon(
                br,
                icons::CLOSE,
                10.5,
                if hov { white } else { theme.text_muted },
            );
        },
    );

    match timer.phase {
        TimerPhase::Idle => {
            p.progress_ring(
                r.x + 26.0,
                r.y + 22.0,
                8.5,
                2.2,
                0.75,
                Rgba::rgba8(255, 255, 255, 0.16),
                amber,
            );
            p.text(
                RectF::new(r.x + 42.0, r.y + 10.0, 96.0, 24.0),
                s.timer_title,
                12.5,
                600,
                white,
                TextAlign::Left,
            );

            // Right side: custom stepper (`-`, `25m`, `+`, `开始`)
            let start_r = RectF::new(close_r.x - 58.0, r.y + 10.0, 52.0, 24.0);
            p.pill_button(
                start_r,
                s.timer_start,
                white,
                obsidian,
                None,
                Action::TimerStartCustom,
            );
            let plus_r = RectF::new(start_r.x - 28.0, r.y + 10.0, 22.0, 24.0);
            p.pill_button(
                plus_r,
                "+",
                Rgba::rgba8(255, 255, 255, 0.08),
                white,
                Some(theme.border),
                Action::TimerCustomStep(1),
            );
            let val_r = RectF::new(plus_r.x - 42.0, r.y + 10.0, 40.0, 24.0);
            p.clock_text(
                val_r,
                &format!("{}m", timer.custom_mins),
                cfg.clock_font,
                12.0,
                600,
                white,
                TextAlign::Center,
            );
            let minus_r = RectF::new(val_r.x - 24.0, r.y + 10.0, 22.0, 24.0);
            p.pill_button(
                minus_r,
                "−",
                Rgba::rgba8(255, 255, 255, 0.08),
                white,
                Some(theme.border),
                Action::TimerCustomStep(-1),
            );

            // Bottom row: 4 preset pills (5 / 15 / 25 / 45 min)
            let gap = 8.0;
            let pad_x = 16.0;
            let pw = (r.w - pad_x * 2.0 - gap * 3.0) / 4.0;
            let py = r.y + 48.0;
            for (i, mins) in [5u32, 15, 25, 45].into_iter().enumerate() {
                let pr = RectF::new(r.x + pad_x + i as f32 * (pw + gap), py, pw, 32.0);
                let is_default = mins == 25;
                let bg = if is_default {
                    amber.with_alpha(0.20)
                } else {
                    Rgba::rgba8(255, 255, 255, 0.07)
                };
                let bd = if is_default {
                    amber.with_alpha(0.45)
                } else {
                    theme.border
                };
                p.pill_button(
                    pr,
                    &format!("{mins} {}", s.timer_min_suffix),
                    bg,
                    if is_default {
                        Rgba::rgba8(253, 224, 71, 0.98)
                    } else {
                        white
                    },
                    Some(bd),
                    Action::TimerStartPreset(mins),
                );
            }
        }
        TimerPhase::Running | TimerPhase::Paused => {
            let is_paused = timer.phase == TimerPhase::Paused;
            let accent = if timer.kind == TimerKind::Break {
                emerald
            } else {
                amber
            };
            let cy = r.y + r.h * 0.5;
            if !is_paused {
                p.radial_soft_glow(r.x + 36.0, cy, 28.0, 28.0, accent.with_alpha(0.22));
            }
            p.progress_ring(
                r.x + 36.0,
                cy,
                17.0,
                3.2,
                timer.progress(),
                Rgba::rgba8(255, 255, 255, 0.16),
                if is_paused { theme.text_muted } else { accent },
            );
            let lbl = if is_paused {
                s.timer_paused
            } else if timer.kind == TimerKind::Break {
                s.timer_break
            } else {
                s.timer_focus
            };
            p.text(
                RectF::new(r.x + 64.0, r.y + 18.0, 110.0, 16.0),
                lbl,
                11.0,
                500,
                theme.text_muted,
                TextAlign::Left,
            );
            p.clock_text(
                RectF::new(r.x + 64.0, r.y + 34.0, 130.0, 38.0),
                &timer.format_remaining(),
                cfg.clock_font,
                27.0,
                700,
                if is_paused {
                    theme.text_secondary
                } else {
                    white
                },
                TextAlign::Left,
            );

            // Right controls
            let by = r.y + 44.0;
            let cancel_r = RectF::new(r.x + r.w - 64.0, by, 48.0, 30.0);
            p.pill_button(
                cancel_r,
                s.timer_cancel,
                Rgba::rgba8(255, 255, 255, 0.06),
                Rgba::rgba8(253, 164, 175, 0.96),
                Some(Rgba::rgba8(244, 63, 94, 0.25)),
                Action::TimerCancel,
            );
            let add_r = RectF::new(cancel_r.x - 54.0, by, 48.0, 30.0);
            p.pill_button(
                add_r,
                "+1m",
                Rgba::rgba8(255, 255, 255, 0.08),
                white,
                Some(theme.border),
                Action::TimerAddMinute,
            );
            let pause_r = RectF::new(add_r.x - 66.0, by, 60.0, 30.0);
            p.pill_button(
                pause_r,
                if is_paused {
                    s.timer_resume
                } else {
                    s.timer_pause
                },
                white,
                obsidian,
                None,
                Action::TimerTogglePause,
            );
        }
        TimerPhase::Finished => {
            let pulse = (phase * 4.0).sin() * 0.5 + 0.5;
            let accent = if timer.kind == TimerKind::Break {
                amber
            } else {
                emerald
            };
            p.radial_soft_glow(
                r.x + 28.0,
                r.y + 24.0,
                24.0 + pulse * 10.0,
                24.0 + pulse * 10.0,
                accent.with_alpha(0.18 + pulse * 0.26),
            );
            p.progress_ring(
                r.x + 28.0,
                r.y + 24.0,
                10.5,
                2.6,
                1.0,
                Rgba::rgba8(255, 255, 255, 0.16),
                accent,
            );
            let title = if timer.kind == TimerKind::Break {
                s.timer_done_break
            } else {
                s.timer_done_focus
            };
            p.text(
                RectF::new(r.x + 48.0, r.y + 10.0, 170.0, 28.0),
                title,
                13.5,
                650,
                white,
                TextAlign::Left,
            );
            p.clock_text(
                RectF::new(close_r.x - 76.0, r.y + 10.0, 68.0, 28.0),
                "00:00",
                cfg.clock_font,
                16.0,
                700,
                accent,
                TextAlign::Right,
            );

            let pad_x = 16.0;
            let gap = 8.0;
            let bw = (r.w - pad_x * 2.0 - gap * 2.0) / 3.0;
            let py = r.y + 49.0;
            let (b0, b1) = if timer.kind == TimerKind::Focus {
                (
                    (s.timer_take_break, Action::TimerStartBreak(5)),
                    (s.timer_restart, Action::TimerRestartLast),
                )
            } else {
                (
                    (s.timer_restart, Action::TimerRestartLast),
                    (s.timer_take_break, Action::TimerStartBreak(5)),
                )
            };
            p.pill_button(
                RectF::new(r.x + pad_x, py, bw, 32.0),
                b0.0,
                white,
                obsidian,
                None,
                b0.1,
            );
            p.pill_button(
                RectF::new(r.x + pad_x + bw + gap, py, bw, 32.0),
                b1.0,
                Rgba::rgba8(255, 255, 255, 0.09),
                white,
                Some(theme.border),
                b1.1,
            );
            p.pill_button(
                RectF::new(r.x + pad_x + (bw + gap) * 2.0, py, bw, 32.0),
                s.timer_finish,
                Rgba::rgba8(255, 255, 255, 0.05),
                theme.text_secondary,
                Some(theme.border),
                Action::TimerDismiss,
            );
        }
    }
}

fn draw_buddy_eyes_pill(p: &mut Painter, r: RectF, theme: &Theme, ui: &IslandUiState) {
    // When awake, pure luminous white SDF capsule eyes are rendered at 180Hz on GPU
    // inside `IslandVisual` with native spring velocity tracking.
    if !ui.is_sleeping {
        return;
    }

    let cx = r.x + r.w * 0.5;
    let cy = r.y + r.h * 0.5;
    let arc_col = theme.text_secondary.with_alpha(theme.text_secondary.a.max(0.82));
    p.sleep_eye_arc(cx - 26.0, cy - 1.0, 20.0, arc_col);
    p.sleep_eye_arc(cx + 26.0, cy - 1.0, 20.0, arc_col);

    let z1_t = (ui.ambient_phase * 0.85) % 1.0;
    let z2_t = ((ui.ambient_phase * 0.85) + 0.5) % 1.0;
    let z1_a = (1.0 - (z1_t * 2.0 - 1.0).abs()).clamp(0.0, 1.0) * 0.70;
    let z2_a = (1.0 - (z2_t * 2.0 - 1.0).abs()).clamp(0.0, 1.0) * 0.70;
    p.text(
        RectF::new(
            cx + 36.0 + (z1_t * 4.2).sin() * 2.0,
            r.y + 11.0 - z1_t * 8.5,
            14.0,
            14.0,
        ),
        "z",
        10.5,
        500,
        theme.text_secondary.with_alpha(z1_a),
        TextAlign::Left,
    );
    p.text(
        RectF::new(
            cx + 44.0 + (z2_t * 4.2).cos() * 2.0,
            r.y + 8.0 - z2_t * 10.0,
            16.0,
            16.0,
        ),
        "Z",
        12.5,
        550,
        theme.text_secondary.with_alpha(z2_a),
        TextAlign::Left,
    );
}

fn draw_expanded(
    p: &mut Painter,
    shape: IslandShape,
    cfg: &Config,
    theme: &Theme,
    ui: &mut IslandUiState,
    data: &IslandRenderData<'_>,
) {
    let s = i18n::strings(cfg.language);
    let r = shape.rect;

    // Frameless 28px top bar — contiguous whole-pixel slots eliminate hover flicker & text jitter!
    for (idx, tab) in PanelId::ALL.iter().enumerate() {
        let slot_r = RectF::new(
            r.x + HEADER_PAD_X + idx as f32 * TAB_SLOT_W,
            r.y + HEADER_TOP,
            TAB_SLOT_W,
            HEADER_H,
        );
        let pill_r = tab_pill_canvas_rect(shape, idx);
        let active = !ui.settings.open && ui.active_tab == *tab;
        let act = Action::SwitchTab(*tab);
        let hov = p.is_hovered(act);
        if hov && !active {
            p.fill_round_rect(pill_r, pill_r.h * 0.5, Rgba::rgba8(255, 255, 255, 0.06));
        }
        // Keep font weight consistent across hover states so glyph metrics never shift!
        p.text(
            pill_r,
            tab.label(s),
            12.0,
            if active { 600 } else { 500 },
            if active {
                theme.text_primary
            } else if hov {
                theme.text_secondary
            } else {
                theme.text_muted
            },
            TextAlign::Center,
        );
        p.hit(slot_r, act);
    }

    // 3 borderless ghost Fluent icon buttons on right (subtle hover circle ONLY)
    let by = r.y + HEADER_TOP;
    let bsz = 28.0;
    let close_r = RectF::new(r.x + r.w - HEADER_PAD_X - bsz, by, bsz, bsz);
    let set_r = RectF::new(close_r.x - 4.0 - bsz, by, bsz, bsz);
    let face_r = RectF::new(set_r.x - 4.0 - bsz, by, bsz, bsz);

    let transparent = Rgba::rgba8(0, 0, 0, 0.0);
    let ghost_hov = Rgba::rgba8(255, 255, 255, 0.11);

    let face_is_eyes = cfg.idle_face == IdleFace::Eyes;
    p.icon_button(
        face_r,
        13.0,
        transparent,
        ghost_hov,
        None,
        Action::ToggleIdleFace,
        |p, br, hov| {
            p.fluent_icon(
                br,
                if face_is_eyes { icons::EYES } else { icons::CLOCK },
                12.5,
                if hov || face_is_eyes {
                    theme.text_primary
                } else {
                    theme.text_muted
                },
            );
        },
    );
    let settings_open = ui.settings.open;
    p.icon_button(
        set_r,
        13.0,
        if settings_open {
            Rgba::rgba8(255, 255, 255, 0.16)
        } else {
            transparent
        },
        ghost_hov,
        None,
        Action::OpenSettings,
        |p, br, hov| {
            p.fluent_icon(
                br,
                icons::SETTINGS,
                12.5,
                if settings_open || hov {
                    theme.text_primary
                } else {
                    theme.text_muted
                },
            );
        },
    );
    p.icon_button(
        close_r,
        13.0,
        transparent,
        ghost_hov,
        None,
        Action::CollapseIsland,
        |p, br, hov| {
            p.fluent_icon(
                br,
                icons::CLOSE,
                11.0,
                if hov { theme.text_primary } else { theme.text_muted },
            );
        },
    );

    let content_top = r.y + HEADER_TOP + HEADER_H + 8.0;
    let content = RectF::new(
        r.x + HEADER_PAD_X,
        content_top,
        r.w - HEADER_PAD_X * 2.0,
        (r.y + r.h - 14.0 - content_top).max(40.0),
    );

    p.push_clip(content);
    if ui.settings.open {
        let total_h = settings::draw_settings_panel(
            p,
            content,
            cfg,
            theme,
            &mut ui.settings,
            ui.caret_visible,
            data.ollama_models,
        );
        ui.settings.scroll.view_h = (content.h - 38.0).max(40.0);
        ui.settings.scroll.content_h = total_h;
        let max_off = ui.settings.scroll.max_offset();
        ui.settings.scroll.offset = ui.settings.scroll.offset.min(max_off);
        ui.settings.scroll_target = ui.settings.scroll_target.min(max_off);
    } else {
        match ui.active_tab {
            PanelId::Home => {
                ui.music_rects.seek_bar = RectF::new(0.0, 0.0, 0.0, 0.0);
                let lyrics_btn_t = if ui.controls_anim.initialized {
                    ui.controls_anim.lyrics_btn_spring.pos
                } else {
                    cfg.synced_lyrics as u8 as f32
                };
                let music_h = music::draw_compact_music_strip(
                    p,
                    content,
                    cfg,
                    theme,
                    data.music,
                    data.music_pos_ms,
                    data.album_color,
                    data.lyrics,
                    data.lyrics_loading,
                    &ui.home_lyric_roll,
                    lyrics_btn_t,
                    ui.ambient_phase,
                    &mut ui.music_rects,
                );
                let controls_area = RectF::new(
                    content.x,
                    content.y + music_h,
                    content.w,
                    (content.h - music_h).max(40.0),
                );
                controls::draw_controls_panel(
                    p,
                    controls_area,
                    cfg,
                    theme,
                    data.controls,
                    &ui.controls_anim,
                    &mut ui.controls_rects,
                );
            }
            PanelId::Ai => {
                ui.ai_scroll.view_h = (content.h - 100.0).max(40.0);
                let pilot_t = if ui.ai_anim_initialized {
                    ui.ai_pilot_spring.pos
                } else {
                    (ui.ai_pilot_mode || data.pilot_status.is_watching()) as u8 as f32
                };
                let web_t = if ui.ai_anim_initialized {
                    ui.ai_web_spring.pos
                } else {
                    cfg.ai.web_search as u8 as f32
                };
                let total_h = ai::draw_ai_panel(
                    p,
                    content,
                    cfg,
                    theme,
                    &ui.ai_input,
                    ui.caret_visible,
                    data.ai_messages,
                    data.ai_streaming,
                    ui.ai_pilot_mode,
                    pilot_t,
                    web_t,
                    data.pilot_status,
                    data.ai_attachment_label,
                    ui.ai_scroll.offset,
                    &ui.ai_slash_candidates,
                    ui.ai_slash_selected,
                    ui.ai_slash_spring.pos,
                    data.ollama_models,
                );
                ui.ai_scroll.content_h = total_h;
                ui.ai_scroll.clamp_bounds();
            }
            PanelId::Memory => {
                ui.memory_scroll.view_h = (content.h - 68.0).max(40.0);
                let total_h = memory::draw_memory_panel(
                    p,
                    content,
                    cfg,
                    theme,
                    &ui.memory_search,
                    ui.caret_visible,
                    data.memory_filter,
                    data.memory_items,
                    data.memory_thumbs,
                    ui.memory_scroll.offset,
                    ui.hovered_memory_id,
                    ui.expanded_memory_id,
                    ui.memory_list_reveal,
                    ui.memory_list_reveal_dir,
                    ui.memory_expand_spring.pos,
                    &mut ui.memory_row_rects,
                );
                ui.memory_scroll.content_h = total_h;
                ui.memory_scroll.clamp_bounds();
            }
            PanelId::Shelf => {
                let total_w = shelf::draw_shelf_panel(
                    p,
                    content,
                    cfg,
                    theme,
                    data.shelf_items,
                    ui.shelf_scroll.offset,
                    ui.hovered_shelf_idx,
                    &mut ui.shelf_tile_rects,
                );
                ui.shelf_scroll.view_h = content.w;
                ui.shelf_scroll.content_h = total_w;
                ui.shelf_scroll.clamp_bounds();
            }
        }
    }
    p.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyric_roll_state_animates_only_on_line_change() {
        let mut r = LyricRollState::default();
        assert!(!r.is_animating());
        // Initial populate snaps without animating
        assert!(!r.sync("First line"));
        assert_eq!(r.current, "First line");
        assert!(!r.is_animating());
        // Same line is a no-op
        assert!(!r.sync("First line"));
        // Changing to a new non-empty line triggers slide-fade
        assert!(r.sync("Second line"));
        assert_eq!(r.outgoing, "First line");
        assert_eq!(r.current, "Second line");
        assert!(r.is_animating());
        for _ in 0..4 {
            r.step(0.04);
        }
        assert!(r.is_animating());
        assert!(r.progress > 0.4 && r.progress < 0.6);
        for _ in 0..5 {
            r.step(0.04);
        }
        assert!(!r.is_animating());
        assert!(r.outgoing.is_empty());
        assert_eq!(r.progress, 1.0);
    }

    #[test]
    fn compute_marquee_offset_handles_short_dwell_scroll_and_end() {
        // Short line fits completely without scrolling
        assert_eq!(compute_marquee_offset(160.0, 310.0, 0.0, 5.0), (0.0, 0.0));
        assert_eq!(compute_marquee_offset(160.0, 310.0, 4.0, 5.0), (0.0, 0.0));

        // Long line holds at 0 during 0.75s initial dwell
        let (sx0, max_s) = compute_marquee_offset(420.0, 310.0, 0.4, 5.5);
        assert_eq!(sx0, 0.0);
        assert!((max_s - 122.0).abs() < 0.01);

        // Mid-line smoothly advances between 0 and max_s
        let (sx_mid, _) = compute_marquee_offset(420.0, 310.0, 2.8, 5.5);
        assert!(sx_mid > 10.0 && sx_mid < max_s - 10.0);

        // End of line settles cleanly at max_s
        let (sx_end, _) = compute_marquee_offset(420.0, 310.0, 6.0, 5.5);
        assert!((sx_end - max_s).abs() < 0.01);
    }
}
