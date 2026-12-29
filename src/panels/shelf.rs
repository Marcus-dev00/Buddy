//! File Shelf tab: Copy/Move drag-out toggle, Drag All, Clear, and scrollable path cards.

use crate::config::{Config, Rgba, Theme};
use crate::i18n;
use crate::presence::RectF;
use crate::shelf::{format_size, ShelfItem};
use crate::ui::{Action, Painter, TextAlign};

pub fn draw_shelf_panel(
    p: &mut Painter,
    area: RectF,
    cfg: &Config,
    theme: &Theme,
    items: &[ShelfItem],
    scroll_offset: f32,
) -> f32 {
    let s = i18n::strings(cfg.language);

    // Header + Copy/Move switch + Drag All + Clear
    p.text(
        RectF::new(area.x, area.y, 160.0, 26.0),
        s.shelf_title,
        16.0,
        650,
        theme.text_primary,
        TextAlign::Left,
    );

    // Copy | Move segmented toggle
    let seg = RectF::new(area.x + area.w - 252.0, area.y + 1.0, 128.0, 24.0);
    p.fill_round_rect(seg, 12.0, theme.card);
    let copy_r = RectF::new(seg.x + 2.0, seg.y + 2.0, seg.w * 0.5 - 3.0, seg.h - 4.0);
    let move_r = RectF::new(seg.x + seg.w * 0.5 + 1.0, seg.y + 2.0, seg.w * 0.5 - 3.0, seg.h - 4.0);
    p.pill_button(
        copy_r,
        s.shelf_copy,
        if !cfg.shelf_move_mode {
            theme.accent_soft
        } else {
            Rgba::rgba8(0, 0, 0, 0.0)
        },
        if !cfg.shelf_move_mode {
            theme.accent
        } else {
            theme.text_muted
        },
        None,
        Action::SetShelfMoveMode(false),
    );
    p.pill_button(
        move_r,
        s.shelf_move,
        if cfg.shelf_move_mode {
            Rgba::rgba8(251, 191, 36, 0.22)
        } else {
            Rgba::rgba8(0, 0, 0, 0.0)
        },
        if cfg.shelf_move_mode {
            Rgba::rgba8(251, 191, 36, 0.96)
        } else {
            theme.text_muted
        },
        None,
        Action::SetShelfMoveMode(true),
    );

    let drag_all_r = RectF::new(area.x + area.w - 118.0, area.y + 1.0, 64.0, 24.0);
    let clear_r = RectF::new(area.x + area.w - 48.0, area.y + 1.0, 48.0, 24.0);
    if !items.is_empty() {
        p.pill_button(
            drag_all_r,
            s.shelf_drag_all,
            theme.card,
            theme.text_primary,
            Some(theme.border),
            Action::ShelfDragAll,
        );
        p.pill_button(
            clear_r,
            s.shelf_clear,
            theme.card,
            theme.text_secondary,
            Some(theme.border),
            Action::ShelfClear,
        );
    }

    p.text(
        RectF::new(area.x, area.y + 26.0, area.w, 16.0),
        s.shelf_subtitle,
        11.0,
        450,
        theme.text_muted,
        TextAlign::Left,
    );

    let list_r = RectF::new(area.x, area.y + 48.0, area.w, area.h - 52.0);
    if items.is_empty() {
        p.fill_round_rect(list_r, 16.0, theme.card);
        p.stroke_round_rect(list_r, 16.0, 1.0, theme.accent.with_alpha(0.28));
        p.text(
            RectF::new(list_r.x + 20.0, list_r.y + list_r.h * 0.32, list_r.w - 40.0, 24.0),
            s.shelf_empty_title,
            14.0,
            600,
            theme.text_primary,
            TextAlign::Center,
        );
        p.text_wrap(
            RectF::new(list_r.x + 28.0, list_r.y + list_r.h * 0.48, list_r.w - 56.0, 44.0),
            s.shelf_drop_hint,
            12.0,
            450,
            theme.text_secondary,
            TextAlign::Center,
        );
        return 0.0;
    }

    let row_h = 44.0;
    let gap = 6.0;
    let total_h = items.len() as f32 * (row_h + gap);

    p.push_clip(list_r);
    for (idx, it) in items.iter().enumerate() {
        let ry = list_r.y + idx as f32 * (row_h + gap) - scroll_offset;
        if ry + row_h < list_r.y || ry > list_r.y + list_r.h {
            continue;
        }
        let row = RectF::new(list_r.x, ry, list_r.w, row_h);
        p.fill_round_rect(row, 12.0, theme.card);
        p.stroke_round_rect(row, 12.0, 1.0, theme.border);

        // Drag handle region (entire left portion of card)
        let drag_area = RectF::new(row.x, row.y, row.w - 110.0, row.h);
        p.hit(drag_area, Action::ShelfItemPress(idx));

        let badge_r = RectF::new(row.x + 10.0, row.y + 9.0, 26.0, 26.0);
        p.fill_round_rect(badge_r, 8.0, theme.accent_soft);
        p.text(
            badge_r,
            if it.is_dir { "📁" } else { "📄" },
            13.0,
            500,
            theme.text_primary,
            TextAlign::Center,
        );

        let meta_txt = if it.is_dir {
            format!("{} · {}", s.shelf_dir_label, it.parent_hint)
        } else {
            format!("{} · {}", format_size(it.size_bytes), it.parent_hint)
        };
        p.text(
            RectF::new(row.x + 44.0, row.y + 5.0, row.w - 160.0, 18.0),
            &it.name,
            12.5,
            600,
            theme.text_primary,
            TextAlign::Left,
        );
        p.text(
            RectF::new(row.x + 44.0, row.y + 23.0, row.w - 160.0, 15.0),
            &meta_txt,
            10.5,
            450,
            theme.text_muted,
            TextAlign::Left,
        );

        // Quick action pills on right: AI / Folder / Remove
        p.pill_button(
            RectF::new(row.x + row.w - 102.0, row.y + 10.0, 34.0, 24.0),
            s.shelf_send_ai,
            theme.accent_soft,
            theme.accent,
            None,
            Action::ShelfSendToAi(idx),
        );
        p.pill_button(
            RectF::new(row.x + row.w - 64.0, row.y + 10.0, 28.0, 24.0),
            "↗",
            Rgba::rgba8(255, 255, 255, 0.08),
            theme.text_secondary,
            None,
            Action::ShelfOpenFolder(idx),
        );
        p.pill_button(
            RectF::new(row.x + row.w - 32.0, row.y + 10.0, 24.0, 24.0),
            "×",
            Rgba::rgba8(255, 255, 255, 0.06),
            theme.text_muted,
            None,
            Action::ShelfRemove(idx),
        );
    }
    p.pop_clip();
    total_h
}
