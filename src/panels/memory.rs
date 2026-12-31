//! 7-Day Memory tab (`532×382`): Ultra-calm borderless list with native Fluent icons.
//! Action icons reveal ONLY when hovering a row (starred items keep a subtle gold star).
//! Clicking an image opens it in QuickLook; clicking a text row expands/collapses full text.

use std::collections::HashMap;

use crate::config::{Config, Lang, Rgba, Theme};
use crate::i18n;
use crate::memory::{now_ms, BgraImage, MemoryFilter, MemoryItem};
use crate::presence::RectF;
use crate::ui::{icons, Action, Painter, TextAlign, TextField};

/// Shared relative chip slot geometry `(track_w, [(filter, rel_x, chip_w); 4])`
/// so D2D text and GPU `sub_pill_visual` stay pixel-locked across ZH & EN.
pub fn memory_filter_slots(lang: Lang) -> (f32, [(MemoryFilter, f32, f32); 4]) {
    match lang {
        Lang::Zh => (
            210.0,
            [
                (MemoryFilter::All, 2.0, 50.0),
                (MemoryFilter::Text, 54.0, 50.0),
                (MemoryFilter::Image, 106.0, 50.0),
                (MemoryFilter::Starred, 158.0, 50.0),
            ],
        ),
        Lang::En => (
            226.0,
            [
                (MemoryFilter::All, 2.0, 44.0),
                (MemoryFilter::Text, 48.0, 48.0),
                (MemoryFilter::Image, 98.0, 60.0),
                (MemoryFilter::Starred, 160.0, 64.0),
            ],
        ),
    }
}

pub(crate) fn collapse_single_line_preview(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn normalize_multiline(raw: &str) -> String {
    raw.replace("\r\n", "\n").replace('\r', "\n")
}

fn intersect_rect(a: RectF, b: RectF) -> Option<RectF> {
    let left = a.x.max(b.x);
    let top = a.y.max(b.y);
    let right = (a.x + a.w).min(b.x + b.w);
    let bottom = (a.y + a.h).min(b.y + b.h);
    let w = right - left;
    let h = bottom - top;
    if w > 0.5 && h > 0.5 {
        Some(RectF::new(left, top, w, h))
    } else {
        None
    }
}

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
    hovered_row_id: Option<i64>,
    expanded_memory_id: Option<i64>,
    list_reveal: f32,
    list_reveal_dir: f32,
    expand_t: f32,
    out_row_rects: &mut Vec<(i64, RectF)>,
) -> f32 {
    let s = i18n::strings(cfg.language);
    let white = Rgba::rgba8(245, 245, 247, 0.96);
    let transparent = Rgba::rgba8(0, 0, 0, 0.0);
    let ghost_hov = Rgba::rgba8(255, 255, 255, 0.12);

    // Search bar + compact Snip button
    let snip_w = 72.0;
    let search_r = RectF::new(area.x, area.y + 2.0, area.w - snip_w - 8.0, 30.0);
    p.fill_round_rect(search_r, 15.0, theme.surface_elevated);
    if search_field.focused {
        p.stroke_round_rect(search_r, 15.0, 1.0, Rgba::rgba8(255, 255, 255, 0.32));
    } else {
        p.stroke_round_rect(search_r, 15.0, 1.0, theme.border);
    }
    p.fluent_icon(
        RectF::new(search_r.x + 8.0, search_r.y, 24.0, search_r.h),
        icons::SEARCH,
        12.5,
        theme.text_muted,
    );

    let tx = search_r.x + 34.0;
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
            p.text_cursor(tx, search_r.y + 7.5, 15.0, white);
        }
    } else {
        p.push_clip(RectF::new(tx, search_r.y, tw, search_r.h));
        p.text(
            RectF::new(tx, search_r.y, tw, search_r.h),
            &search_field.text,
            11.5,
            500,
            white,
            TextAlign::Left,
        );
        if search_field.focused && caret_visible {
            let cw = p.measure_text_width(search_field.before_cursor(), 11.5, 500);
            p.text_cursor(tx + cw, search_r.y + 7.5, 15.0, white);
        }
        p.pop_clip();
        let clr_r = RectF::new(search_r.x + search_r.w - 25.0, search_r.y + 4.0, 22.0, 22.0);
        p.icon_button(clr_r, 11.0, transparent, ghost_hov, None, Action::ClearMemorySearch, |p, br, _| {
            p.fluent_icon(br, icons::CLOSE, 10.0, theme.text_secondary);
        });
    }
    p.hit(
        RectF::new(
            search_r.x,
            search_r.y,
            search_r.w - if search_field.text.is_empty() { 0.0 } else { 28.0 },
            search_r.h,
        ),
        Action::FocusMemorySearch,
    );

    let snip_r = RectF::new(area.x + area.w - snip_w, area.y + 2.0, snip_w, 30.0);
    p.icon_button(
        snip_r,
        15.0,
        theme.surface_elevated,
        Rgba::rgba8(255, 255, 255, 0.16),
        Some(theme.border),
        Action::StartRegionSnip,
        |p, br, _| {
            p.fluent_icon(RectF::new(br.x + 8.0, br.y, 18.0, br.h), icons::SNIP, 12.0, white);
            p.text(
                RectF::new(br.x + 26.0, br.y, br.w - 32.0, br.h),
                s.memory_snip_btn,
                11.0,
                550,
                white,
                TextAlign::Center,
            );
        },
    );

    // Bordered segmented filter bar — active pill glides at 180Hz on GPU `sub_pill_visual`!
    let fy = area.y + 38.0;
    let (seg_w, slots) = memory_filter_slots(cfg.language);
    let seg = RectF::new(area.x, fy, seg_w, 26.0);
    p.stroke_round_rect(seg, 13.0, 1.0, theme.border);
    for (f, rx, rw) in slots {
        let label = match f {
            MemoryFilter::All => s.memory_filter_all,
            MemoryFilter::Text => s.memory_filter_text,
            MemoryFilter::Image => s.memory_filter_image,
            MemoryFilter::Starred => s.memory_filter_star,
        };
        let pr = RectF::new(seg.x + rx, seg.y + 2.0, rw, 22.0);
        let active = f == filter;
        let act = Action::SetMemoryFilter(f.code());
        let hov = p.is_hovered(act);
        p.text(
            pr,
            label,
            11.0,
            if active { 600 } else { 500 },
            if active {
                white
            } else if hov {
                theme.text_secondary
            } else {
                theme.text_muted
            },
            TextAlign::Center,
        );
        p.hit(pr, act);
    }

    p.text(
        RectF::new(area.x + area.w - 88.0, fy + 2.0, 80.0, 22.0),
        &format!("{}", items.len()),
        10.5,
        500,
        theme.text_muted,
        TextAlign::Right,
    );

    // Borderless list viewport with directional slide-fade reveal on filter switch
    let list_r = RectF::new(area.x, fy + 30.0, (area.w - 8.0).max(120.0), (area.h - 68.0).max(40.0));
    let rev = list_reveal.clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - rev).powi(3);
    let x_shift = if rev < 0.999 {
        (1.0 - ease) * 14.0 * list_reveal_dir
    } else {
        0.0
    };
    let reveal_alpha = if rev < 0.999 {
        0.15 + 0.85 * ease
    } else {
        1.0
    };

    if items.is_empty() {
        let msg = if search_field.text.trim().is_empty() {
            s.memory_empty_hint
        } else {
            s.memory_empty
        };
        p.push_clip(list_r);
        p.set_alpha(reveal_alpha);
        p.text_wrap(
            RectF::new(
                list_r.x + 28.0 + x_shift,
                list_r.y + list_r.h * 0.36,
                list_r.w - 56.0,
                60.0,
            ),
            msg,
            12.0,
            450,
            theme.text_muted,
            TextAlign::Center,
        );
        p.set_alpha(1.0);
        p.pop_clip();
        return 0.0;
    }

    p.push_clip(list_r);
    p.set_alpha(reveal_alpha);
    let gap = 4.0;
    let row_x = list_r.x + x_shift;
    let mut y = list_r.y - scroll_y;
    let mut total_h = 0.0f32;

    for item in items.iter().take(50) {
        let is_img = item.kind == "screenshot" || item.kind == "clipboard_image";
        let is_expanded = !is_img && expanded_memory_id == Some(item.id) && expand_t > 0.01;
        let is_hov = hovered_row_id == Some(item.id);

        if is_expanded {
            let k = expand_t.clamp(0.0, 1.0);
            let full_text = normalize_multiline(item.content_text.as_deref().unwrap_or(""));
            let text_x = row_x + 12.0;
            let text_w = (list_r.w - 24.0).max(60.0);
            let measured_h = p.measure_wrapped_text_height(&full_text, text_w, 12.0, 450);
            let body_h = measured_h.clamp(22.0, 168.0);
            let full_row_h = (body_h + 44.0).max(68.0);
            let row_h = 54.0 + (full_row_h - 54.0) * k;
            let rr = RectF::new(row_x, y, list_r.w, row_h);

            if let Some(vis) = intersect_rect(rr, list_r) {
                out_row_rects.push((item.id, vis));
                p.fill_round_rect(rr, 12.0, Rgba::rgba8(255, 255, 255, 0.08 * k));
                p.stroke_round_rect(rr, 12.0, 1.0, Rgba::rgba8(255, 255, 255, 0.12 * k));
                // Register row click hit BEFORE footer action buttons so buttons take priority.
                p.hit(vis, Action::MemoryOpen(item.id));

                p.push_clip(rr);
                let body_r = RectF::new(text_x, rr.y + 10.0, text_w, body_h);
                p.push_clip(body_r);
                p.text_wrap_top(
                    body_r,
                    if full_text.is_empty() {
                        "(empty)"
                    } else {
                        &full_text
                    },
                    12.0,
                    450,
                    white,
                    TextAlign::Left,
                );
                p.pop_clip();

                let footer_y = rr.y + rr.h - 28.0;
                let meta = format!(
                    "{} · {}",
                    item.app_name,
                    format_relative_time(item.updated_at, cfg.language)
                );
                if k > 0.35 {
                    p.text(
                        RectF::new(text_x, footer_y + 4.0, (rr.w - 180.0).max(60.0), 16.0),
                        &meta,
                        10.5,
                        450,
                        theme.text_muted,
                        TextAlign::Left,
                    );
                }

                // Compact action bar at bottom right of expanded card
                if k > 0.35
                    && footer_y >= list_r.y - 4.0
                    && footer_y + 24.0 <= list_r.y + list_r.h + 4.0
                {
                    let bsz = 24.0;
                    let mut bx = rr.x + rr.w - 8.0;

                    let del_r = RectF::new(bx - bsz, footer_y, bsz, bsz);
                    p.icon_button(
                        del_r,
                        7.0,
                        transparent,
                        Rgba::rgba8(244, 63, 94, 0.24),
                        None,
                        Action::MemoryDelete(item.id),
                        |p, br, hov| {
                            p.fluent_icon(
                                br,
                                icons::TRASH,
                                11.5,
                                if hov {
                                    Rgba::rgba8(254, 205, 211, 1.0)
                                } else {
                                    theme.text_secondary
                                },
                            );
                        },
                    );
                    bx = del_r.x - 2.0;

                    let starred = item.is_starred;
                    let star_r = RectF::new(bx - bsz, footer_y, bsz, bsz);
                    p.icon_button(
                        star_r,
                        7.0,
                        transparent,
                        ghost_hov,
                        None,
                        Action::MemoryToggleStar(item.id),
                        |p, br, _| {
                            p.fluent_icon(
                                br,
                                if starred {
                                    icons::STAR_SOLID
                                } else {
                                    icons::STAR_OUTLINE
                                },
                                11.5,
                                if starred {
                                    Rgba::rgba8(251, 191, 36, 0.96)
                                } else {
                                    theme.text_secondary
                                },
                            );
                        },
                    );
                    bx = star_r.x - 2.0;

                    let ai_r = RectF::new(bx - bsz, footer_y, bsz, bsz);
                    p.icon_button(
                        ai_r,
                        7.0,
                        transparent,
                        ghost_hov,
                        None,
                        Action::MemoryAskAi(item.id),
                        |p, br, _| {
                            p.fluent_icon(br, icons::SPARKLE, 11.5, white);
                        },
                    );
                    bx = ai_r.x - 2.0;

                    let open_r = RectF::new(bx - bsz, footer_y, bsz, bsz);
                    p.icon_button(
                        open_r,
                        7.0,
                        transparent,
                        ghost_hov,
                        None,
                        Action::MemoryOpenQuickLook(item.id),
                        |p, br, _| {
                            p.fluent_icon(br, icons::OPEN_EXT, 11.5, theme.text_secondary);
                        },
                    );
                    bx = open_r.x - 2.0;

                    let copy_r = RectF::new(bx - bsz, footer_y, bsz, bsz);
                    p.icon_button(
                        copy_r,
                        7.0,
                        transparent,
                        ghost_hov,
                        None,
                        Action::MemoryCopy(item.id),
                        |p, br, _| {
                            p.fluent_icon(br, icons::COPY, 11.5, white);
                        },
                    );
                }
                p.pop_clip();
            }

            y += row_h + gap;
            total_h += row_h + gap;
        } else {
            let row_h = 54.0;
            let rr = RectF::new(row_x, y, list_r.w, row_h);
            if let Some(vis) = intersect_rect(rr, list_r) {
                out_row_rects.push((item.id, vis));

                if is_hov {
                    p.fill_round_rect(rr, 12.0, Rgba::rgba8(255, 255, 255, 0.065));
                }
                // Register clipped row click hit BEFORE hover action buttons so buttons take priority.
                p.hit(vis, Action::MemoryOpen(item.id));

                let mut text_x = rr.x + 12.0;
                if is_img {
                    let thumb_box = RectF::new(rr.x + 8.0, rr.y + 7.0, 58.0, 40.0);
                    if let Some(timg) = thumbs.get(&item.id) {
                        p.draw_rounded_bgra_bitmap(
                            thumb_box,
                            7.0,
                            timg.width,
                            timg.height,
                            &timg.pixels,
                        );
                    } else {
                        p.fill_round_rect(thumb_box, 7.0, Rgba::rgba8(255, 255, 255, 0.07));
                        p.fluent_icon(thumb_box, icons::IMAGE, 14.0, theme.text_muted);
                    }
                    text_x = thumb_box.x + thumb_box.w + 12.0;
                }

                let right_w = if is_hov {
                    if is_img { 172.0 } else { 116.0 }
                } else if item.is_starred {
                    32.0
                } else {
                    12.0
                };
                let text_w = (rr.x + rr.w - right_w - text_x).max(60.0);

                let snippet = collapse_single_line_preview(item.content_text.as_deref().unwrap_or(""));
                let display: String = snippet.chars().take(220).collect();
                p.text(
                    RectF::new(text_x, rr.y + 8.0, text_w, 20.0),
                    if display.is_empty() {
                        if is_img { "Image" } else { "(empty)" }
                    } else {
                        &display
                    },
                    12.0,
                    500,
                    white,
                    TextAlign::Left,
                );
                let meta = format!(
                    "{} · {}",
                    item.app_name,
                    format_relative_time(item.updated_at, cfg.language)
                );
                p.text(
                    RectF::new(text_x, rr.y + 28.0, text_w, 16.0),
                    &meta,
                    10.5,
                    450,
                    theme.text_muted,
                    TextAlign::Left,
                );

                let by = rr.y + (rr.h - 26.0) * 0.5;
                if is_hov && vis.h >= 24.0 {
                    let mut bx = rr.x + rr.w - 8.0;
                    let bsz = 26.0;

                    let del_r = RectF::new(bx - bsz, by, bsz, bsz);
                    p.icon_button(
                        del_r,
                        8.0,
                        transparent,
                        Rgba::rgba8(244, 63, 94, 0.24),
                        None,
                        Action::MemoryDelete(item.id),
                        |p, br, hov| {
                            p.fluent_icon(
                                br,
                                icons::TRASH,
                                12.0,
                                if hov {
                                    Rgba::rgba8(254, 205, 211, 1.0)
                                } else {
                                    theme.text_secondary
                                },
                            );
                        },
                    );
                    bx = del_r.x - 2.0;

                    let starred = item.is_starred;
                    let star_r = RectF::new(bx - bsz, by, bsz, bsz);
                    p.icon_button(
                        star_r,
                        8.0,
                        transparent,
                        ghost_hov,
                        None,
                        Action::MemoryToggleStar(item.id),
                        |p, br, _| {
                            p.fluent_icon(
                                br,
                                if starred {
                                    icons::STAR_SOLID
                                } else {
                                    icons::STAR_OUTLINE
                                },
                                12.0,
                                if starred {
                                    Rgba::rgba8(251, 191, 36, 0.96)
                                } else {
                                    theme.text_secondary
                                },
                            );
                        },
                    );
                    bx = star_r.x - 2.0;

                    let ai_r = RectF::new(bx - bsz, by, bsz, bsz);
                    p.icon_button(
                        ai_r,
                        8.0,
                        transparent,
                        ghost_hov,
                        None,
                        Action::MemoryAskAi(item.id),
                        |p, br, _| {
                            p.fluent_icon(br, icons::SPARKLE, 12.0, white);
                        },
                    );
                    bx = ai_r.x - 2.0;

                    if is_img {
                        let pin_r = RectF::new(bx - bsz, by, bsz, bsz);
                        p.icon_button(
                            pin_r,
                            8.0,
                            transparent,
                            ghost_hov,
                            None,
                            Action::MemoryPin(item.id),
                            |p, br, _| {
                                p.fluent_icon(br, icons::PIN, 12.0, theme.text_secondary);
                            },
                        );
                        bx = pin_r.x - 2.0;

                        let ocr_r = RectF::new(bx - bsz, by, bsz, bsz);
                        p.icon_button(
                            ocr_r,
                            8.0,
                            transparent,
                            ghost_hov,
                            None,
                            Action::MemoryOcr(item.id),
                            |p, br, _| {
                                p.fluent_icon(br, icons::OCR, 12.0, theme.text_secondary);
                            },
                        );
                        bx = ocr_r.x - 2.0;
                    }

                    let copy_r = RectF::new(bx - bsz, by, bsz, bsz);
                    p.icon_button(
                        copy_r,
                        8.0,
                        transparent,
                        ghost_hov,
                        None,
                        Action::MemoryCopy(item.id),
                        |p, br, _| {
                            p.fluent_icon(br, icons::COPY, 12.0, white);
                        },
                    );
                } else if item.is_starred {
                    p.fluent_icon(
                        RectF::new(rr.x + rr.w - 30.0, by, 22.0, 26.0),
                        icons::STAR_SOLID,
                        11.0,
                        Rgba::rgba8(251, 191, 36, 0.85),
                    );
                }
            }

            y += row_h + gap;
            total_h += row_h + gap;
        }
    }

    p.set_alpha(1.0);
    p.pop_clip();
    p.draw_slim_scrollbar(area.x + area.w, list_r.y, list_r.h, total_h, scroll_y);
    total_h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapse_single_line_strips_crlf_and_tabs() {
        let raw = "<en-US>\r\n• Full motion\r\tmore   spaces\n\nline2";
        assert_eq!(
            collapse_single_line_preview(raw),
            "<en-US> • Full motion more spaces line2"
        );
    }

    #[test]
    fn collapse_single_line_preserves_cjk() {
        let raw = "v5.27 更新内容：\r\n• 新增「按周信封」模式\r• 支持一键均分";
        assert_eq!(
            collapse_single_line_preview(raw),
            "v5.27 更新内容： • 新增「按周信封」模式 • 支持一键均分"
        );
    }

    #[test]
    fn normalize_multiline_converts_crlf_and_cr() {
        assert_eq!(normalize_multiline("a\r\nb\rc\nd"), "a\nb\nc\nd");
    }

    #[test]
    fn intersect_rect_clips_and_rejects_empty() {
        let a = RectF::new(0.0, 10.0, 100.0, 40.0);
        let b = RectF::new(0.0, 25.0, 100.0, 100.0);
        let inter = intersect_rect(a, b).unwrap();
        assert_eq!(inter.y, 25.0);
        assert_eq!(inter.h, 25.0);
        assert!(intersect_rect(a, RectF::new(0.0, 100.0, 100.0, 20.0)).is_none());
    }

    #[test]
    fn memory_filter_slots_fit_within_track_both_locales() {
        for lang in [Lang::Zh, Lang::En] {
            let (track_w, slots) = memory_filter_slots(lang);
            let mut prev_end = 0.0f32;
            for (_, rx, rw) in slots {
                assert!(rx >= prev_end);
                assert!(rw >= 40.0);
                assert!(rx + rw <= track_w - 2.0 + 0.001);
                prev_end = rx + rw;
            }
        }
    }
}
