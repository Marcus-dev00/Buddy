//! File Shelf tab (`492×210`): Boring.Notch-inspired horizontal AirDrop file tray.
//! Rounded minimal tiles arranged horizontally for instant drag-out; corner action
//! buttons reveal quietly only on tile hover.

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

#[allow(clippy::too_many_arguments)]
pub fn draw_shelf_panel(
    p: &mut Painter,
    area: RectF,
    cfg: &Config,
    theme: &Theme,
    items: &[ShelfItem],
    scroll_offset: f32,
    hovered_idx: Option<usize>,
    out_tile_rects: &mut Vec<(usize, RectF)>,
) -> f32 {
    let s = i18n::strings(cfg.language);
    let white = Rgba::rgba8(245, 245, 247, 0.96);
    let transparent = Rgba::rgba8(0, 0, 0, 0.0);

    // Subtle inline toolbar
    let seg = RectF::new(area.x, area.y + 2.0, 118.0, 24.0);
    p.fill_round_rect(seg, 12.0, Rgba::rgba8(255, 255, 255, 0.06));
    let copy_r = RectF::new(seg.x + 2.0, seg.y + 2.0, seg.w * 0.5 - 3.0, seg.h - 4.0);
    let move_r = RectF::new(seg.x + seg.w * 0.5 + 1.0, seg.y + 2.0, seg.w * 0.5 - 3.0, seg.h - 4.0);
    p.pill_button(
        copy_r,
        s.shelf_copy,
        if !cfg.shelf_move_mode {
            Rgba::rgba8(255, 255, 255, 0.16)
        } else {
            transparent
        },
        if !cfg.shelf_move_mode { white } else { theme.text_muted },
        None,
        Action::SetShelfMoveMode(false),
    );
    p.pill_button(
        move_r,
        s.shelf_move,
        if cfg.shelf_move_mode {
            Rgba::rgba8(255, 255, 255, 0.16)
        } else {
            transparent
        },
        if cfg.shelf_move_mode { white } else { theme.text_muted },
        None,
        Action::SetShelfMoveMode(true),
    );

    if !items.is_empty() {
        p.pill_button(
            RectF::new(area.x + area.w - 114.0, area.y + 2.0, 62.0, 24.0),
            s.shelf_drag_all,
            transparent,
            theme.text_secondary,
            None,
            Action::ShelfDragAll,
        );
        p.pill_button(
            RectF::new(area.x + area.w - 48.0, area.y + 2.0, 48.0, 24.0),
            s.shelf_clear,
            transparent,
            theme.text_muted,
            None,
            Action::ShelfClear,
        );
    }

    let tray_r = RectF::new(area.x, area.y + 36.0, area.w, area.h - 40.0);
    if items.is_empty() {
        p.fill_round_rect(tray_r, 16.0, Rgba::rgba8(255, 255, 255, 0.03));
        p.stroke_round_rect_dashed(tray_r, 16.0, 1.2, Rgba::rgba8(255, 255, 255, 0.16));
        let cx = tray_r.x + tray_r.w * 0.5;
        let cy = tray_r.y + tray_r.h * 0.39;
        p.fluent_icon(
            RectF::new(cx - 18.0, cy - 18.0, 36.0, 36.0),
            icons::UPLOAD,
            22.0,
            theme.text_secondary,
        );
        p.text(
            RectF::new(tray_r.x + 20.0, cy + 20.0, tray_r.w - 40.0, 22.0),
            s.shelf_drop_hint,
            12.0,
            450,
            theme.text_muted,
            TextAlign::Center,
        );
        return 0.0;
    }

    // Horizontal AirDrop-style file tiles
    let tile_w = 88.0;
    let tile_h = (tray_r.h - 4.0).clamp(88.0, 114.0);
    let gap = 10.0;
    let total_w = items.len() as f32 * (tile_w + gap);

    p.push_clip(tray_r);
    for (idx, it) in items.iter().enumerate() {
        let tx = tray_r.x + idx as f32 * (tile_w + gap) - scroll_offset;
        if tx + tile_w < tray_r.x || tx > tray_r.x + tray_r.w {
            continue;
        }
        let tile = RectF::new(tx, tray_r.y + 2.0, tile_w, tile_h);
        let is_hov = hovered_idx == Some(idx);
        out_tile_rects.push((idx, tile));

        p.fill_round_rect(
            tile,
            14.0,
            if is_hov {
                Rgba::rgba8(255, 255, 255, 0.11)
            } else {
                Rgba::rgba8(255, 255, 255, 0.055)
            },
        );
        // Entire tile body initiates drag-out
        p.hit(tile, Action::ShelfItemPress(idx));

        // Large crisp Fluent icon centered
        let icon_glyph = if it.is_dir {
            icons::FOLDER
        } else if is_image_name(&it.name) {
            icons::IMAGE
        } else {
            icons::FILE
        };
        p.fluent_icon(
            RectF::new(tile.x + 22.0, tile.y + 18.0, 44.0, 40.0),
            icon_glyph,
            28.0,
            if is_hov { white } else { Rgba::rgba8(235, 235, 245, 0.80) },
        );

        let short_name: String = it.name.chars().take(12).collect();
        p.text(
            RectF::new(tile.x + 6.0, tile.y + tile_h - 38.0, tile.w - 12.0, 17.0),
            &short_name,
            11.0,
            550,
            white,
            TextAlign::Center,
        );
        let meta = if it.is_dir {
            s.shelf_dir_label.to_string()
        } else {
            format_size(it.size_bytes)
        };
        p.text(
            RectF::new(tile.x + 6.0, tile.y + tile_h - 21.0, tile.w - 12.0, 15.0),
            &meta,
            9.5,
            450,
            theme.text_muted,
            TextAlign::Center,
        );

        // Hover-only quiet corner actions
        if is_hov {
            let b_bg = Rgba::rgba8(0, 0, 0, 0.42);
            let b_hov = Rgba::rgba8(255, 255, 255, 0.22);
            p.icon_button(
                RectF::new(tile.x + 5.0, tile.y + 5.0, 20.0, 20.0),
                10.0,
                b_bg,
                b_hov,
                None,
                Action::ShelfSendToAi(idx),
                |p, br, _| p.fluent_icon(br, icons::SPARKLE, 9.5, white),
            );
            p.icon_button(
                RectF::new(tile.x + tile.w - 48.0, tile.y + 5.0, 20.0, 20.0),
                10.0,
                b_bg,
                b_hov,
                None,
                Action::ShelfOpenFolder(idx),
                |p, br, _| p.fluent_icon(br, icons::OPEN_EXT, 9.5, white),
            );
            p.icon_button(
                RectF::new(tile.x + tile.w - 25.0, tile.y + 5.0, 20.0, 20.0),
                10.0,
                b_bg,
                Rgba::rgba8(244, 63, 94, 0.72),
                None,
                Action::ShelfRemove(idx),
                |p, br, _| p.fluent_icon(br, icons::CLOSE, 8.5, white),
            );
        }
    }
    p.pop_clip();
    total_w
}
