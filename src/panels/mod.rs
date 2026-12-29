//! Apple/macOS Dynamic Island renderer orchestrating the pitch-black collapsed notch,
//! OSD popups, frameless monochrome top bar, and 5 adaptive-height borderless panels.

mod ai;
mod controls;
mod memory;
mod music;
mod settings;
mod shelf;

use chrono::Local;
use std::collections::HashMap;

use crate::ai::ChatMessage;
use crate::config::{Config, IdleFace, Rgba, Theme};
use crate::controls::ControlsSnapshot;
use crate::i18n;
use crate::memory::{BgraImage, MemoryFilter, MemoryItem};
use crate::music::{active_lyric_index, LyricLine, MusicSnapshot};
use crate::osd::OsdKind;
use crate::pilot::PilotStatus;
use crate::presence::{IslandMode, IslandShape, RectF};
use crate::shelf::ShelfItem;
use crate::ui::{icons, Action, Painter, PanelId, ScrollView, TextAlign, TextField};

pub use controls::ControlsHitRects;
pub use music::MusicHitRects;
pub use settings::{InlineSettingsState, SettingsAiField, SettingsTab};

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
    pub is_hovered: bool,
    pub is_sleeping: bool,
    pub caret_visible: bool,
    pub rhythm_level: f32,
    pub ambient_phase: f32,
    pub active_osd: Option<OsdKind>,
    pub music_rects: MusicHitRects,
    pub controls_rects: ControlsHitRects,
    pub memory_row_rects: Vec<(i64, RectF)>,
    pub shelf_tile_rects: Vec<(usize, RectF)>,
    pub settings: InlineSettingsState,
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
            is_hovered: false,
            is_sleeping: false,
            caret_visible: true,
            rhythm_level: 0.0,
            ambient_phase: 0.0,
            active_osd: None,
            music_rects: MusicHitRects::default(),
            controls_rects: ControlsHitRects::default(),
            memory_row_rects: Vec::new(),
            shelf_tile_rects: Vec::new(),
            settings: InlineSettingsState::default(),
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
        IslandMode::Collapsed => {
            match cfg.idle_face {
                IdleFace::Tool => draw_tool_pill(p, r, cfg, theme, ui, data),
                IdleFace::Eyes => draw_buddy_eyes_pill(p, r, theme, ui),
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

fn draw_tool_pill(
    p: &mut Painter,
    r: RectF,
    cfg: &Config,
    _theme: &Theme,
    ui: &IslandUiState,
    data: &IslandRenderData<'_>,
) {
    let now = Local::now();
    let cy = r.y + r.h * 0.5;
    let pure_white = Rgba::rgba8(245, 245, 247, 0.92);

    if cfg.closed_lyrics && data.music.playing && data.music.has_track() {
        let wave_col = data.album_color.unwrap_or(pure_white);
        // Left: 30×30 rounded album cover
        let cov = RectF::new(r.x + 14.0, cy - 15.0, 30.0, 30.0);
        if let Some(bm) = &data.music.cover {
            p.draw_rounded_bgra_bitmap(cov, 8.0, bm.width, bm.height, &bm.bgra);
        } else {
            p.fill_round_rect(cov, 8.0, Rgba::rgba8(255, 255, 255, 0.12));
            p.fluent_icon(cov, icons::MUSIC, 14.0, pure_white);
        }

        // Right: album-tinted thin 4-bar waveform
        p.equalizer_bars(
            RectF::new(r.x + r.w - 34.0, cy - 8.0, 18.0, 16.0),
            ui.ambient_phase,
            0.55 + ui.rhythm_level * 0.45,
            wave_col,
        );

        let lyric = active_lyric_index(data.lyrics, data.music_pos_ms)
            .and_then(|i| data.lyrics.get(i))
            .map(|l| l.text.as_str());
        let main_txt = lyric.unwrap_or(data.music.title.as_str());
        let text_r = RectF::new(r.x + 52.0, r.y, r.w - 94.0, r.h);
        p.push_clip(text_r);
        p.text(text_r, main_txt, 13.5, 500, pure_white, TextAlign::Center);
        p.pop_clip();
        return;
    }

    // Ultra-clean pitch-black hardware notch clock — zero stray cyan dots!
    let time_text = if cfg.clock_show_date {
        now.format("%m/%d   %H:%M").to_string()
    } else {
        now.format("%H:%M").to_string()
    };
    let right_pad = if data.pilot_status.is_watching() { 26.0 } else { 0.0 };
    p.text(
        RectF::new(r.x + 10.0, r.y, r.w - 20.0 - right_pad, r.h),
        &time_text,
        16.5,
        550,
        pure_white,
        TextAlign::Center,
    );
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
}

fn draw_buddy_eyes_pill(p: &mut Painter, r: RectF, theme: &Theme, ui: &IslandUiState) {
    // When awake, pure luminous white SDF capsule eyes are rendered at 180Hz on GPU
    // inside `IslandVisual` with native spring velocity tracking.
    if !ui.is_sleeping {
        return;
    }

    let cx = r.x + r.w * 0.5;
    let cy = r.y + r.h * 0.5;
    p.sleep_eye_arc(cx - 26.0, cy - 1.0, 20.0, Rgba::rgba8(235, 235, 245, 0.78));
    p.sleep_eye_arc(cx + 26.0, cy - 1.0, 20.0, Rgba::rgba8(235, 235, 245, 0.78));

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
                    &mut ui.controls_rects,
                );
            }
            PanelId::Ai => {
                ui.ai_scroll.view_h = (content.h - 100.0).max(40.0);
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
                    data.pilot_status,
                    data.ai_attachment_label,
                    ui.ai_scroll.offset,
                );
                ui.ai_scroll.content_h = total_h;
                ui.ai_scroll.offset = ui.ai_scroll.offset.min(ui.ai_scroll.max_offset());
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
                    &mut ui.memory_row_rects,
                );
                ui.memory_scroll.content_h = total_h;
                ui.memory_scroll.offset = ui.memory_scroll.offset.min(ui.memory_scroll.max_offset());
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
                ui.shelf_scroll.offset = ui.shelf_scroll.offset.min(ui.shelf_scroll.max_offset());
            }
        }
    }
    p.pop_clip();
}
