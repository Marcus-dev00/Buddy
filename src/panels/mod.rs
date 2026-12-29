//! M1 Dynamic Island panel rendering for the 5 core V1 tabs + dual idle faces.

use chrono::Local;

use crate::config::{Backdrop, Config, IdleFace, Rgba, Theme};
use crate::i18n;
use crate::presence::{IslandMode, IslandShape, RectF};
use crate::ui::{Action, Painter, PanelId, TextAlign, TextField};

pub struct IslandUiState {
    pub active_tab: PanelId,
    pub ai_input: TextField,
    pub hover_dx: f32,
    pub hover_dy: f32,
    pub is_hovered: bool,
    pub is_blinking: bool,
    pub is_sleeping: bool,
    pub caret_visible: bool,
}

impl Default for IslandUiState {
    fn default() -> Self {
        Self {
            active_tab: PanelId::Controls,
            ai_input: TextField::default(),
            hover_dx: 0.0,
            hover_dy: 0.0,
            is_hovered: false,
            is_blinking: false,
            is_sleeping: false,
            caret_visible: true,
        }
    }
}

/// Draws the current island frame (Slim, Collapsed Tool/Eyes, or Expanded 5-tab UI).
pub fn draw_island(
    p: &mut Painter,
    mode: IslandMode,
    shape: IslandShape,
    cfg: &Config,
    theme: &Theme,
    ui: &IslandUiState,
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
        IslandMode::Collapsed => {
            p.stroke_round_rect(r, shape.radius, 1.0, theme.border);
            match cfg.idle_face {
                IdleFace::Tool => draw_tool_pill(p, r, cfg, theme),
                IdleFace::Eyes => draw_buddy_eyes_pill(p, r, theme, ui),
            }
            p.hit(r, Action::OpenIsland);
        }
        IslandMode::Expanded => {
            p.stroke_round_rect(r, shape.radius, 1.0, theme.border);
            draw_expanded(p, r, cfg, theme, ui);
        }
    }
}

fn draw_tool_pill(p: &mut Painter, r: RectF, cfg: &Config, theme: &Theme) {
    let now = Local::now();
    // Subtle left status dot
    p.fill_ellipse(r.x + 18.0, r.y + r.h * 0.5, 4.0, 4.0, theme.accent);

    let time_text = if cfg.clock_show_date {
        now.format("%m/%d  %H:%M").to_string()
    } else {
        now.format("%H:%M").to_string()
    };
    let text_rect = RectF::new(r.x + 28.0, r.y, r.w - 44.0, r.h);
    p.text(
        text_rect,
        &time_text,
        13.5,
        600,
        theme.text_primary,
        TextAlign::Center,
    );

    // Subtle tiny right chevron hint dot
    p.fill_ellipse(
        r.x + r.w - 16.0,
        r.y + r.h * 0.5,
        2.0,
        2.0,
        theme.text_muted,
    );
}

fn draw_buddy_eyes_pill(p: &mut Painter, r: RectF, theme: &Theme, ui: &IslandUiState) {
    let cx = r.x + r.w * 0.5 + ui.hover_dx * 8.0;
    let cy = r.y + r.h * 0.5 + ui.hover_dy * 3.0;
    let eye_gap = 18.0;

    if ui.is_sleeping {
        p.sleep_eye_arc(cx - eye_gap, cy - 1.0, 12.0, theme.text_secondary);
        p.sleep_eye_arc(cx + eye_gap, cy - 1.0, 12.0, theme.text_secondary);
        p.text(
            RectF::new(cx + 30.0, r.y + 4.0, 26.0, 16.0),
            "zZ",
            9.5,
            500,
            theme.accent.with_alpha(0.75),
            TextAlign::Left,
        );
        return;
    }

    let (ew, eh) = if ui.is_blinking {
        (11.0, 2.0)
    } else if ui.is_hovered {
        (10.5, 16.0)
    } else {
        (9.5, 14.5)
    };
    p.glow_eye(cx - eye_gap, cy, ew, eh, theme.accent, ui.is_hovered);
    p.glow_eye(cx + eye_gap, cy, ew, eh, theme.accent, ui.is_hovered);
}

fn draw_expanded(
    p: &mut Painter,
    r: RectF,
    cfg: &Config,
    theme: &Theme,
    ui: &IslandUiState,
) {
    let s = i18n::strings(cfg.language);
    let pad = 16.0;
    let header_y = r.y + 12.0;
    let header_h = 32.0;

    // 5-tab pill bar on the left
    let tab_bar_w = 336.0;
    let tab_bar = RectF::new(r.x + pad, header_y, tab_bar_w, header_h);
    p.fill_round_rect(tab_bar, 16.0, Rgba::rgba8(255, 255, 255, 0.06));
    p.stroke_round_rect(tab_bar, 16.0, 1.0, Rgba::rgba8(255, 255, 255, 0.08));

    let seg_w = tab_bar_w / (PanelId::ALL.len() as f32);
    for (idx, tab) in PanelId::ALL.iter().enumerate() {
        let tx = tab_bar.x + idx as f32 * seg_w;
        let tr = RectF::new(tx + 2.0, header_y + 2.0, seg_w - 4.0, header_h - 4.0);
        let active = ui.active_tab == *tab;
        if active {
            p.fill_round_rect(tr, 14.0, theme.pill_active);
            p.stroke_round_rect(tr, 14.0, 1.0, theme.accent.with_alpha(0.35));
        }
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

    // Right header quick controls: Idle Face toggle, Settings, Collapse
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

    // Subtle divider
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
        header_y + header_h + 20.0,
        r.w - pad * 2.0,
        r.h - (header_h + 44.0),
    );

    match ui.active_tab {
        PanelId::Music => draw_placeholder_card(
            p,
            content,
            theme,
            s.music_title,
            s.music_subtitle,
            s.music_empty_hint,
            s.music_milestone,
        ),
        PanelId::Ai => draw_ai_panel(p, content, cfg, theme, ui),
        PanelId::Memory => draw_placeholder_card(
            p,
            content,
            theme,
            s.memory_title,
            s.memory_subtitle,
            s.memory_empty_hint,
            s.memory_milestone,
        ),
        PanelId::Shelf => draw_placeholder_card(
            p,
            content,
            theme,
            s.shelf_title,
            s.shelf_subtitle,
            s.shelf_drop_hint,
            s.shelf_milestone,
        ),
        PanelId::Controls => draw_controls_panel(p, content, cfg, theme),
    }

    // Footer status strip
    let footer_r = RectF::new(r.x + pad, r.y + r.h - 24.0, r.w - pad * 2.0, 18.0);
    let backend_label = if theme.use_host_blur {
        "Pure Rust · D2D + Win11 Acrylic"
    } else {
        "Pure Rust · D2D Solid Fallback"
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
        "Buddy v2.0-alpha.1 (M1)",
        10.5,
        450,
        theme.text_muted,
        TextAlign::Right,
    );
}

fn draw_placeholder_card(
    p: &mut Painter,
    area: RectF,
    theme: &Theme,
    title: &str,
    subtitle: &str,
    hint: &str,
    badge: &str,
) {
    p.text(
        RectF::new(area.x, area.y, area.w, 26.0),
        title,
        17.0,
        650,
        theme.text_primary,
        TextAlign::Left,
    );
    p.text(
        RectF::new(area.x, area.y + 26.0, area.w, 20.0),
        subtitle,
        12.0,
        450,
        theme.text_secondary,
        TextAlign::Left,
    );

    let card = RectF::new(area.x, area.y + 58.0, area.w, area.h - 76.0);
    p.fill_round_rect(card, 16.0, theme.card);
    p.stroke_round_rect(card, 16.0, 1.0, theme.border);

    // Accent badge
    let b_w = (p.measure_text_width(badge, 11.5, 550) + 26.0).min(card.w - 32.0);
    let badge_r = RectF::new(
        card.x + (card.w - b_w) * 0.5,
        card.y + card.h * 0.30,
        b_w,
        24.0,
    );
    p.fill_round_rect(badge_r, 12.0, theme.accent_soft);
    p.stroke_round_rect(badge_r, 12.0, 1.0, theme.accent.with_alpha(0.45));
    p.text(badge_r, badge, 11.5, 550, theme.accent, TextAlign::Center);

    p.text_wrap(
        RectF::new(card.x + 28.0, badge_r.y + 34.0, card.w - 56.0, 56.0),
        hint,
        12.5,
        450,
        theme.text_secondary,
        TextAlign::Center,
    );
}

fn draw_ai_panel(
    p: &mut Painter,
    area: RectF,
    cfg: &Config,
    theme: &Theme,
    ui: &IslandUiState,
) {
    let s = i18n::strings(cfg.language);
    p.text(
        RectF::new(area.x, area.y, area.w, 26.0),
        s.ai_title,
        17.0,
        650,
        theme.text_primary,
        TextAlign::Left,
    );
    p.text(
        RectF::new(area.x, area.y + 26.0, area.w, 18.0),
        s.ai_subtitle,
        12.0,
        450,
        theme.text_secondary,
        TextAlign::Left,
    );

    // Highlight card for App Pilot
    let pilot_card = RectF::new(area.x, area.y + 56.0, area.w, 112.0);
    p.fill_round_rect(pilot_card, 16.0, theme.card);
    p.stroke_round_rect(pilot_card, 16.0, 1.0, theme.accent.with_alpha(0.28));

    let dot_r = 4.0;
    p.fill_ellipse(pilot_card.x + 18.0, pilot_card.y + 24.0, dot_r, dot_r, theme.accent);
    p.text(
        RectF::new(pilot_card.x + 28.0, pilot_card.y + 12.0, pilot_card.w - 44.0, 24.0),
        s.ai_pilot_title,
        13.5,
        600,
        theme.text_primary,
        TextAlign::Left,
    );
    p.text_wrap(
        RectF::new(pilot_card.x + 16.0, pilot_card.y + 40.0, pilot_card.w - 32.0, 44.0),
        s.ai_pilot_desc,
        12.0,
        450,
        theme.text_secondary,
        TextAlign::Left,
    );
    p.text(
        RectF::new(pilot_card.x + 16.0, pilot_card.y + 84.0, pilot_card.w - 32.0, 18.0),
        s.ai_milestone,
        11.0,
        500,
        theme.accent,
        TextAlign::Left,
    );

    // Interactive native Direct2D input box (supports IME + typing right in M1!)
    let input_r = RectF::new(area.x, area.y + area.h - 58.0, area.w, 40.0);
    p.fill_round_rect(input_r, 12.0, Rgba::rgba8(0, 0, 0, 0.34));
    p.stroke_round_rect(
        input_r,
        12.0,
        1.0,
        if ui.ai_input.focused {
            theme.accent.with_alpha(0.75)
        } else {
            theme.border
        },
    );
    p.hit(input_r, Action::FocusAiInput);

    let text_x = input_r.x + 14.0;
    let inner_r = RectF::new(text_x, input_r.y, input_r.w - 28.0, input_r.h);
    if ui.ai_input.text.is_empty() {
        p.text(
            inner_r,
            s.ai_input_placeholder,
            12.5,
            450,
            theme.text_muted,
            TextAlign::Left,
        );
        if ui.ai_input.focused && ui.caret_visible {
            p.text_cursor(text_x, input_r.y + 11.0, 18.0, theme.accent);
        }
    } else {
        p.text(
            inner_r,
            &ui.ai_input.text,
            12.5,
            450,
            theme.text_primary,
            TextAlign::Left,
        );
        if ui.ai_input.focused && ui.caret_visible {
            let prefix_w = p.measure_text_width(ui.ai_input.before_cursor(), 12.5, 450);
            let cx = (text_x + prefix_w).min(input_r.x + input_r.w - 14.0);
            p.text_cursor(cx, input_r.y + 11.0, 18.0, theme.accent);
        }
    }
}

fn draw_controls_panel(p: &mut Painter, area: RectF, cfg: &Config, theme: &Theme) {
    let s = i18n::strings(cfg.language);
    p.text(
        RectF::new(area.x, area.y, area.w, 26.0),
        s.controls_title,
        17.0,
        650,
        theme.text_primary,
        TextAlign::Left,
    );
    p.text(
        RectF::new(area.x, area.y + 26.0, area.w, 18.0),
        s.controls_appearance,
        12.0,
        450,
        theme.text_secondary,
        TextAlign::Left,
    );

    // 2x2 grid of live interactive appearance tiles
    let gap = 10.0;
    let tile_w = (area.w - gap) * 0.5;
    let tile_h = 58.0;
    let top_y = area.y + 56.0;

    let tiles = [
        (
            RectF::new(area.x, top_y, tile_w, tile_h),
            s.settings_idle_face,
            match cfg.idle_face {
                IdleFace::Tool => s.face_tool,
                IdleFace::Eyes => s.face_eyes,
            },
            cfg.idle_face == IdleFace::Eyes,
            Action::ToggleIdleFace,
        ),
        (
            RectF::new(area.x + tile_w + gap, top_y, tile_w, tile_h),
            s.settings_backdrop,
            match cfg.backdrop {
                Backdrop::Glass => s.backdrop_glass,
                Backdrop::Solid => s.backdrop_solid,
            },
            cfg.backdrop == Backdrop::Glass,
            Action::SetBackdrop(match cfg.backdrop {
                Backdrop::Glass => Backdrop::Solid,
                Backdrop::Solid => Backdrop::Glass,
            }),
        ),
        (
            RectF::new(area.x, top_y + tile_h + gap, tile_w, tile_h),
            s.settings_oled_hide,
            if cfg.oled_hide { s.on } else { s.off },
            cfg.oled_hide,
            Action::ToggleOledHide,
        ),
        (
            RectF::new(area.x + tile_w + gap, top_y + tile_h + gap, tile_w, tile_h),
            s.settings_slim_max,
            if cfg.slim_on_maximize { s.on } else { s.off },
            cfg.slim_on_maximize,
            Action::ToggleSlimOnMax,
        ),
    ];

    for (tr, title, val, active, action) in tiles {
        let bg = if active { theme.accent_soft } else { theme.card };
        let bc = if active {
            theme.accent.with_alpha(0.50)
        } else {
            theme.border
        };
        p.fill_round_rect(tr, 14.0, bg);
        p.stroke_round_rect(tr, 14.0, 1.0, bc);
        p.text(
            RectF::new(tr.x + 14.0, tr.y + 10.0, tr.w - 28.0, 18.0),
            title,
            11.5,
            500,
            theme.text_secondary,
            TextAlign::Left,
        );
        p.text(
            RectF::new(tr.x + 14.0, tr.y + 28.0, tr.w - 28.0, 22.0),
            val,
            14.0,
            650,
            if active {
                theme.text_primary
            } else {
                theme.text_secondary
            },
            TextAlign::Left,
        );
        p.hit(tr, action);
    }

    // Bottom hint banner
    let hint_r = RectF::new(area.x, top_y + (tile_h + gap) * 2.0 + 4.0, area.w, 52.0);
    p.fill_round_rect(hint_r, 12.0, theme.card);
    p.stroke_round_rect(hint_r, 12.0, 1.0, theme.border);
    p.text_wrap(
        RectF::new(hint_r.x + 14.0, hint_r.y + 6.0, hint_r.w - 28.0, hint_r.h - 12.0),
        s.controls_system_hint,
        11.5,
        450,
        theme.text_muted,
        TextAlign::Left,
    );
}
