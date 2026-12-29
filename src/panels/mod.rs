//! Dynamic Island renderer orchestrating Collapsed dual faces, OSD popups, and the 5 tabs.

mod ai;
mod controls;
mod memory;
mod music;
mod shelf;

use chrono::Local;
use std::collections::HashMap;

use crate::ai::ChatMessage;
use crate::anim::IslandAnimator;
use crate::config::{Config, IdleFace, Rgba, Theme};
use crate::controls::ControlsSnapshot;
use crate::i18n;
use crate::memory::{BgraImage, MemoryFilter, MemoryItem};
use crate::music::{active_lyric_index, LyricLine, MusicSnapshot};
use crate::osd::OsdKind;
use crate::pilot::PilotStatus;
use crate::presence::{IslandMode, IslandShape, RectF};
use crate::shelf::ShelfItem;
use crate::ui::{Action, Painter, PanelId, ScrollView, TextAlign, TextField};

pub use controls::ControlsHitRects;
pub use music::MusicHitRects;

pub struct IslandUiState {
    pub active_tab: PanelId,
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
    pub active_osd: Option<OsdKind>,
    pub music_rects: MusicHitRects,
    pub controls_rects: ControlsHitRects,
}

impl Default for IslandUiState {
    fn default() -> Self {
        Self {
            active_tab: PanelId::Music,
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
    pub anim: &'a IslandAnimator,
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
            p.fill_round_rect(r, shape.radius, Rgba::rgba8(255, 255, 255, 0.36));
            p.hit(
                RectF::new(r.x - 16.0, 0.0, r.w + 32.0, 22.0),
                Action::OpenIsland,
            );
        }
        IslandMode::Osd => {
            p.glass_rim(r, shape.radius, theme.accent, 1.15);
            if let Some(osd) = &ui.active_osd {
                let shake = data.anim.shake_x.pos;
                if shake.abs() > 0.1 {
                    p.push_content_transform(shake, 0.0, 1.0, 1.0, r.x + r.w * 0.5, r.y + r.h * 0.5);
                }
                draw_osd_pill(p, r, cfg, theme, osd);
                if shake.abs() > 0.1 {
                    p.reset_transform();
                }
            }
            p.hit(r, Action::OpenIsland);
        }
        IslandMode::Collapsed => {
            p.glass_rim(r, shape.radius, theme.accent, 1.0);
            match cfg.idle_face {
                IdleFace::Tool => draw_tool_pill(p, r, cfg, theme, data),
                IdleFace::Eyes => draw_buddy_eyes_pill(p, r, theme, ui, data.anim),
            }
            p.hit(r, Action::OpenIsland);
        }
        IslandMode::Expanded => {
            p.glass_rim(r, shape.radius, theme.accent, 1.0);
            draw_expanded(p, r, cfg, theme, ui, data);
        }
    }
}

fn draw_osd_pill(p: &mut Painter, r: RectF, cfg: &Config, theme: &Theme, osd: &OsdKind) {
    let s = i18n::strings(cfg.language);
    match osd {
        OsdKind::Volume { percent, muted } => {
            let label = if *muted {
                s.osd_muted.to_string()
            } else {
                format!("{}  {}%", s.osd_volume, percent)
            };
            p.text(
                RectF::new(r.x + 18.0, r.y + 4.0, 118.0, r.h - 8.0),
                &label,
                12.5,
                600,
                if *muted {
                    theme.text_secondary
                } else {
                    theme.text_primary
                },
                TextAlign::Left,
            );
            let bar = RectF::new(r.x + 136.0, r.y + (r.h - 6.0) * 0.5, r.w - 154.0, 6.0);
            p.progress_bar(
                bar,
                if *muted { 0.0 } else { *percent as f32 / 100.0 },
                Rgba::rgba8(255, 255, 255, 0.16),
                if *muted {
                    theme.text_muted
                } else {
                    theme.accent
                },
                false,
            );
        }
        OsdKind::Brightness { percent } => {
            p.text(
                RectF::new(r.x + 18.0, r.y + 4.0, 118.0, r.h - 8.0),
                &format!("{}  {}%", s.osd_brightness, percent),
                12.5,
                600,
                theme.text_primary,
                TextAlign::Left,
            );
            let bar = RectF::new(r.x + 136.0, r.y + (r.h - 6.0) * 0.5, r.w - 154.0, 6.0);
            p.progress_bar(
                bar,
                *percent as f32 / 100.0,
                Rgba::rgba8(255, 255, 255, 0.16),
                Rgba::rgba8(251, 191, 36, 0.94),
                false,
            );
        }
        OsdKind::Mic { muted } => {
            p.fill_ellipse(
                r.x + 22.0,
                r.y + r.h * 0.5,
                5.0,
                5.0,
                if *muted {
                    Rgba::rgba8(244, 63, 94, 0.95)
                } else {
                    theme.accent
                },
            );
            p.text(
                RectF::new(r.x + 36.0, r.y, r.w - 54.0, r.h),
                if *muted { s.osd_mic_muted } else { s.osd_mic_on },
                13.0,
                600,
                theme.text_primary,
                TextAlign::Left,
            );
        }
        OsdKind::CapsLock { on } => {
            p.fill_ellipse(
                r.x + 22.0,
                r.y + r.h * 0.5,
                5.0,
                5.0,
                if *on { theme.accent } else { theme.text_muted },
            );
            p.text(
                RectF::new(r.x + 36.0, r.y, r.w - 54.0, r.h),
                if *on { s.osd_caps_on } else { s.osd_caps_off },
                13.0,
                600,
                theme.text_primary,
                TextAlign::Left,
            );
        }
        OsdKind::Bluetooth { name, connected } => {
            p.fill_ellipse(
                r.x + 22.0,
                r.y + r.h * 0.5,
                5.0,
                5.0,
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
                RectF::new(r.x + 36.0, r.y, r.w - 54.0, r.h),
                &txt,
                12.0,
                550,
                theme.text_primary,
                TextAlign::Left,
            );
        }
        OsdKind::Toast { title, subtitle } => {
            p.fill_ellipse(r.x + 20.0, r.y + r.h * 0.5, 4.5, 4.5, theme.accent);
            if subtitle.is_empty() {
                p.text(
                    RectF::new(r.x + 32.0, r.y, r.w - 46.0, r.h),
                    title,
                    12.0,
                    600,
                    theme.text_primary,
                    TextAlign::Left,
                );
            } else {
                p.text(
                    RectF::new(r.x + 32.0, r.y + 4.0, r.w - 46.0, 18.0),
                    title,
                    11.5,
                    600,
                    theme.text_primary,
                    TextAlign::Left,
                );
                p.text(
                    RectF::new(r.x + 32.0, r.y + 21.0, r.w - 46.0, 16.0),
                    subtitle,
                    10.0,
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
    data: &IslandRenderData<'_>,
) {
    let now = Local::now();

    if cfg.closed_lyrics && data.music.playing && data.music.has_track() {
        // 08 Secondary Action: 4 animated rounded equalizer bars on the left
        p.equalizer_bars(
            RectF::new(r.x + 12.0, r.y + (r.h - 14.0) * 0.5, 16.0, 14.0),
            data.anim.clock_phase,
            0.55 + data.anim.rhythm_smooth.pos * 0.45,
            theme.accent,
        );
        let lyric = active_lyric_index(data.lyrics, data.music_pos_ms)
            .and_then(|i| data.lyrics.get(i))
            .map(|l| l.text.as_str());
        let main_txt = lyric.unwrap_or(data.music.title.as_str());
        p.push_clip(RectF::new(r.x + 34.0, r.y, r.w - 92.0, r.h));
        p.text(
            RectF::new(r.x + 34.0, r.y, r.w - 92.0, r.h),
            main_txt,
            11.5,
            550,
            theme.text_primary,
            TextAlign::Left,
        );
        p.pop_clip();
        p.text(
            RectF::new(r.x + r.w - 54.0, r.y, 40.0, r.h),
            &now.format("%H:%M").to_string(),
            11.5,
            600,
            theme.text_secondary,
            TextAlign::Right,
        );
        return;
    }

    p.fill_ellipse(r.x + 16.0, r.y + r.h * 0.5, 4.0, 4.0, theme.accent);
    let time_text = if cfg.clock_show_date {
        now.format("%m/%d  %H:%M").to_string()
    } else {
        now.format("%H:%M").to_string()
    };
    p.text(
        RectF::new(r.x + 26.0, r.y, r.w - 42.0, r.h),
        &time_text,
        13.5,
        600,
        theme.text_primary,
        TextAlign::Center,
    );
    if data.pilot_status.is_watching() {
        let pulse = (data.anim.clock_phase * 3.4).sin() * 0.5 + 0.5;
        let em = Rgba::rgba8(52, 211, 153, 1.0);
        p.fill_ellipse(
            r.x + r.w - 15.0,
            r.y + r.h * 0.5,
            4.5 + pulse * 3.0,
            4.5 + pulse * 3.0,
            em.with_alpha(0.32 * (1.0 - pulse * 0.55)),
        );
        p.fill_ellipse(r.x + r.w - 15.0, r.y + r.h * 0.5, 3.2, 3.2, em);
    } else {
        p.fill_ellipse(r.x + r.w - 15.0, r.y + r.h * 0.5, 2.0, 2.0, theme.text_muted);
    }
}

fn draw_buddy_eyes_pill(
    p: &mut Painter,
    r: RectF,
    theme: &Theme,
    ui: &IslandUiState,
    anim: &IslandAnimator,
) {
    // 07 Arcs: subtle curved orbital trajectory as eyes look left/right
    let dx = anim.eye_dx.pos;
    let dy = anim.eye_dy.pos;
    let arc_y = dy * 3.2 + dx * dx * 2.0;
    let cx = r.x + r.w * 0.5 + dx * 9.5;
    let cy = r.y + r.h * 0.5 + arc_y;

    // 05 Follow Through: lagging outer neon aura position
    let aura_arc_y = anim.aura_dy.pos * 3.2 + anim.aura_dx.pos * anim.aura_dx.pos * 2.0;
    let acx = r.x + r.w * 0.5 + anim.aura_dx.pos * 9.5;
    let acy = r.y + r.h * 0.5 + aura_arc_y;
    let eye_gap = 18.0;

    if ui.is_sleeping {
        p.sleep_eye_arc(cx - eye_gap, cy - 1.0, 12.0, theme.text_secondary);
        p.sleep_eye_arc(cx + eye_gap, cy - 1.0, 12.0, theme.text_secondary);
        // 07 Arcs + 08 Secondary Action: gently floating sine-wave z / Z glyphs
        let z1_t = (anim.clock_phase * 0.9) % 1.0;
        let z2_t = ((anim.clock_phase * 0.9) + 0.5) % 1.0;
        let z1_a = (1.0 - (z1_t * 2.0 - 1.0).abs()).clamp(0.0, 1.0) * 0.85;
        let z2_a = (1.0 - (z2_t * 2.0 - 1.0).abs()).clamp(0.0, 1.0) * 0.85;
        p.text(
            RectF::new(cx + 28.0 + (z1_t * 4.5).sin() * 2.0, r.y + 12.0 - z1_t * 9.0, 14.0, 14.0),
            "z",
            8.5,
            550,
            theme.accent.with_alpha(z1_a),
            TextAlign::Left,
        );
        p.text(
            RectF::new(cx + 35.0 + (z2_t * 4.5).cos() * 2.5, r.y + 10.0 - z2_t * 10.0, 16.0, 16.0),
            "Z",
            10.5,
            600,
            theme.accent.with_alpha(z2_a),
            TextAlign::Left,
        );
        return;
    }

    // 01 Squash & Stretch: volume-preserving rhythm bounce * blink * hover/drag excitement
    let excite = 1.0 + anim.drag_excite.pos * 0.22 + if ui.is_hovered { 0.10 } else { 0.0 };
    let rhy_sy = 1.0 + anim.rhythm_smooth.pos * 0.34;
    let rhy_sx = 1.0 / rhy_sy.sqrt();
    let ew = (9.6 * excite * rhy_sx * anim.blink_scale_x.pos).clamp(5.0, 16.0);
    let eh = (14.5 * excite * rhy_sy * anim.blink_scale_y.pos).clamp(1.8, 22.0);
    let lit = ui.is_hovered || anim.drag_excite.pos > 0.2 || anim.rhythm_smooth.pos > 0.14;
    let spec_dx = dx * 1.4;
    let spec_dy = dy * 1.1;

    p.glow_eye_parallax(
        cx - eye_gap,
        cy,
        acx - eye_gap,
        acy,
        ew,
        eh,
        spec_dx,
        spec_dy,
        theme.accent,
        lit,
    );
    p.glow_eye_parallax(
        cx + eye_gap,
        cy,
        acx + eye_gap,
        acy,
        ew,
        eh,
        spec_dx,
        spec_dy,
        theme.accent,
        lit,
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
    let pad = 16.0;
    let header_y = r.y + 12.0;
    let header_h = 32.0;

    let tab_bar_w = 336.0;
    let tab_bar = RectF::new(r.x + pad, header_y, tab_bar_w, header_h);
    p.fill_round_rect(tab_bar, 16.0, Rgba::rgba8(255, 255, 255, 0.06));
    p.stroke_round_rect(tab_bar, 16.0, 1.0, Rgba::rgba8(255, 255, 255, 0.08));

    let seg_w = tab_bar_w / (PanelId::ALL.len() as f32);

    // 01 Squash & Stretch + 05 Follow Through: liquid velocity-stretched active tab pill!
    let pill_pos = data.anim.tab_pill_idx.pos.clamp(0.0, (PanelId::ALL.len() - 1) as f32);
    let pill_stretch = (data.anim.tab_pill_idx.vel.abs() * 1.6).min(24.0);
    let pill_base_w = seg_w - 4.0;
    let pill_w = (pill_base_w + pill_stretch).min(tab_bar_w - 4.0);
    let pill_center_x = tab_bar.x + pill_pos * seg_w + seg_w * 0.5;
    let pill_x = (pill_center_x - pill_w * 0.5).clamp(tab_bar.x + 2.0, tab_bar.x + tab_bar_w - 2.0 - pill_w);
    let pill_r = RectF::new(pill_x, header_y + 2.0, pill_w, header_h - 4.0);
    p.fill_round_rect(pill_r, 14.0, theme.pill_active);
    p.stroke_round_rect(pill_r, 14.0, 1.0, theme.accent.with_alpha(0.40));

    for (idx, tab) in PanelId::ALL.iter().enumerate() {
        let tx = tab_bar.x + idx as f32 * seg_w;
        let tr = RectF::new(tx + 2.0, header_y + 2.0, seg_w - 4.0, header_h - 4.0);
        let active = ui.active_tab == *tab;
        p.text(
            tr,
            tab.label(s),
            12.0,
            if active { 600 } else { 450 },
            if active {
                theme.text_primary
            } else {
                theme.text_secondary
            },
            TextAlign::Center,
        );
        p.hit(tr, Action::SwitchTab(*tab));
    }

    let face_btn = RectF::new(r.x + r.w - pad - 148.0, header_y + 2.0, 68.0, header_h - 4.0);
    let face_label = match cfg.idle_face {
        IdleFace::Tool => s.switch_face_tool,
        IdleFace::Eyes => s.switch_face_eyes,
    };
    p.pill_button(
        face_btn,
        face_label,
        theme.card,
        theme.text_secondary,
        Some(theme.border),
        Action::ToggleIdleFace,
    );

    let set_btn = RectF::new(r.x + r.w - pad - 74.0, header_y + 2.0, 42.0, header_h - 4.0);
    p.pill_button(
        set_btn,
        s.settings,
        theme.card,
        theme.text_primary,
        Some(theme.border),
        Action::OpenSettings,
    );

    let close_btn = RectF::new(r.x + r.w - pad - 26.0, header_y + 3.0, 26.0, 26.0);
    p.pill_button(
        close_btn,
        "×",
        theme.card,
        theme.text_secondary,
        Some(theme.border),
        Action::CollapseIsland,
    );

    p.line(
        r.x + pad,
        header_y + header_h + 10.0,
        r.x + r.w - pad,
        header_y + header_h + 10.0,
        1.0,
        Rgba::rgba8(255, 255, 255, 0.08),
    );

    let content = RectF::new(
        r.x + pad,
        header_y + header_h + 18.0,
        r.w - pad * 2.0,
        r.h - (header_h + 52.0),
    );

    // 03 Staging + 05 Follow Through: fade & gentle slide/scale behind the expanding shell
    let c_alpha = data.anim.content_alpha.pos.clamp(0.0, 1.0);
    let c_dy = data.anim.content_offset_y.pos;
    let c_dx = data.anim.tab_slide_x.pos;
    let c_sc = data.anim.content_scale.pos.clamp(0.88, 1.06);
    p.push_clip(content);
    p.push_content_transform(
        c_dx,
        c_dy,
        c_sc,
        c_sc,
        content.x + content.w * 0.5,
        content.y + content.h * 0.5,
    );
    p.set_alpha(c_alpha);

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
                data.anim.clock_phase,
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
            ui.memory_scroll.view_h = (content.h - 62.0).max(40.0);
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
            ui.shelf_scroll.view_h = (content.h - 52.0).max(0.0);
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

    p.set_alpha(1.0);
    p.reset_transform();
    p.pop_clip();

    let footer_r = RectF::new(r.x + pad, r.y + r.h - 22.0, r.w - pad * 2.0, 16.0);
    let backend_label = if theme.use_host_blur {
        "Buddy v2 · D2D + Win11 Acrylic"
    } else {
        "Buddy v2 · D2D Solid Fallback"
    };
    p.text(
        footer_r,
        backend_label,
        10.5,
        450,
        theme.text_muted,
        TextAlign::Left,
    );
    p.text(
        footer_r,
        "Buddy v2 · 100% Native Rust",
        10.5,
        450,
        theme.text_muted,
        TextAlign::Right,
    );
}
