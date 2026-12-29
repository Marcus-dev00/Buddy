//! 7-Day Memory tab: SQLite FTS5 search, type filters, lazy WIC thumbnails,
//! region snip trigger, and inline Copy / OCR / Pin / Ask AI / Star / Delete actions.

use std::collections::HashMap;

use crate::config::{Config, Rgba, Theme};
use crate::i18n;
use crate::memory::{now_ms, BgraImage, MemoryFilter, MemoryItem};
use crate::presence::RectF;
use crate::ui::{Action, Painter, TextAlign, TextField};

fn format_relative_time(ts_ms: i64, lang: crate::config::Lang) -> String {
    let s = i18n::strings(lang);
    let diff_s = (now_ms().saturating_sub(ts_ms) / 1000).max(0);
    if diff_s < 60 {
        s.memory_just_now.to_string()
    } else if diff_s < 3600 {
        format!("{}{}", diff_s / 60, s.memory_mins_ago)
    } else if diff_s < 86_400 {
        format!("{}{}", diff_s / 3600, s.memory_hours_ago)
    } else {
        format!("{}{}", diff_s / 86_400, s.memory_days_ago)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_memory_panel(
    p: &mut Painter,
    area: RectF,
    cfg: &Config,
    theme: &Theme,
    search_field: &TextField,
    caret_visible: bool,
    filter: MemoryFilter,
    items: &[MemoryItem],
    thumbs: &HashMap<i64, BgraImage>,
    scroll_y: f32,
) -> f32 {
    let s = i18n::strings(cfg.language);

    // Top row: search input + Snip button
    let snip_w = 62.0;
    let search_r = RectF::new(area.x, area.y, area.w - snip_w - 8.0, 28.0);
    p.fill_round_rect(search_r, 14.0, theme.card);
    p.stroke_round_rect(
        search_r,
        14.0,
        1.0,
        if search_field.focused {
            theme.accent.with_alpha(0.65)
        } else {
            theme.border
        },
    );
    p.text(
        RectF::new(search_r.x + 8.0, search_r.y, 18.0, search_r.h),
        "⌕",
        13.0,
        500,
        theme.accent,
        TextAlign::Center,
    );
    let tx = search_r.x + 28.0;
    let tw = search_r.w - if search_field.text.is_empty() { 38.0 } else { 56.0 };
    if search_field.text.is_empty() {
        p.text(
            RectF::new(tx, search_r.y, tw, search_r.h),
            s.memory_search_placeholder,
            11.0,
            450,
            theme.text_muted,
            TextAlign::Left,
        );
        if search_field.focused && caret_visible {
            p.text_cursor(tx, search_r.y + 7.0, 14.0, theme.accent);
        }
    } else {
        p.push_clip(RectF::new(tx, search_r.y, tw, search_r.h));
        p.text(
            RectF::new(tx, search_r.y, tw, search_r.h),
            &search_field.text,
            11.5,
            500,
            theme.text_primary,
            TextAlign::Left,
        );
        if search_field.focused && caret_visible {
            let cw = p.measure_text_width(search_field.before_cursor(), 11.5, 500);
            p.text_cursor(tx + cw, search_r.y + 7.0, 14.0, theme.accent);
        }
        p.pop_clip();
        let clr_r = RectF::new(search_r.x + search_r.w - 24.0, search_r.y + 4.0, 20.0, 20.0);
        p.pill_button(
            clr_r,
            "×",
            Rgba::rgba8(255, 255, 255, 0.08),
            theme.text_secondary,
            None,
            Action::ClearMemorySearch,
        );
    }
    p.hit(
        RectF::new(
            search_r.x,
            search_r.y,
            search_r.w - if search_field.text.is_empty() { 0.0 } else { 26.0 },
            search_r.h,
        ),
        Action::FocusMemorySearch,
    );

    let snip_r = RectF::new(area.x + area.w - snip_w, area.y, snip_w, 28.0);
    p.pill_button(
        snip_r,
        s.memory_snip_btn,
        theme.accent_soft,
        theme.accent,
        Some(theme.accent.with_alpha(0.5)),
        Action::StartRegionSnip,
    );

    // Filter pills row
    let fy = area.y + 34.0;
    let filters = [
        (MemoryFilter::All, s.memory_filter_all),
        (MemoryFilter::Text, s.memory_filter_text),
        (MemoryFilter::Image, s.memory_filter_image),
        (MemoryFilter::Starred, s.memory_filter_star),
    ];
    let mut fx = area.x;
    for (f, label) in filters {
        let active = f == filter;
        let pw = (p.measure_text_width(label, 10.5, 550) + 22.0).max(48.0);
        let pr = RectF::new(fx, fy, pw, 20.0);
        p.pill_button(
            pr,
            label,
            if active { theme.accent_soft } else { theme.card },
            if active {
                theme.accent
            } else {
                theme.text_secondary
            },
            if active {
                Some(theme.accent.with_alpha(0.45))
            } else {
                Some(theme.border)
            },
            Action::SetMemoryFilter(f.code()),
        );
        fx += pw + 6.0;
    }

    p.text(
        RectF::new(area.x + area.w - 130.0, fy, 130.0, 20.0),
        &format!("{} · {}", s.memory_milestone, items.len()),
        10.0,
        450,
        theme.text_muted,
        TextAlign::Right,
    );

    // List viewport
    let list_r = RectF::new(area.x, fy + 26.0, area.w, (area.h - 62.0).max(40.0));
    if items.is_empty() {
        p.fill_round_rect(list_r, 14.0, theme.card);
        p.stroke_round_rect(list_r, 14.0, 1.0, theme.border);
        let msg = if search_field.text.trim().is_empty() {
            s.memory_empty_hint
        } else {
            s.memory_empty
        };
        p.text_wrap(
            RectF::new(list_r.x + 24.0, list_r.y + list_r.h * 0.34, list_r.w - 48.0, 60.0),
            msg,
            12.0,
            450,
            theme.text_secondary,
            TextAlign::Center,
        );
        return 0.0;
    }

    p.push_clip(list_r);
    let row_h = 54.0;
    let gap = 6.0;
    let mut y = list_r.y - scroll_y;

    for item in items.iter().take(50) {
        let rr = RectF::new(list_r.x, y, list_r.w, row_h);
        if rr.y + rr.h >= list_r.y && rr.y <= list_r.y + list_r.h {
            let is_img = item.kind == "screenshot" || item.kind == "clipboard_image";
            p.fill_round_rect(rr, 12.0, theme.card);
            p.stroke_round_rect(rr, 12.0, 1.0, theme.border);

            let mut text_x = rr.x + 12.0;
            if is_img {
                let thumb_box = RectF::new(rr.x + 8.0, rr.y + 7.0, 60.0, 40.0);
                p.fill_round_rect(thumb_box, 7.0, Rgba::rgba8(0, 0, 0, 0.35));
                if let Some(timg) = thumbs.get(&item.id) {
                    p.draw_bgra_bitmap(thumb_box, timg.width, timg.height, &timg.pixels);
                } else {
                    p.text(thumb_box, "🖼", 16.0, 450, theme.text_muted, TextAlign::Center);
                }
                text_x = thumb_box.x + thumb_box.w + 10.0;
            }

            let right_w = if is_img { 196.0 } else { 132.0 };
            let text_w = (rr.x + rr.w - right_w - text_x).max(60.0);
            let snippet = item
                .content_text
                .as_deref()
                .unwrap_or("")
                .replace('\n', " ");
            let display: String = snippet.chars().take(68).collect();
            p.text(
                RectF::new(text_x, rr.y + 7.0, text_w, 22.0),
                if display.is_empty() {
                    if is_img { "Image" } else { "(empty)" }
                } else {
                    &display
                },
                11.5,
                550,
                theme.text_primary,
                TextAlign::Left,
            );
            let meta = format!(
                "{} · {}",
                item.app_name,
                format_relative_time(item.updated_at, cfg.language)
            );
            p.text(
                RectF::new(text_x, rr.y + 29.0, text_w, 17.0),
                &meta,
                10.0,
                450,
                theme.text_muted,
                TextAlign::Left,
            );

            // Inline action buttons (right-aligned)
            let mut bx = rr.x + rr.w - 8.0;
            let del_r = RectF::new(bx - 22.0, rr.y + 16.0, 22.0, 22.0);
            p.pill_button(
                del_r,
                "×",
                Rgba::rgba8(255, 255, 255, 0.06),
                theme.text_muted,
                None,
                Action::MemoryDelete(item.id),
            );
            bx = del_r.x - 4.0;

            let star_r = RectF::new(bx - 24.0, rr.y + 16.0, 24.0, 22.0);
            p.pill_button(
                star_r,
                if item.is_starred { "★" } else { "☆" },
                if item.is_starred {
                    Rgba::rgba8(251, 191, 36, 0.22)
                } else {
                    Rgba::rgba8(255, 255, 255, 0.06)
                },
                if item.is_starred {
                    Rgba::rgba8(251, 191, 36, 0.96)
                } else {
                    theme.text_muted
                },
                None,
                Action::MemoryToggleStar(item.id),
            );
            bx = star_r.x - 4.0;

            let ai_r = RectF::new(bx - 28.0, rr.y + 16.0, 28.0, 22.0);
            p.pill_button(
                ai_r,
                s.memory_ai,
                theme.accent_soft,
                theme.accent,
                None,
                Action::MemoryAskAi(item.id),
            );
            bx = ai_r.x - 4.0;

            if is_img {
                let pin_r = RectF::new(bx - 34.0, rr.y + 16.0, 34.0, 22.0);
                p.pill_button(
                    pin_r,
                    s.memory_pin,
                    Rgba::rgba8(255, 255, 255, 0.08),
                    theme.text_primary,
                    None,
                    Action::MemoryPin(item.id),
                );
                bx = pin_r.x - 4.0;

                let ocr_r = RectF::new(bx - 34.0, rr.y + 16.0, 34.0, 22.0);
                p.pill_button(
                    ocr_r,
                    s.memory_ocr,
                    Rgba::rgba8(255, 255, 255, 0.08),
                    theme.text_primary,
                    None,
                    Action::MemoryOcr(item.id),
                );
                bx = ocr_r.x - 4.0;
            }

            let copy_r = RectF::new(bx - 38.0, rr.y + 16.0, 38.0, 22.0);
            p.pill_button(
                copy_r,
                s.memory_copy,
                Rgba::rgba8(255, 255, 255, 0.09),
                theme.text_primary,
                None,
                Action::MemoryCopy(item.id),
            );
        }
        y += row_h + gap;
    }

    p.pop_clip();
    (items.len().min(50) as f32) * (row_h + gap)
}
