//! AI tab (M1/M2 shell with IME input + attached Shelf file pill; full inference arrives in M4).

use std::path::Path;

use crate::config::{Config, Rgba, Theme};
use crate::i18n;
use crate::presence::RectF;
use crate::ui::{Action, Painter, TextAlign, TextField};

pub fn draw_ai_panel(
    p: &mut Painter,
    area: RectF,
    cfg: &Config,
    theme: &Theme,
    ai_input: &TextField,
    caret_visible: bool,
    attached_file: Option<&Path>,
) {
    let s = i18n::strings(cfg.language);
    p.text(
        RectF::new(area.x, area.y, area.w, 26.0),
        s.ai_title,
        16.0,
        650,
        theme.text_primary,
        TextAlign::Left,
    );
    p.text(
        RectF::new(area.x, area.y + 24.0, area.w, 18.0),
        s.ai_subtitle,
        11.5,
        450,
        theme.text_secondary,
        TextAlign::Left,
    );

    let pilot_card = RectF::new(area.x, area.y + 50.0, area.w, 114.0);
    p.fill_round_rect(pilot_card, 16.0, theme.card);
    p.stroke_round_rect(pilot_card, 16.0, 1.0, theme.accent.with_alpha(0.28));

    p.fill_ellipse(pilot_card.x + 18.0, pilot_card.y + 24.0, 4.0, 4.0, theme.accent);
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
        RectF::new(pilot_card.x + 16.0, pilot_card.y + 86.0, pilot_card.w - 32.0, 18.0),
        s.ai_milestone,
        11.0,
        500,
        theme.accent,
        TextAlign::Left,
    );

    if let Some(fp) = attached_file {
        let name = fp
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| fp.to_string_lossy().to_string());
        let chip = RectF::new(area.x, area.y + area.h - 82.0, area.w.min(280.0), 22.0);
        p.fill_round_rect(chip, 11.0, theme.accent_soft);
        p.stroke_round_rect(chip, 11.0, 1.0, theme.accent.with_alpha(0.45));
        p.text(
            RectF::new(chip.x + 10.0, chip.y, chip.w - 20.0, chip.h),
            &format!("{}: {name}", s.ai_attached_file),
            11.0,
            500,
            theme.accent,
            TextAlign::Left,
        );
    }

    let input_r = RectF::new(area.x, area.y + area.h - 52.0, area.w, 40.0);
    p.fill_round_rect(input_r, 12.0, Rgba::rgba8(0, 0, 0, 0.34));
    p.stroke_round_rect(
        input_r,
        12.0,
        1.0,
        if ai_input.focused {
            theme.accent.with_alpha(0.75)
        } else {
            theme.border
        },
    );
    p.hit(input_r, Action::FocusAiInput);

    let text_x = input_r.x + 14.0;
    let inner_r = RectF::new(text_x, input_r.y, input_r.w - 28.0, input_r.h);
    if ai_input.text.is_empty() {
        p.text(
            inner_r,
            s.ai_input_placeholder,
            12.5,
            450,
            theme.text_muted,
            TextAlign::Left,
        );
        if ai_input.focused && caret_visible {
            p.text_cursor(text_x, input_r.y + 11.0, 18.0, theme.accent);
        }
    } else {
        p.text(
            inner_r,
            &ai_input.text,
            12.5,
            450,
            theme.text_primary,
            TextAlign::Left,
        );
        if ai_input.focused && caret_visible {
            let prefix_w = p.measure_text_width(ai_input.before_cursor(), 12.5, 450);
            let cx = (text_x + prefix_w).min(input_r.x + input_r.w - 14.0);
            p.text_cursor(cx, input_r.y + 11.0, 18.0, theme.accent);
        }
    }
}
