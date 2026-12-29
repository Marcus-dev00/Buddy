//! File Shelf tab: Copy/Move segmented toggle, dashed upload drop zone when empty,
//! crisp vector file/folder icons, and hover-highlighted quick action buttons.

use crate::config::{Config, Rgba, Theme};
use crate::i18n;
use crate::presence::RectF;
use crate::shelf::{format_size, ShelfItem};
use crate::ui::{icons, Action, Painter, TextAlign};

fn is_image_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".bmp")
        || lower.ends_with(".gif")
}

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
        RectF::new(area.x + 2.0, area.y, 160.0, 26.0),
        s.shelf_title,
        16.0,
        650,
        theme.text_primary,
        TextAlign::Left,
    );

    let seg = RectF::new(area.x + area.w - 256.0, area.y + 1.0, 128.0, 26.0);
    p.fill_round_rect(seg, 13.0, theme.card);
    p.stroke_round_rect(seg, 13.0, 1.0, theme.border);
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

    let drag_all_r = RectF::new(area.x + area.w - 120.0, area.y + 1.0, 66.0, 26.0);
    let clear_r = RectF::new(area.x + area.w - 48.0, area.y + 1.0, 48.0, 26.0);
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
        RectF::new(area.x + 2.0, area.y + 28.0, area.w, 16.0),
        s.shelf_subtitle,
        11.0,
        450,
        theme.text_muted,
        TextAlign::Left,
    );

    let list_r = RectF::new(area.x, area.y + 52.0, area.w, area.h - 54.0);
    if items.is_empty() {
        p.fill_round_rect(list_r, 18.0, theme.card.with_alpha(0.04));
        p.stroke_round_rect_dashed(list_r, 18.0, 1.4, theme.accent.with_alpha(0.38));
        let cx = list_r.x + list_r.w * 0.5;
        let cy = list_r.y + list_r.h * 0.37;
        p.fill_ellipse(cx, cy, 26.0, 26.0, theme.accent_soft);
        icons::tray_upload(p, cx, cy, 22.0, theme.accent);
        p.text(
            RectF::new(list_r.x + 24.0, cy + 34.0, list_r.w - 48.0, 24.0),
            s.shelf_empty_title,
            14.0,
            600,
            theme.text_primary,
            TextAlign::Center,
        );
        p.text_wrap(
            RectF::new(list_r.x + 32.0, cy + 58.0, list_r.w - 64.0, 40.0),
            s.shelf_drop_hint,
            12.0,
            450,
            theme.text_secondary,
            TextAlign::Center,
        );
        return 0.0;
    }

    let row_h = 48.0;
    let gap = 7.0;
    let total_h = items.len() as f32 * (row_h + gap);

    p.push_clip(list_r);
    for (idx, it) in items.iter().enumerate() {
        let ry = list_r.y + idx as f32 * (row_h + gap) - scroll_offset;
        if ry + row_h < list_r.y || ry > list_r.y + list_r.h {
            continue;
        }
        let row = RectF::new(list_r.x, ry, list_r.w, row_h);
        let drag_act = Action::ShelfItemPress(idx);
        p.fill_round_rect(
            row,
            13.0,
            if p.is_hovered(drag_act) {
                theme.card_hover
            } else {
                theme.card
            },
        );
        p.stroke_round_rect(row, 13.0, 1.0, theme.border);

        // Drag handle region (entire left portion of card)
        p.hit(RectF::new(row.x, row.y, row.w - 102.0, row.h), drag_act);

        let badge_r = RectF::new(row.x + 10.0, row.y + 8.0, 32.0, 32.0);
        p.fill_round_rect(badge_r, 9.0, theme.accent_soft);
        let bcx = badge_r.x + 16.0;
        let bcy = badge_r.y + 16.0;
        if it.is_dir {
            icons::folder(p, bcx, bcy, 16.0, theme.accent);
        } else if is_image_name(&it.name) {
            icons::image_frame(p, bcx, bcy, 16.0, theme.accent);
        } else {
            icons::file_doc(p, bcx, bcy, 16.0, theme.accent);
        }

        let meta_txt = if it.is_dir {
            format!("{} · {}", s.shelf_dir_label, it.parent_hint)
        } else {
            format!("{} · {}", format_size(it.size_bytes), it.parent_hint)
        };
        p.text(
            RectF::new(row.x + 52.0, row.y + 7.0, row.w - 156.0, 18.0),
            &it.name,
            12.5,
            600,
            theme.text_primary,
            TextAlign::Left,
        );
        p.text(
            RectF::new(row.x + 52.0, row.y + 25.0, row.w - 156.0, 15.0),
            &meta_txt,
            10.5,
            450,
            theme.text_muted,
            TextAlign::Left,
        );

        let by = row.y + 11.0;
        let subtle_bg = Rgba::rgba8(255, 255, 255, 0.05);
        let hover_bg = Rgba::rgba8(255, 255, 255, 0.14);

        p.icon_button(
            RectF::new(row.x + row.w - 94.0, by, 26.0, 26.0),
            8.0,
            theme.accent_soft.with_alpha(0.16),
            theme.accent_soft.with_alpha(0.30),
            None,
            Action::ShelfSendToAi(idx),
            |p, br, _| icons::sparkle_ai(p, br.x + 13.0, br.y + 13.0, 12.5, theme.accent),
        );
        p.icon_button(
            RectF::new(row.x + row.w - 64.0, by, 26.0, 26.0),
            8.0,
            subtle_bg,
            hover_bg,
            None,
            Action::ShelfOpenFolder(idx),
            |p, br, hov| {
                icons::external_arrow(
                    p,
                    br.x + 13.0,
                    br.y + 13.0,
                    12.5,
                    if hov { theme.text_primary } else { theme.text_secondary },
                );
            },
        );
        p.icon_button(
            RectF::new(row.x + row.w - 34.0, by, 26.0, 26.0),
            8.0,
            subtle_bg,
            Rgba::rgba8(244, 63, 94, 0.24),
            None,
            Action::ShelfRemove(idx),
            |p, br, hov| {
                icons::close_x(
                    p,
                    br.x + 13.0,
                    br.y + 13.0,
                    11.5,
                    if hov {
                        Rgba::rgba8(254, 205, 211, 1.0)
                    } else {
                        theme.text_muted
                    },
                );
            },
        );
    }
    p.pop_clip();
    total_h
}
