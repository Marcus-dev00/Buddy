//! Dedicated Notifications tab: translucent monochrome frosted-glass stacked feed
//! matching Home/Memory/Shelf. Features high-DPI app icons (monochrome glass monogram
//! fallback), ultra-minimal 26px top utility row, non-bleeding peeking stack lips,
//! zero-jump anchored top-card expansion, and unified 3px slim scrollbar.

use chrono::{DateTime, Local, TimeZone};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::{Config, Lang, Rgba, Theme};
use crate::i18n;
use crate::memory::BgraImage;
use crate::notifications::NotificationItem;
use crate::presence::RectF;
use crate::ui::{icons, Action, Painter, TextAlign};

pub struct NotificationStack<'a> {
    pub app_key: String,
    #[cfg_attr(not(test), allow(dead_code))]
    pub app_name: &'a str,
    pub items: Vec<&'a NotificationItem>,
    pub unread_count: usize,
}

/// Groups notifications by app (preserving newest-notification order per app and across stacks).
pub fn group_notifications_by_app<'a>(
    items: &'a [NotificationItem],
    last_read_id: i64,
) -> Vec<NotificationStack<'a>> {
    let mut stacks: Vec<NotificationStack<'a>> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();
    for item in items {
        let key = item.app_name.trim().to_ascii_lowercase();
        let is_unread = item.id > last_read_id;
        if let Some(&idx) = by_key.get(&key) {
            stacks[idx].items.push(item);
            if is_unread {
                stacks[idx].unread_count += 1;
            }
        } else {
            let idx = stacks.len();
            by_key.insert(key.clone(), idx);
            stacks.push(NotificationStack {
                app_key: key,
                app_name: item.app_name.as_str(),
                items: vec![item],
                unread_count: if is_unread { 1 } else { 0 },
            });
        }
    }
    stacks
}

pub fn app_monogram(app_name: &str) -> String {
    app_name
        .trim()
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "•".to_string())
}

pub fn draw_app_avatar(
    p: &Painter,
    rect: RectF,
    radius: f32,
    app_name: &str,
    icon: Option<&BgraImage>,
    alpha: f32,
    theme: &Theme,
) {
    if let Some(img) = icon {
        let _ = alpha;
        p.draw_rounded_bgra_bitmap(rect, radius, img.width, img.height, &img.pixels);
    } else {
        p.fill_round_rect(
            rect,
            radius,
            theme
                .surface_elevated
                .with_alpha(theme.surface_elevated.a * alpha),
        );
        p.stroke_round_rect(
            rect,
            radius,
            0.9,
            theme.border.with_alpha(theme.border.a * alpha),
        );
        p.text(
            rect,
            &app_monogram(app_name),
            (rect.h * 0.44).clamp(9.5, 16.5),
            650,
            Rgba::rgba8(245, 245, 247, 0.90 * alpha),
            TextAlign::Center,
        );
    }
}

fn format_notif_time(arrival_ms: i64, lang: Lang) -> String {
    if arrival_ms <= 0 {
        return String::new();
    }
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let diff_s = ((now_ms - arrival_ms) / 1000).max(0);
    let s = i18n::strings(lang);
    if diff_s < 60 {
        return s.memory_just_now.to_string();
    }
    if diff_s < 3600 {
        let mins = diff_s / 60;
        return format!("{mins}{}", s.memory_mins_ago);
    }
    if let chrono::LocalResult::Single(dt) = Local.timestamp_millis_opt(arrival_ms) {
        let now_dt: DateTime<Local> = Local::now();
        if dt.date_naive() == now_dt.date_naive() {
            return dt.format("%H:%M").to_string();
        }
        return dt.format("%m/%d %H:%M").to_string();
    }
    String::new()
}

fn lookup_icon<'a>(
    icons: &'a HashMap<String, Option<BgraImage>>,
    app_key: &str,
) -> Option<&'a BgraImage> {
    icons.get(app_key).and_then(|o| o.as_ref())
}

const CARD_ICON_SZ: f32 = 34.0;
const CARD_PAD_X: f32 = 12.0;
const CARD_TEXT_X_OFF: f32 = CARD_PAD_X + CARD_ICON_SZ + 10.0;

fn measure_card_height(p: &Painter, item: &NotificationItem, card_w: f32) -> (f32, f32, f32) {
    let text_w = (card_w - CARD_TEXT_X_OFF - 14.0).max(120.0);
    let has_body = !item.body.trim().is_empty();
    let title_h = p
        .measure_wrapped_text_height(&item.title, text_w, 12.0, 600)
        .clamp(16.0, 34.0);
    let body_h = if has_body {
        p.measure_wrapped_text_height(&item.body, text_w, 11.0, 450)
            .clamp(15.0, 44.0)
    } else {
        0.0
    };
    let card_h = (28.0 + title_h + if has_body { body_h + 2.0 } else { 0.0 } + 10.0).max(58.0);
    (title_h, body_h, card_h)
}

#[allow(clippy::too_many_arguments)]
fn draw_single_card(
    p: &mut Painter,
    cr: RectF,
    cfg: &Config,
    theme: &Theme,
    item: &NotificationItem,
    icon: Option<&BgraImage>,
    is_hov: bool,
    is_unread: bool,
    alpha: f32,
    white: Rgba,
    title_h: f32,
    body_h: f32,
    card_click_action: Action,
    dismiss_action: Action,
    stack_badge: Option<usize>,
    stack_controls: Option<(usize, f32)>,
    out_row_rects: &mut Vec<(i64, RectF)>,
) {
    let s = i18n::strings(cfg.language);
    let has_body = !item.body.trim().is_empty();
    p.fill_round_rect(
        cr,
        14.0,
        Rgba::rgba8(255, 255, 255, if is_hov { 0.105 } else { 0.055 } * alpha),
    );
    p.stroke_round_rect(
        cr,
        14.0,
        0.9,
        if is_hov {
            Rgba::rgba8(255, 255, 255, 0.22 * alpha)
        } else {
            theme.border.with_alpha(theme.border.a * alpha)
        },
    );

    // Left 34×34 high-DPI app icon anchored nicely at center-left/top
    let icon_y = cr.y + ((cr.h - CARD_ICON_SZ) * 0.5).clamp(11.0, 16.0);
    let av_r = RectF::new(cr.x + CARD_PAD_X, icon_y, CARD_ICON_SZ, CARD_ICON_SZ);
    draw_app_avatar(p, av_r, 8.5, &item.app_name, icon, alpha, theme);

    // Right 2-line Apple typography
    let tx = cr.x + CARD_TEXT_X_OFF;
    let tw = (cr.w - CARD_TEXT_X_OFF - 14.0).max(120.0);
    let meta_y = cr.y + 9.0;
    let name_w = p.measure_text_width(&item.app_name, 10.6, 600);
    p.text(
        RectF::new(tx, meta_y, (tw - 110.0).max(60.0), 16.0),
        &item.app_name,
        10.6,
        600,
        theme.text_secondary.with_alpha(theme.text_secondary.a * alpha),
        TextAlign::Left,
    );

    let mut cursor_x = (tx + name_w + 6.0).min(cr.x + cr.w - 116.0);
    if let Some(count) = stack_badge {
        let lbl = if cfg.language == Lang::Zh {
            format!("{count} {}", s.notif_stack_count_suffix)
        } else {
            format!("{count}")
        };
        let bw = (p.measure_text_width(&lbl, 9.6, 600) + 11.0).max(20.0);
        let br = RectF::new(cursor_x, meta_y, bw, 16.0);
        p.fill_round_rect(br, 8.0, Rgba::rgba8(255, 255, 255, 0.11 * alpha));
        p.text(
            br,
            &lbl,
            9.6,
            600,
            theme.text_secondary.with_alpha(theme.text_secondary.a * alpha),
            TextAlign::Center,
        );
        cursor_x = br.x + br.w + 6.0;
    }

    if is_unread {
        p.fill_ellipse(
            cursor_x.min(cr.x + cr.w - 104.0),
            meta_y + 8.0,
            2.4,
            2.4,
            theme.accent.with_alpha(0.92 * alpha),
        );
    }

    // Register base card click first so inline pills & hover buttons win on top.
    p.hit(cr, card_click_action);
    out_row_rects.push((item.id, cr));

    if let Some((stack_idx, exp_t)) = stack_controls {
        let ctrl_a = exp_t.clamp(0.0, 1.0) * alpha;
        if ctrl_a > 0.08 {
            let clr_w = (p.measure_text_width(s.notif_stack_clear, 10.0, 550) + 16.0).max(42.0);
            let clr_r = RectF::new(cr.x + cr.w - 10.0 - clr_w, cr.y + 7.0, clr_w, 20.0);
            let clr_hov = p.is_hovered(Action::NotifDismissApp(stack_idx));
            p.fill_round_rect(
                clr_r,
                10.0,
                if clr_hov {
                    Rgba::rgba8(244, 63, 94, 0.22 * ctrl_a)
                } else {
                    Rgba::rgba8(255, 255, 255, 0.08 * ctrl_a)
                },
            );
            p.text(
                clr_r,
                s.notif_stack_clear,
                10.0,
                550,
                if clr_hov {
                    Rgba::rgba8(253, 164, 175, 0.96 * ctrl_a)
                } else {
                    theme.text_secondary.with_alpha(theme.text_secondary.a * ctrl_a)
                },
                TextAlign::Center,
            );
            p.hit(clr_r, Action::NotifDismissApp(stack_idx));

            let col_w = (p.measure_text_width(s.notif_stack_collapse, 10.0, 550) + 16.0).max(42.0);
            let col_r = RectF::new(clr_r.x - 5.0 - col_w, cr.y + 7.0, col_w, 20.0);
            let col_hov = p.is_hovered(Action::NotifToggleStack(stack_idx));
            p.fill_round_rect(
                col_r,
                10.0,
                Rgba::rgba8(255, 255, 255, if col_hov { 0.17 } else { 0.09 } * ctrl_a),
            );
            p.text(
                col_r,
                s.notif_stack_collapse,
                10.0,
                550,
                white.with_alpha(0.92 * ctrl_a),
                TextAlign::Center,
            );
            p.hit(col_r, Action::NotifToggleStack(stack_idx));
        }
    } else if is_hov {
        let dis_r = RectF::new(cr.x + cr.w - 30.0, cr.y + 7.0, 22.0, 22.0);
        let copy_r = RectF::new(dis_r.x - 24.0, cr.y + 7.0, 22.0, 22.0);
        let transparent = Rgba::rgba8(0, 0, 0, 0.0);
        let ghost_hov = Rgba::rgba8(255, 255, 255, 0.14);
        p.icon_button(
            copy_r,
            11.0,
            transparent,
            ghost_hov,
            None,
            Action::NotifCopy(item.id),
            |p, br, hov| {
                p.fluent_icon(
                    br,
                    icons::COPY,
                    10.5,
                    if hov { white } else { theme.text_secondary },
                );
            },
        );
        p.icon_button(
            dis_r,
            11.0,
            transparent,
            Rgba::rgba8(244, 63, 94, 0.22),
            None,
            dismiss_action,
            |p, br, hov| {
                p.fluent_icon(
                    br,
                    icons::CLOSE,
                    9.5,
                    if hov {
                        Rgba::rgba8(253, 164, 175, 0.96)
                    } else {
                        theme.text_secondary
                    },
                );
            },
        );
    } else {
        let time_s = format_notif_time(item.arrival_ms, cfg.language);
        if !time_s.is_empty() {
            p.text(
                RectF::new(cr.x + cr.w - 88.0, meta_y, 76.0, 16.0),
                &time_s,
                9.8,
                450,
                theme.text_muted.with_alpha(theme.text_muted.a * alpha),
                TextAlign::Right,
            );
        }
    }

    p.text_wrap(
        RectF::new(tx, cr.y + 27.0, tw, title_h),
        &item.title,
        12.0,
        600,
        white.with_alpha(white.a * alpha),
        TextAlign::Left,
    );
    if has_body {
        p.text_wrap(
            RectF::new(tx, cr.y + 27.0 + title_h + 2.0, tw, body_h),
            &item.body,
            11.0,
            450,
            theme.text_secondary.with_alpha(theme.text_secondary.a * alpha),
            TextAlign::Left,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_notifications_panel(
    p: &mut Painter,
    area: RectF,
    cfg: &Config,
    theme: &Theme,
    items: &[NotificationItem],
    notif_icons: &HashMap<String, Option<BgraImage>>,
    hovered_id: Option<i64>,
    last_read_id: i64,
    expanded_app: Option<&str>,
    last_expanded_app: Option<&str>,
    stack_spring_pos: f32,
    scroll_y: f32,
    list_reveal: f32,
    out_row_rects: &mut Vec<(i64, RectF)>,
) -> f32 {
    let s = i18n::strings(cfg.language);
    out_row_rects.clear();
    let white = Rgba::rgba8(245, 245, 247, 0.96);
    let transparent = Rgba::rgba8(0, 0, 0, 0.0);
    let ghost_hov = Rgba::rgba8(255, 255, 255, 0.11);

    // 1. Ultra-minimal 26px top utility row (quiet count + ghost icon buttons)
    let hdr_y = area.y + 1.0;
    let hdr_h = 24.0;
    if !items.is_empty() {
        let count_txt = format!("{} {}", items.len(), s.notif_count_suffix);
        p.text(
            RectF::new(area.x + 2.0, hdr_y, 160.0, hdr_h),
            &count_txt,
            11.0,
            450,
            theme.text_muted,
            TextAlign::Left,
        );
    }

    let mut bx = area.x + area.w;
    if !items.is_empty() {
        let clr_r = RectF::new(bx - 24.0, hdr_y, 24.0, hdr_h);
        p.icon_button(
            clr_r,
            12.0,
            transparent,
            Rgba::rgba8(244, 63, 94, 0.22),
            None,
            Action::NotifClearAll,
            |p, br, hov| {
                p.fluent_icon(
                    br,
                    icons::TRASH,
                    11.5,
                    if hov {
                        Rgba::rgba8(253, 164, 175, 0.96)
                    } else {
                        theme.text_muted
                    },
                );
            },
        );
        bx = clr_r.x - 4.0;
    }
    let ref_r = RectF::new(bx - 24.0, hdr_y, 24.0, hdr_h);
    p.icon_button(
        ref_r,
        12.0,
        transparent,
        ghost_hov,
        None,
        Action::NotifRefresh,
        |p, br, hov| {
            p.fluent_icon(
                br,
                icons::REFRESH,
                11.5,
                if hov { white } else { theme.text_muted },
            );
        },
    );

    // 2. Scrollable translucent frosted-glass stacked feed
    let feed_y = area.y + 30.0;
    let feed_r = RectF::new(
        area.x,
        feed_y,
        (area.w - 8.0).max(120.0),
        (area.y + area.h - feed_y).max(40.0),
    );

    if items.is_empty() {
        let cx = feed_r.x + feed_r.w * 0.5;
        let cy = feed_r.y + feed_r.h * 0.40;
        p.fluent_icon(
            RectF::new(cx - 14.0, cy - 14.0, 28.0, 28.0),
            icons::BELL,
            18.0,
            theme.text_muted,
        );
        p.text_wrap(
            RectF::new(feed_r.x + 36.0, cy + 20.0, (feed_r.w - 72.0).max(80.0), 40.0),
            s.notif_empty_hint,
            11.5,
            450,
            theme.text_muted,
            TextAlign::Center,
        );
        return 0.0;
    }

    let stacks = group_notifications_by_app(items, last_read_id);
    let rev = list_reveal.clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - rev).powi(3);
    p.push_clip(feed_r);
    let mut y = feed_r.y - scroll_y;
    let gap = 10.0;
    let mut total_h = 0.0f32;

    for (stack_idx, stack) in stacks.iter().enumerate() {
        let icon = lookup_icon(notif_icons, &stack.app_key);
        let alpha = 0.25 + 0.75 * ease;
        let slide_y = if rev < 0.999 {
            (1.0 - ease) * (10.0 + (stack_idx.min(6) as f32) * 3.0)
        } else {
            0.0
        };

        let top = stack.items[0];
        let (top_th, top_bh, top_h) = measure_card_height(p, top, feed_r.w);

        if stack.items.len() == 1 {
            let cr = RectF::new(feed_r.x, y + slide_y, feed_r.w, top_h);
            if cr.y + cr.h >= feed_r.y - 4.0 && cr.y <= feed_r.y + feed_r.h + 4.0 {
                draw_single_card(
                    p,
                    cr,
                    cfg,
                    theme,
                    top,
                    icon,
                    hovered_id == Some(top.id),
                    top.id > last_read_id,
                    alpha,
                    white,
                    top_th,
                    top_bh,
                    Action::NotifOpen(top.id),
                    Action::NotifDismiss(top.id),
                    None,
                    None,
                    out_row_rects,
                );
            }
            y += top_h + gap;
            total_h += top_h + gap;
            continue;
        }

        // Multi-item macOS notification stack (zero-jump anchored top card!)
        let exp_t = if expanded_app == Some(stack.app_key.as_str()) {
            stack_spring_pos.clamp(0.0, 1.0)
        } else if expanded_app.is_none()
            && last_expanded_app == Some(stack.app_key.as_str())
            && stack_spring_pos > 0.005
        {
            stack_spring_pos.clamp(0.0, 1.0)
        } else {
            0.0
        };

        let lip_count = (stack.items.len() - 1).min(2);
        let collapsed_lips_h = lip_count as f32 * 6.5 * (1.0 - exp_t);
        let child_gap = 6.0;

        let mut rest_measured: Vec<(&NotificationItem, f32, f32, f32)> =
            Vec::with_capacity(stack.items.len() - 1);
        let mut full_rest_h = 0.0f32;
        if exp_t > 0.005 {
            for item in &stack.items[1..] {
                let (th, bh, ch) = measure_card_height(p, item, feed_r.w);
                rest_measured.push((item, th, bh, ch));
                full_rest_h += child_gap + ch;
            }
        }
        let vis_rest_h = full_rest_h * exp_t;
        let top_r = RectF::new(feed_r.x, y + slide_y, feed_r.w, top_h);

        // Clip peeking lips strictly below the top card's bottom edge so translucent
        // glass lips NEVER double-blend behind the translucent top card.
        let lip_fade = (1.0 - exp_t).clamp(0.0, 1.0);
        if lip_fade > 0.02
            && top_r.y + top_h + collapsed_lips_h >= feed_r.y - 4.0
            && top_r.y <= feed_r.y + feed_r.h + 4.0
        {
            let lip_clip = RectF::new(
                top_r.x,
                top_r.y + top_r.h - 2.0,
                top_r.w,
                collapsed_lips_h + 6.0,
            );
            p.push_clip(lip_clip);
            for lip in (1..=lip_count).rev() {
                let inset = lip as f32 * 9.0;
                let drop = lip as f32 * 6.5 * lip_fade;
                let lip_r = RectF::new(
                    top_r.x + inset,
                    top_r.y + drop,
                    (top_r.w - inset * 2.0).max(40.0),
                    top_r.h,
                );
                let fill_a = if lip == 1 { 0.042 } else { 0.025 };
                p.fill_round_rect(
                    lip_r,
                    14.0,
                    Rgba::rgba8(255, 255, 255, fill_a * alpha * lip_fade),
                );
                p.stroke_round_rect(
                    lip_r,
                    14.0,
                    0.8,
                    theme.border.with_alpha(theme.border.a * 0.72 * alpha * lip_fade),
                );
            }
            p.pop_clip();
        }

        // Gliding child cards (`items[1..]`) revealed inside a clipped spring container
        if vis_rest_h > 1.0 {
            let container = RectF::new(feed_r.x, top_r.y + top_h, feed_r.w, vis_rest_h);
            p.push_clip(container);
            let mut cy = container.y + child_gap;
            for (ci, (item, th, bh, ch)) in rest_measured.into_iter().enumerate() {
                let c_slide = -(1.0 - exp_t) * (10.0 + (ci.min(5) as f32) * 3.0);
                let cr = RectF::new(container.x, cy + c_slide, container.w, ch);
                if cr.y + cr.h >= feed_r.y - 4.0 && cr.y <= feed_r.y + feed_r.h + 4.0 {
                    draw_single_card(
                        p,
                        cr,
                        cfg,
                        theme,
                        item,
                        icon,
                        hovered_id == Some(item.id),
                        item.id > last_read_id,
                        alpha * exp_t.clamp(0.18, 1.0),
                        white,
                        th,
                        bh,
                        Action::NotifOpen(item.id),
                        Action::NotifDismiss(item.id),
                        None,
                        None,
                        out_row_rects,
                    );
                }
                cy += ch + child_gap;
            }
            p.pop_clip();
        }

        // Draw anchored top card above stack lips & gliding children.
        if top_r.y + top_r.h >= feed_r.y - 4.0 && top_r.y <= feed_r.y + feed_r.h + 4.0 {
            let show_controls = (exp_t > 0.25).then_some((stack_idx, exp_t));
            let click_act = if exp_t > 0.5 {
                Action::NotifOpen(top.id)
            } else {
                Action::NotifToggleStack(stack_idx)
            };
            let show_badge = (exp_t <= 0.45).then_some(stack.items.len());
            draw_single_card(
                p,
                top_r,
                cfg,
                theme,
                top,
                icon,
                hovered_id == Some(top.id),
                stack.unread_count > 0,
                alpha,
                white,
                top_th,
                top_bh,
                click_act,
                Action::NotifDismissApp(stack_idx),
                show_badge,
                show_controls,
                out_row_rects,
            );
        }

        let used = top_h + collapsed_lips_h + vis_rest_h;
        y += used + gap;
        total_h += used + gap;
    }

    p.pop_clip();
    let content_h = (total_h - gap).max(0.0);
    p.draw_slim_scrollbar(area.x + area.w, feed_r.y, feed_r.h, content_h, scroll_y);
    content_h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(id: i64, app: &str, title: &str) -> NotificationItem {
        NotificationItem {
            id,
            app_id: app.into(),
            app_name: app.into(),
            title: title.into(),
            body: String::new(),
            arrival_ms: id * 1000,
            launch_uri: None,
            icon_hint_path: None,
        }
    }

    #[test]
    fn groups_notifications_by_app_preserving_newest_order() {
        let items = vec![
            mk(10, "Antigravity", "Task 3"),
            mk(9, "WhatsApp", "Hi"),
            mk(8, "antigravity", "Task 2"),
            mk(7, "Antigravity", "Task 1"),
            mk(6, "Firefox", "Download"),
        ];
        let stacks = group_notifications_by_app(&items, 8);
        assert_eq!(stacks.len(), 3);
        assert_eq!(stacks[0].app_name, "Antigravity");
        assert_eq!(stacks[0].items.len(), 3);
        assert_eq!(stacks[0].unread_count, 1); // id 10 > 8
        assert_eq!(stacks[1].app_name, "WhatsApp");
        assert_eq!(stacks[1].items.len(), 1);
        assert_eq!(stacks[1].unread_count, 1); // id 9 > 8
        assert_eq!(stacks[2].app_name, "Firefox");
        assert_eq!(stacks[2].unread_count, 0);
    }
}
