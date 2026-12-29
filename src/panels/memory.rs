//! Memory tab placeholder (full SQLite FTS5 clipboard + 7-day screenshot vault arrives in M3).

use crate::config::{Config, Theme};
use crate::i18n;
use crate::presence::RectF;
use crate::ui::{Painter, TextAlign};

pub fn draw_memory_panel(p: &mut Painter, area: RectF, cfg: &Config, theme: &Theme) {
    let s = i18n::strings(cfg.language);
    p.text(
        RectF::new(area.x, area.y, area.w, 26.0),
        s.memory_title,
        16.0,
        650,
        theme.text_primary,
        TextAlign::Left,
    );
    p.text(
        RectF::new(area.x, area.y + 24.0, area.w, 18.0),
        s.memory_subtitle,
        11.5,
        450,
        theme.text_secondary,
        TextAlign::Left,
    );

    let card = RectF::new(area.x, area.y + 52.0, area.w, area.h - 62.0);
    p.fill_round_rect(card, 16.0, theme.card);
    p.stroke_round_rect(card, 16.0, 1.0, theme.border);

    let bw = (p.measure_text_width(s.memory_milestone, 11.5, 550) + 26.0).min(card.w - 32.0);
    let badge_r = RectF::new(card.x + (card.w - bw) * 0.5, card.y + card.h * 0.30, bw, 24.0);
    p.fill_round_rect(badge_r, 12.0, theme.accent_soft);
    p.stroke_round_rect(badge_r, 12.0, 1.0, theme.accent.with_alpha(0.45));
    p.text(badge_r, s.memory_milestone, 11.5, 550, theme.accent, TextAlign::Center);

    p.text_wrap(
        RectF::new(card.x + 28.0, badge_r.y + 34.0, card.w - 56.0, 56.0),
        s.memory_empty_hint,
        12.5,
        450,
        theme.text_secondary,
        TextAlign::Center,
    );
}
