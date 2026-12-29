//! Dynamic Island renderer orchestrating Collapsed dual faces, OSD popups, and the 5 tabs.
//!
//! Shell rounded borders, floating shadows, Buddy Eyes (awake), and the gliding
//! active tab highlight pill are rendered by GPU-native `Windows.UI.Composition`
//! visuals (`src/render/island.rs`) at 180Hz with zero per-frame D2D redraws.

mod ai;
mod controls;
mod memory;
mod music;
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

const HEADER_PAD: f32 = 16.0;
const HEADER_TOP: f32 = 14.0;
const HEADER_H: f32 = 34.0;
const TAB_BAR_W: f32 = 362.0;

/// Returns the active tab highlight pill rectangle in **shell-local DIP coordinates**
/// (shared verbatim between D2D label hitboxes and GPU `IslandVisual::set_tab_pill`).
pub fn tab_pill_local_rect(tab_idx: usize) -> RectF {
    let count = PanelId::ALL.len() as f32;
    let seg_w = TAB_BAR_W / count;
    let idx = (tab_idx.min(PanelId::ALL.len() - 1)) as f32;
    RectF::new(
        HEADER_PAD + idx * seg_w + 3.0,
        HEADER_TOP + 3.0,
        seg_w - 6.0,
        HEADER_H - 6.0,
    )
}

pub struct IslandUiState {
    pub active_tab: PanelId,
    pub hovered_action: Option<Action>,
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
}

impl Default for IslandUiState {
    fn default() -> Self {
        Self {
            active_tab: PanelId::Music,
            hovered_action: None,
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
        }
    }
}

pub struct IslandRenderData<'a> {
    pub music: &'a MusicSnapshot,
    pub music_pos_ms: u64,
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
    let r = shape.rect;
    match mode {
        IslandMode::Hidden => {}
        IslandMode::Slim => {
            p.fill_round_rect(r, shape.radius, Rgba::rgba8(255, 255, 255, 0.38));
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
            draw_expanded(p, r, cfg, theme, ui, data);
        }
    }
}

fn draw_osd_pill(p: &mut Painter, r: RectF, cfg: &Config, theme: &Theme, osd: &OsdKind) {
    let s = i18n::strings(cfg.language);
    let cy = r.y + r.h * 0.5;
    match osd {
        OsdKind::Volume { percent, muted } => {
            icons::volume(
                p,
                r.x + 22.0,
                cy,
                16.0,
                *muted,
                *percent as f32 / 100.0,
                if *muted {
                    theme.text_muted
                } else {
                    theme.accent
                },
            );
            let label = if *muted {
                s.osd_muted.to_string()
            } else {
                format!("{percent}%")
            };
            let bar = RectF::new(r.x + 42.0, cy - 3.0, r.w - 100.0, 6.0);
            p.progress_bar(
                bar,
                if *muted { 0.0 } else { *percent as f32 / 100.0 },
                Rgba::rgba8(255, 255, 255, 0.16),
                if *muted { theme.text_muted } else { theme.accent },
                false,
            );
            p.text(
                RectF::new(r.x + r.w - 52.0, r.y, 38.0, r.h),
                &label,
                12.0,
                600,
                if *muted {
                    theme.text_secondary
                } else {
                    theme.text_primary
                },
                TextAlign::Right,
            );
        }
        OsdKind::Brightness { percent } => {
            icons::sun(p, r.x + 22.0, cy, 16.0, Rgba::rgba8(251, 191, 36, 0.96));
            let bar = RectF::new(r.x + 42.0, cy - 3.0, r.w - 100.0, 6.0);
            p.progress_bar(
                bar,
                *percent as f32 / 100.0,
                Rgba::rgba8(255, 255, 255, 0.16),
                Rgba::rgba8(251, 191, 36, 0.96),
                false,
            );
            p.text(
                RectF::new(r.x + r.w - 52.0, r.y, 38.0, r.h),
                &format!("{percent}%"),
                12.0,
                600,
                theme.text_primary,
                TextAlign::Right,
            );
        }
        OsdKind::Mic { muted } => {
            icons::bell_off(
                p,
                r.x + 22.0,
                cy,
                15.0,
                if *muted {
                    Rgba::rgba8(244, 63, 94, 0.95)
                } else {
                    theme.accent
                },
            );
            p.text(
                RectF::new(r.x + 40.0, r.y, r.w - 56.0, r.h),
                if *muted { s.osd_mic_muted } else { s.osd_mic_on },
                12.5,
                600,
                theme.text_primary,
                TextAlign::Left,
            );
        }
        OsdKind::CapsLock { on } => {
            icons::bolt(
                p,
                r.x + 22.0,
                cy,
                15.0,
                if *on { theme.accent } else { theme.text_muted },
            );
            p.text(
                RectF::new(r.x + 40.0, r.y, r.w - 56.0, r.h),
                if *on { s.osd_caps_on } else { s.osd_caps_off },
                12.5,
                600,
                theme.text_primary,
                TextAlign::Left,
            );
        }
        OsdKind::Bluetooth { name, connected } => {
            icons::bluetooth(
                p,
                r.x + 22.0,
                cy,
                15.0,
                if *connected {
                    theme.accent
                } else {
                    theme.text_muted
                },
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
                RectF::new(r.x + 40.0, r.y, r.w - 56.0, r.h),
                &txt,
                12.0,
                550,
                theme.text_primary,
                TextAlign::Left,
            );
        }
        OsdKind::Toast { title, subtitle } => {
            icons::sparkle_ai(p, r.x + 22.0, cy, 14.0, theme.accent);
            if subtitle.is_empty() {
                p.text(
                    RectF::new(r.x + 38.0, r.y, r.w - 52.0, r.h),
                    title,
                    12.0,
                    600,
                    theme.text_primary,
                    TextAlign::Left,
                );
            } else {
                p.text(
                    RectF::new(r.x + 38.0, r.y + 4.0, r.w - 52.0, 18.0),
                    title,
                    11.5,
                    600,
                    theme.text_primary,
                    TextAlign::Left,
                );
                p.text(
                    RectF::new(r.x + 38.0, r.y + 21.0, r.w - 52.0, 16.0),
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
    theme: &Theme,
    ui: &IslandUiState,
    data: &IslandRenderData<'_>,
) {
    let now = Local::now();
    let cy = r.y + r.h * 0.5;

    if cfg.closed_lyrics && data.music.playing && data.music.has_track() {
        // Left: 20×20 rounded album cover (or accent note circle)
        let cov = RectF::new(r.x + 8.0, cy - 10.0, 20.0, 20.0);
        if let Some(bm) = &data.music.cover {
            p.draw_rounded_bgra_bitmap(cov, 6.0, bm.width, bm.height, &bm.bgra);
        } else {
            p.fill_round_rect(cov, 6.0, theme.accent_soft);
            icons::music_note(p, cov.x + 10.0, cov.y + 10.0, 11.0, theme.accent);
        }

        // Animated 4-bar equalizer
        p.equalizer_bars(
            RectF::new(r.x + 34.0, cy - 6.0, 15.0, 12.0),
            ui.ambient_phase,
            0.55 + ui.rhythm_level * 0.45,
            theme.accent,
        );

        let lyric = active_lyric_index(data.lyrics, data.music_pos_ms)
            .and_then(|i| data.lyrics.get(i))
            .map(|l| l.text.as_str());
        let main_txt = lyric.unwrap_or(data.music.title.as_str());
        let text_r = RectF::new(r.x + 55.0, r.y, r.w - 109.0, r.h);
        p.push_clip(text_r);
        p.text(
            text_r,
            main_txt,
            11.5,
            550,
            theme.text_primary,
            TextAlign::Left,
        );
        p.pop_clip();

        p.text(
            RectF::new(r.x + r.w - 50.0, r.y, 38.0, r.h),
            &now.format("%H:%M").to_string(),
            11.5,
            600,
            theme.text_secondary,
            TextAlign::Right,
        );
        return;
    }

    // Idle clock pill — minimal, balanced, calm
    p.fill_ellipse(r.x + 16.0, cy, 3.5, 3.5, theme.accent);
    let time_text = if cfg.clock_show_date {
        now.format("%m/%d · %H:%M").to_string()
    } else {
        now.format("%H:%M").to_string()
    };
    let right_pad = if data.pilot_status.is_watching() { 26.0 } else { 14.0 };
    p.text(
        RectF::new(r.x + 24.0, r.y, r.w - 24.0 - right_pad, r.h),
        &time_text,
        13.5,
        600,
        theme.text_primary,
        TextAlign::Center,
    );
    if data.pilot_status.is_watching() {
        let pulse = (ui.ambient_phase * 3.4).sin() * 0.5 + 0.5;
        let em = Rgba::rgba8(52, 211, 153, 1.0);
        p.fill_ellipse(
            r.x + r.w - 15.0,
            cy,
            4.2 + pulse * 2.8,
            4.2 + pulse * 2.8,
            em.with_alpha(0.32 * (1.0 - pulse * 0.55)),
        );
        p.fill_ellipse(r.x + r.w - 15.0, cy, 3.0, 3.0, em);
    }
}

fn draw_buddy_eyes_pill(p: &mut Painter, r: RectF, theme: &Theme, ui: &IslandUiState) {
    // When awake, GPU-native `IslandVisual` renders Buddy's smooth Gaussian-glow
    // SDF capsule eyes at 180Hz with zero Direct2D redraws!
    if !ui.is_sleeping {
        return;
    }

    let cx = r.x + r.w * 0.5;
    let cy = r.y + r.h * 0.5;
    p.sleep_eye_arc(cx - 13.0, cy - 0.5, 11.0, theme.text_secondary);
    p.sleep_eye_arc(cx + 13.0, cy - 0.5, 11.0, theme.text_secondary);

    let z1_t = (ui.ambient_phase * 0.85) % 1.0;
    let z2_t = ((ui.ambient_phase * 0.85) + 0.5) % 1.0;
    let z1_a = (1.0 - (z1_t * 2.0 - 1.0).abs()).clamp(0.0, 1.0) * 0.85;
    let z2_a = (1.0 - (z2_t * 2.0 - 1.0).abs()).clamp(0.0, 1.0) * 0.85;
    p.text(
        RectF::new(
            cx + 22.0 + (z1_t * 4.5).sin() * 2.0,
            r.y + 10.0 - z1_t * 8.0,
            12.0,
            12.0,
        ),
        "z",
        8.5,
        550,
        theme.accent.with_alpha(z1_a),
        TextAlign::Left,
    );
    p.text(
        RectF::new(
            cx + 29.0 + (z2_t * 4.5).cos() * 2.0,
            r.y + 8.0 - z2_t * 9.0,
            14.0,
            14.0,
        ),
        "Z",
        10.0,
        600,
        theme.accent.with_alpha(z2_a),
        TextAlign::Left,
    );
}

fn draw_expanded(
    p: &mut Painter,
    r: RectF,
    cfg: &Config,
    theme: &Theme,
    ui: &mut IslandUiState,
    data: &IslandRenderData<'_>,
) {
    let s = i18n::strings(cfg.language);
    let header_y = r.y + HEADER_TOP;

    // Recessed segmented tab bar (active pill itself is rendered by GPU `IslandVisual`!)
    let tab_bar = RectF::new(r.x + HEADER_PAD, header_y, TAB_BAR_W, HEADER_H);
    p.fill_round_rect(tab_bar, HEADER_H * 0.5, Rgba::rgba8(255, 255, 255, 0.055));
    p.stroke_round_rect(tab_bar, HEADER_H * 0.5, 1.0, Rgba::rgba8(255, 255, 255, 0.07));

    let seg_w = TAB_BAR_W / (PanelId::ALL.len() as f32);
    for (idx, tab) in PanelId::ALL.iter().enumerate() {
        let tx = tab_bar.x + idx as f32 * seg_w;
        let tr = RectF::new(tx + 3.0, header_y + 3.0, seg_w - 6.0, HEADER_H - 6.0);
        let active = ui.active_tab == *tab;
        let act = Action::SwitchTab(*tab);
        let hov = p.is_hovered(act);
        if hov && !active {
            p.fill_round_rect(tr, tr.h * 0.5, Rgba::rgba8(255, 255, 255, 0.05));
        }
        p.text(
            tr,
            tab.label(s),
            12.0,
            if active { 600 } else { 450 },
            if active {
                theme.text_primary
            } else if hov {
                theme.text_primary.with_alpha(0.88)
            } else {
                theme.text_secondary
            },
            TextAlign::Center,
        );
        p.hit(tr, act);
    }

    // 3 sleek 30×30 vector icon buttons on right
    let btn_y = header_y + 2.0;
    let btn_sz = 30.0;
    let close_r = RectF::new(r.x + r.w - HEADER_PAD - btn_sz, btn_y, btn_sz, btn_sz);
    let set_r = RectF::new(close_r.x - 6.0 - btn_sz, btn_y, btn_sz, btn_sz);
    let face_r = RectF::new(set_r.x - 6.0 - btn_sz, btn_y, btn_sz, btn_sz);

    let face_is_eyes = cfg.idle_face == IdleFace::Eyes;
    p.icon_button(
        face_r,
        10.0,
        if face_is_eyes { theme.accent_soft } else { theme.card },
        theme.card_hover,
        Some(if face_is_eyes {
            theme.accent.with_alpha(0.38)
        } else {
            theme.border
        }),
        Action::ToggleIdleFace,
        |p, br, hov| {
            let fg = if face_is_eyes {
                theme.accent
            } else if hov {
                theme.text_primary
            } else {
                theme.text_secondary
            };
            if face_is_eyes {
                icons::eyes(p, br.x + 15.0, br.y + 15.0, 15.0, fg);
            } else {
                icons::clock(p, br.x + 15.0, br.y + 15.0, 15.0, fg);
            }
        },
    );

    p.icon_button(
        set_r,
        10.0,
        theme.card,
        theme.card_hover,
        Some(theme.border),
        Action::OpenSettings,
        |p, br, hov| {
            icons::settings_gear(
                p,
                br.x + 15.0,
                br.y + 15.0,
                15.0,
                if hov { theme.text_primary } else { theme.text_secondary },
            );
        },
    );

    p.icon_button(
        close_r,
        10.0,
        theme.card,
        Rgba::rgba8(244, 63, 94, 0.22),
        Some(theme.border),
        Action::CollapseIsland,
        |p, br, hov| {
            icons::close_x(
                p,
                br.x + 15.0,
                br.y + 15.0,
                14.0,
                if hov {
                    Rgba::rgba8(254, 205, 211, 1.0)
                } else {
                    theme.text_secondary
                },
            );
        },
    );

    p.line(
        r.x + HEADER_PAD,
        header_y + HEADER_H + 10.0,
        r.x + r.w - HEADER_PAD,
        header_y + HEADER_H + 10.0,
        1.0,
        Rgba::rgba8(255, 255, 255, 0.06),
    );

    let content = RectF::new(
        r.x + HEADER_PAD,
        header_y + HEADER_H + 20.0,
        r.w - HEADER_PAD * 2.0,
        r.h - (HEADER_TOP + HEADER_H + 34.0),
    );

    p.push_clip(content);
    match ui.active_tab {
        PanelId::Music => {
            music::draw_music_panel(
                p,
                content,
                cfg,
                theme,
                data.music,
                data.music_pos_ms,
                data.lyrics,
                data.lyrics_loading,
                ui.ambient_phase,
                &mut ui.music_rects,
            );
        }
        PanelId::Ai => {
            ui.ai_scroll.view_h = (content.h - 110.0).max(40.0);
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
            );
            ui.memory_scroll.content_h = total_h;
            ui.memory_scroll.offset = ui.memory_scroll.offset.min(ui.memory_scroll.max_offset());
        }
        PanelId::Shelf => {
            ui.shelf_scroll.view_h = (content.h - 54.0).max(0.0);
            let total_h = shelf::draw_shelf_panel(
                p,
                content,
                cfg,
                theme,
                data.shelf_items,
                ui.shelf_scroll.offset,
            );
            ui.shelf_scroll.content_h = total_h;
            ui.shelf_scroll.offset = ui.shelf_scroll.offset.min(ui.shelf_scroll.max_offset());
        }
        PanelId::Controls => {
            controls::draw_controls_panel(
                p,
                content,
                cfg,
                theme,
                data.controls,
                &mut ui.controls_rects,
            );
        }
    }
    p.pop_clip();
}
