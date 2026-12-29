//! 7-Day Memory tab: SQLite FTS5 search with vector icons, rounded WIC thumbnails,
//! region snip trigger, and clean hover-highlighted icon action buttons.

use std::collections::HashMap;

use crate::config::{Config, Rgba, Theme};
use crate::i18n;
use crate::memory::{now_ms, BgraImage, MemoryFilter, MemoryItem};
use crate::presence::RectF;
use crate::ui::{icons, Action, Painter, TextAlign, TextField};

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

    // Top search bar + Snip pill
    let snip_w = 78.0;
    let search_r = RectF::new(area.x, area.y, area.w - snip_w - 8.0, 32.0);
    p.fill_round_rect(search_r, 16.0, theme.card);
    p.stroke_round_rect(
        search_r,
        16.0,
        1.0,
        if search_field.focused {
            theme.accent.with_alpha(0.65)
        } else {
            theme.border
        },
    );
    icons::search_glass(p, search_r.x + 17.0, search_r.y + 16.0, 14.0, theme.accent);

    let tx = search_r.x + 32.0;
    let tw = search_r.w - if search_field.text.is_empty() { 44.0 } else { 64.0 };
    if search_field.text.is_empty() {
        p.text(
            RectF::new(tx, search_r.y, tw, search_r.h),
            s.memory_search_placeholder,
            11.5,
            450,
            theme.text_muted,
            TextAlign::Left,
        );
        if search_field.focused && caret_visible {
            p.text_cursor(tx, search_r.y + 8.5, 15.0, theme.accent);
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
            p.text_cursor(tx + cw, search_r.y + 8.5, 15.0, theme.accent);
        }
        p.pop_clip();
        let clr_r = RectF::new(search_r.x + search_r.w - 27.0, search_r.y + 5.0, 22.0, 22.0);
        p.icon_button(
            clr_r,
            11.0,
            Rgba::rgba8(255, 255, 255, 0.08),
            Rgba::rgba8(255, 255, 255, 0.16),
            None,
            Action::ClearMemorySearch,
            |p, br, _| icons::close_x(p, br.x + 11.0, br.y + 11.0, 10.0, theme.text_secondary),
        );
    }
    p.hit(
        RectF::new(
            search_r.x,
            search_r.y,
            search_r.w - if search_field.text.is_empty() { 0.0 } else { 30.0 },
            search_r.h,
        ),
        Action::FocusMemorySearch,
    );

    let snip_r = RectF::new(area.x + area.w - snip_w, area.y, snip_w, 32.0);
    p.icon_button(
        snip_r,
        16.0,
        theme.accent_soft,
        theme.accent_soft.with_alpha(0.32),
        Some(theme.accent.with_alpha(0.45)),
        Action::StartRegionSnip,
        |p, br, _| {
            icons::scissors(p, br.x + 18.0, br.y + 16.0, 13.0, theme.accent);
            p.text(
                RectF::new(br.x + 28.0, br.y, br.w - 36.0, br.h),
                s.memory_snip_btn,
                11.5,
                600,
                theme.accent,
                TextAlign::Center,
            );
        },
    );

    // Filter chips row
    let fy = area.y + 40.0;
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
        let pr = RectF::new(fx, fy, pw, 22.0);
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
        RectF::new(area.x + area.w - 130.0, fy, 130.0, 22.0),
        &format!("{} · {}", s.memory_milestone, items.len()),
        10.5,
        450,
        theme.text_muted,
        TextAlign::Right,
    );

    // List viewport
    let list_r = RectF::new(area.x, fy + 28.0, area.w, (area.h - 68.0).max(40.0));
    if items.is_empty() {
        p.fill_round_rect(list_r, 16.0, theme.card);
        p.stroke_round_rect(list_r, 16.0, 1.0, theme.border);
        let msg = if search_field.text.trim().is_empty() {
            s.memory_empty_hint
        } else {
            s.memory_empty
        };
        p.text_wrap(
            RectF::new(list_r.x + 28.0, list_r.y + list_r.h * 0.34, list_r.w - 56.0, 60.0),
            msg,
            12.0,
            450,
            theme.text_secondary,
            TextAlign::Center,
        );
        return 0.0;
    }

    p.push_clip(list_r);
    let row_h = 58.0;
    let gap = 7.0;
    let mut y = list_r.y - scroll_y;

    for item in items.iter().take(50) {
        let rr = RectF::new(list_r.x, y, list_r.w, row_h);
        if rr.y + rr.h >= list_r.y && rr.y <= list_r.y + list_r.h {
            let is_img = item.kind == "screenshot" || item.kind == "clipboard_image";
            p.fill_round_rect(rr, 13.0, theme.card);
            p.stroke_round_rect(rr, 13.0, 1.0, theme.border);

            let mut text_x = rr.x + 14.0;
            if is_img {
                let thumb_box = RectF::new(rr.x + 9.0, rr.y + 8.0, 62.0, 42.0);
                if let Some(timg) = thumbs.get(&item.id) {
                    p.draw_rounded_bgra_bitmap(
                        thumb_box,
                        8.0,
                        timg.width,
                        timg.height,
                        &timg.pixels,
                    );
                    p.stroke_round_rect(thumb_box, 8.0, 1.0, Rgba::rgba8(255, 255, 255, 0.14));
                } else {
                    p.fill_round_rect(thumb_box, 8.0, Rgba::rgba8(255, 255, 255, 0.07));
                    icons::image_frame(
                        p,
                        thumb_box.x + 31.0,
                        thumb_box.y + 21.0,
                        16.0,
                        theme.text_muted,
                    );
                }
                text_x = thumb_box.x + thumb_box.w + 12.0;
            }

            let btn_sz = 26.0;
            let btn_gap = 4.0;
            let btn_count = if is_img { 6.0 } else { 4.0 };
            let right_w = btn_count * (btn_sz + btn_gap) + 12.0;
            let text_w = (rr.x + rr.w - right_w - text_x).max(60.0);

            let snippet = item
                .content_text
                .as_deref()
                .unwrap_or("")
                .replace('\n', " ");
            let display: String = snippet.chars().take(68).collect();
            p.text(
                RectF::new(text_x, rr.y + 9.0, text_w, 22.0),
                if display.is_empty() {
                    if is_img { "Image" } else { "(empty)" }
                } else {
                    &display
                },
                12.0,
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
                RectF::new(text_x, rr.y + 31.0, text_w, 17.0),
                &meta,
                10.5,
                450,
                theme.text_muted,
                TextAlign::Left,
            );

            // Clean 26×26 vector icon action buttons
            let by = rr.y + (rr.h - btn_sz) * 0.5;
            let mut bx = rr.x + rr.w - 10.0;
            let subtle_bg = Rgba::rgba8(255, 255, 255, 0.05);
            let hover_bg = Rgba::rgba8(255, 255, 255, 0.14);

            let del_r = RectF::new(bx - btn_sz, by, btn_sz, btn_sz);
            p.icon_button(
                del_r,
                8.0,
                subtle_bg,
                Rgba::rgba8(244, 63, 94, 0.24),
                None,
                Action::MemoryDelete(item.id),
                |p, br, hov| {
                    icons::trash(
                        p,
                        br.x + 13.0,
                        br.y + 13.0,
                        13.0,
                        if hov {
                            Rgba::rgba8(254, 205, 211, 1.0)
                        } else {
                            theme.text_muted
                        },
                    );
                },
            );
            bx = del_r.x - btn_gap;

            let star_r = RectF::new(bx - btn_sz, by, btn_sz, btn_sz);
            let starred = item.is_starred;
            p.icon_button(
                star_r,
                8.0,
                if starred {
                    Rgba::rgba8(251, 191, 36, 0.18)
                } else {
                    subtle_bg
                },
                hover_bg,
                None,
                Action::MemoryToggleStar(item.id),
                |p, br, _| {
                    icons::star(
                        p,
                        br.x + 13.0,
                        br.y + 13.0,
                        13.0,
                        starred,
                        if starred {
                            Rgba::rgba8(251, 191, 36, 0.96)
                        } else {
                            theme.text_muted
                        },
                    );
                },
            );
            bx = star_r.x - btn_gap;

            let ai_r = RectF::new(bx - btn_sz, by, btn_sz, btn_sz);
            p.icon_button(
                ai_r,
                8.0,
                theme.accent_soft.with_alpha(0.16),
                theme.accent_soft.with_alpha(0.30),
                None,
                Action::MemoryAskAi(item.id),
                |p, br, _| icons::sparkle_ai(p, br.x + 13.0, br.y + 13.0, 12.5, theme.accent),
            );
            bx = ai_r.x - btn_gap;

            if is_img {
                let pin_r = RectF::new(bx - btn_sz, by, btn_sz, btn_sz);
                p.icon_button(
                    pin_r,
                    8.0,
                    subtle_bg,
                    hover_bg,
                    None,
                    Action::MemoryPin(item.id),
                    |p, br, hov| {
                        icons::pin_tack(
                            p,
                            br.x + 13.0,
                            br.y + 13.0,
                            13.0,
                            if hov { theme.text_primary } else { theme.text_secondary },
                        );
                    },
                );
                bx = pin_r.x - btn_gap;

                let ocr_r = RectF::new(bx - btn_sz, by, btn_sz, btn_sz);
                p.icon_button(
                    ocr_r,
                    8.0,
                    subtle_bg,
                    hover_bg,
                    None,
                    Action::MemoryOcr(item.id),
                    |p, br, hov| {
                        icons::ocr_scan(
                            p,
                            br.x + 13.0,
                            br.y + 13.0,
                            13.0,
                            if hov { theme.text_primary } else { theme.text_secondary },
                        );
                    },
                );
                bx = ocr_r.x - btn_gap;
            }

            let copy_r = RectF::new(bx - btn_sz, by, btn_sz, btn_sz);
            p.icon_button(
                copy_r,
                8.0,
                subtle_bg,
                hover_bg,
                None,
                Action::MemoryCopy(item.id),
                |p, br, hov| {
                    icons::copy(
                        p,
                        br.x + 13.0,
                        br.y + 13.0,
                        13.0,
                        if hov { theme.text_primary } else { theme.text_secondary },
                    );
                },
            );
        }
        y += row_h + gap;
    }

    p.pop_clip();
    (items.len().min(50) as f32) * (row_h + gap)
}
