//! AI Assistant + App Pilot tab: streaming chat thread, collapsible thinking trace,
//! copy/copy-code buttons, quick context attach (Clipboard/Screenshot/Shelf),
//! web-search toggle, and 1-time approved App Pilot takeover & silent watch banner.

use crate::ai::{extract_first_code_block, ChatMessage};
use crate::config::{Config, Rgba, Theme};
use crate::i18n;
use crate::pilot::PilotStatus;
use crate::presence::RectF;
use crate::ui::{Action, Painter, TextAlign, TextField};

fn estimate_wrapped_height(text: &str, width_dip: f32, font_size: f32) -> f32 {
    if text.is_empty() {
        return 18.0;
    }
    let avg_char_w = font_size * 0.68;
    let chars_per_line = (width_dip / avg_char_w).max(12.0);
    let mut lines = 0.0f32;
    for raw in text.split('\n') {
        let visual_len: f32 = raw
            .chars()
            .map(|c| if c.is_ascii() { 0.85 } else { 1.55 })
            .sum();
        lines += (visual_len / chars_per_line).ceil().max(1.0);
    }
    (lines * (font_size * 1.48) + 8.0).clamp(20.0, 1200.0)
}

#[allow(clippy::too_many_arguments)]
pub fn draw_ai_panel(
    p: &mut Painter,
    area: RectF,
    cfg: &Config,
    theme: &Theme,
    ai_input: &TextField,
    caret_visible: bool,
    messages: &[ChatMessage],
    streaming: bool,
    pilot_mode: bool,
    pilot_status: &PilotStatus,
    attachment_label: Option<&str>,
    scroll_y: f32,
) -> f32 {
    let s = i18n::strings(cfg.language);

    // 1. Top toolbar
    let top_y = area.y;
    let model_label = if cfg.ai.is_ready() {
        cfg.ai.model.clone()
    } else {
        s.ai_config_btn.to_string()
    };
    let mw = (p.measure_text_width(&model_label, 10.5, 550) + 22.0).clamp(74.0, 152.0);
    p.pill_button(
        RectF::new(area.x, top_y, mw, 24.0),
        &model_label,
        if cfg.ai.is_ready() {
            theme.card
        } else {
            Rgba::rgba8(244, 63, 94, 0.22)
        },
        if cfg.ai.is_ready() {
            theme.text_primary
        } else {
            Rgba::rgba8(251, 113, 133, 0.96)
        },
        Some(theme.border),
        Action::AiOpenConfig,
    );

    let mut bx = area.x + area.w;
    let new_r = RectF::new(bx - 50.0, top_y, 50.0, 24.0);
    p.pill_button(new_r, s.ai_new_chat, theme.card, theme.text_secondary, Some(theme.border), Action::AiClearChat);
    bx = new_r.x - 5.0;

    let pilot_r = RectF::new(bx - 48.0, top_y, 48.0, 24.0);
    p.pill_button(
        pilot_r,
        s.ai_pilot_btn,
        if pilot_mode || pilot_status.is_watching() {
            Rgba::rgba8(52, 211, 153, 0.22)
        } else {
            theme.card
        },
        if pilot_mode || pilot_status.is_watching() {
            Rgba::rgba8(52, 211, 153, 0.98)
        } else {
            theme.text_secondary
        },
        Some(if pilot_mode { Rgba::rgba8(52, 211, 153, 0.5) } else { theme.border }),
        Action::AiTogglePilotMode,
    );
    bx = pilot_r.x - 5.0;

    let web_r = RectF::new(bx - 46.0, top_y, 46.0, 24.0);
    p.pill_button(
        web_r,
        s.ai_web_btn,
        if cfg.ai.web_search { theme.accent_soft } else { theme.card },
        if cfg.ai.web_search { theme.accent } else { theme.text_secondary },
        Some(if cfg.ai.web_search { theme.accent.with_alpha(0.5) } else { theme.border }),
        Action::AiToggleWebSearch,
    );
    bx = web_r.x - 5.0;

    let shot_r = RectF::new(bx - 44.0, top_y, 44.0, 24.0);
    p.pill_button(shot_r, s.ai_attach_shot, theme.card, theme.text_secondary, Some(theme.border), Action::AiAttachLatestShot);
    bx = shot_r.x - 5.0;

    let clip_r = RectF::new(bx - 52.0, top_y, 52.0, 24.0);
    p.pill_button(clip_r, s.ai_attach_clip, theme.card, theme.text_secondary, Some(theme.border), Action::AiAttachClipboard);

    // 2. App Pilot status / approval banner (dynamic height)
    let mut feed_top = top_y + 32.0;
    match pilot_status {
        PilotStatus::Idle if pilot_mode => {
            let br = RectF::new(area.x, feed_top, area.w, 34.0);
            p.fill_round_rect(br, 10.0, Rgba::rgba8(52, 211, 153, 0.12));
            p.stroke_round_rect(br, 10.0, 1.0, Rgba::rgba8(52, 211, 153, 0.35));
            p.text(
                RectF::new(br.x + 12.0, br.y, br.w - 128.0, br.h),
                s.ai_pilot_desc,
                10.5,
                450,
                theme.text_primary,
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 108.0, br.y + 6.0, 100.0, 22.0),
                s.pilot_watch_active,
                Rgba::rgba8(52, 211, 153, 0.25),
                Rgba::rgba8(110, 231, 183, 1.0),
                None,
                Action::PilotWatchActive,
            );
            feed_top += 42.0;
        }
        PilotStatus::AwaitingApproval(plan) => {
            let br = RectF::new(area.x, feed_top, area.w, 60.0);
            p.fill_round_rect(br, 12.0, Rgba::rgba8(251, 191, 36, 0.14));
            p.stroke_round_rect(br, 12.0, 1.0, Rgba::rgba8(251, 191, 36, 0.5));
            p.text(
                RectF::new(br.x + 12.0, br.y + 5.0, br.w - 168.0, 18.0),
                &format!("{} · {}", s.pilot_approval_title, plan.target_app),
                11.0,
                600,
                Rgba::rgba8(253, 224, 71, 0.98),
                TextAlign::Left,
            );
            p.text(
                RectF::new(br.x + 12.0, br.y + 26.0, br.w - 168.0, 26.0),
                &plan.prompt,
                11.0,
                450,
                theme.text_primary,
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 150.0, br.y + 18.0, 82.0, 24.0),
                s.pilot_approve,
                Rgba::rgba8(52, 211, 153, 0.28),
                Rgba::rgba8(167, 243, 208, 1.0),
                None,
                Action::PilotApprove,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 62.0, br.y + 18.0, 52.0, 24.0),
                s.pilot_cancel,
                theme.card,
                theme.text_secondary,
                None,
                Action::PilotCancel,
            );
            feed_top += 68.0;
        }
        PilotStatus::Takeover { app, step } => {
            let br = RectF::new(area.x, feed_top, area.w, 34.0);
            p.fill_round_rect(br, 10.0, Rgba::rgba8(244, 63, 94, 0.16));
            p.stroke_round_rect(br, 10.0, 1.0, Rgba::rgba8(244, 63, 94, 0.5));
            p.text(
                RectF::new(br.x + 12.0, br.y, br.w - 86.0, br.h),
                &format!("{} · {app}: {step}", s.pilot_takeover),
                11.0,
                550,
                Rgba::rgba8(253, 164, 175, 0.98),
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 66.0, br.y + 6.0, 58.0, 22.0),
                s.pilot_stop,
                Rgba::rgba8(244, 63, 94, 0.35),
                theme.text_primary,
                None,
                Action::PilotStop,
            );
            feed_top += 42.0;
        }
        PilotStatus::Watching {
            app,
            checks,
            last_note,
            ..
        } => {
            let br = RectF::new(area.x, feed_top, area.w, 34.0);
            p.fill_round_rect(br, 10.0, Rgba::rgba8(52, 211, 153, 0.14));
            p.stroke_round_rect(br, 10.0, 1.0, Rgba::rgba8(52, 211, 153, 0.45));
            p.fill_ellipse(br.x + 14.0, br.y + br.h * 0.5, 4.0, 4.0, Rgba::rgba8(52, 211, 153, 1.0));
            p.text(
                RectF::new(br.x + 24.0, br.y, br.w - 102.0, br.h),
                &format!("{} · {app} (#{checks}) · {last_note}", s.pilot_watching),
                11.0,
                550,
                Rgba::rgba8(167, 243, 208, 0.98),
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 66.0, br.y + 6.0, 58.0, 22.0),
                s.pilot_stop,
                theme.card,
                theme.text_primary,
                None,
                Action::PilotStop,
            );
            feed_top += 42.0;
        }
        PilotStatus::NeedsInput {
            app,
            hwnd_raw,
            reason,
        } => {
            let br = RectF::new(area.x, feed_top, area.w, 40.0);
            p.fill_round_rect(br, 10.0, Rgba::rgba8(251, 191, 36, 0.18));
            p.stroke_round_rect(br, 10.0, 1.0, Rgba::rgba8(251, 191, 36, 0.55));
            p.text(
                RectF::new(br.x + 12.0, br.y + 4.0, br.w - 134.0, 32.0),
                &format!("{} · {app}: {reason}", s.pilot_needs_input),
                11.0,
                550,
                Rgba::rgba8(254, 240, 138, 0.98),
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 118.0, br.y + 9.0, 56.0, 22.0),
                s.pilot_focus,
                theme.accent_soft,
                theme.accent,
                None,
                Action::PilotFocusWindow(*hwnd_raw),
            );
            p.pill_button(
                RectF::new(br.x + br.w - 56.0, br.y + 9.0, 48.0, 22.0),
                s.pilot_dismiss,
                theme.card,
                theme.text_secondary,
                None,
                Action::PilotDismiss,
            );
            feed_top += 48.0;
        }
        PilotStatus::Done {
            app,
            hwnd_raw,
            summary,
        } => {
            let br = RectF::new(area.x, feed_top, area.w, 36.0);
            p.fill_round_rect(br, 10.0, Rgba::rgba8(52, 211, 153, 0.16));
            p.stroke_round_rect(br, 10.0, 1.0, Rgba::rgba8(52, 211, 153, 0.5));
            p.text(
                RectF::new(br.x + 12.0, br.y, br.w - 134.0, br.h),
                &format!("{} · {app}: {summary}", s.pilot_done),
                11.0,
                550,
                Rgba::rgba8(167, 243, 208, 0.98),
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 118.0, br.y + 7.0, 56.0, 22.0),
                s.pilot_focus,
                theme.accent_soft,
                theme.accent,
                None,
                Action::PilotFocusWindow(*hwnd_raw),
            );
            p.pill_button(
                RectF::new(br.x + br.w - 56.0, br.y + 7.0, 48.0, 22.0),
                s.pilot_dismiss,
                theme.card,
                theme.text_secondary,
                None,
                Action::PilotDismiss,
            );
            feed_top += 44.0;
        }
        PilotStatus::Stopped { reason } => {
            let br = RectF::new(area.x, feed_top, area.w, 30.0);
            p.fill_round_rect(br, 10.0, theme.card);
            p.stroke_round_rect(br, 10.0, 1.0, theme.border);
            p.text(
                RectF::new(br.x + 12.0, br.y, br.w - 72.0, br.h),
                &format!("{} · {reason}", s.pilot_stopped),
                10.5,
                500,
                theme.text_secondary,
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 56.0, br.y + 4.0, 48.0, 22.0),
                s.pilot_dismiss,
                theme.card,
                theme.text_secondary,
                None,
                Action::PilotDismiss,
            );
            feed_top += 38.0;
        }
        PilotStatus::Idle => {}
    }

    // 3. Bottom input bar + optional attachment chip
    let input_y = area.y + area.h - 42.0;
    let attach_h = if attachment_label.is_some() { 26.0 } else { 0.0 };
    let feed_h = (input_y - attach_h - 6.0 - feed_top).max(40.0);
    let feed_r = RectF::new(area.x, feed_top, area.w, feed_h);

    let mut total_h = 0.0f32;
    if messages.is_empty() {
        p.fill_round_rect(feed_r, 14.0, theme.card);
        p.stroke_round_rect(feed_r, 14.0, 1.0, theme.border);
        let hint = if !cfg.ai.is_ready() {
            s.ai_config_needed
        } else {
            s.ai_empty_hint
        };
        p.text_wrap(
            RectF::new(feed_r.x + 28.0, feed_r.y + feed_r.h * 0.28, feed_r.w - 56.0, 64.0),
            hint,
            12.0,
            450,
            theme.text_secondary,
            TextAlign::Center,
        );
    } else {
        p.push_clip(feed_r);
        let mut y = feed_r.y - scroll_y;
        let gap = 8.0;

        for (idx, msg) in messages.iter().enumerate() {
            let is_user = msg.role == "user";
            let bubble_max_w = if is_user { area.w * 0.78 } else { area.w - 4.0 };
            let text_w = bubble_max_w - 24.0;

            let thought_h = if !is_user && !msg.thought.is_empty() {
                if msg.thought_expanded {
                    24.0 + estimate_wrapped_height(&msg.thought, text_w - 10.0, 10.5)
                } else {
                    22.0
                }
            } else {
                0.0
            };
            let display_text = if msg.text.is_empty() && streaming && idx + 1 == messages.len() {
                s.ai_streaming
            } else {
                &msg.text
            };
            let body_h = estimate_wrapped_height(display_text, text_w, 11.5);
            let footer_h = if !is_user && !msg.text.is_empty() { 22.0 } else { 0.0 };
            let card_h = 10.0 + thought_h + body_h + footer_h;

            let bx_card = if is_user {
                area.x + area.w - bubble_max_w
            } else {
                area.x
            };
            let cr = RectF::new(bx_card, y, bubble_max_w, card_h);
            if cr.y + cr.h >= feed_r.y && cr.y <= feed_r.y + feed_r.h {
                p.fill_round_rect(
                    cr,
                    12.0,
                    if is_user {
                        theme.accent_soft
                    } else {
                        theme.card
                    },
                );
                p.stroke_round_rect(
                    cr,
                    12.0,
                    1.0,
                    if is_user {
                        theme.accent.with_alpha(0.35)
                    } else {
                        theme.border
                    },
                );

                let mut cy = cr.y + 6.0;
                if !is_user && !msg.thought.is_empty() {
                    let pill_r = RectF::new(cr.x + 10.0, cy, 110.0, 18.0);
                    let lbl = if msg.thought_expanded {
                        format!("▾ {}", s.ai_thinking_label)
                    } else {
                        format!("▸ {}", s.ai_thinking_label)
                    };
                    p.pill_button(
                        pill_r,
                        &lbl,
                        Rgba::rgba8(255, 255, 255, 0.07),
                        theme.text_muted,
                        None,
                        Action::AiToggleThought(idx),
                    );
                    cy += 22.0;
                    if msg.thought_expanded {
                        let th = estimate_wrapped_height(&msg.thought, text_w - 10.0, 10.5);
                        p.text_wrap(
                            RectF::new(cr.x + 14.0, cy, text_w - 10.0, th),
                            &msg.thought,
                            10.5,
                            450,
                            theme.text_muted,
                            TextAlign::Left,
                        );
                        cy += th + 2.0;
                    }
                }

                p.text_wrap(
                    RectF::new(cr.x + 12.0, cy, text_w, body_h),
                    display_text,
                    11.5,
                    450,
                    theme.text_primary,
                    TextAlign::Left,
                );
                cy += body_h;

                if !is_user && !msg.text.is_empty() {
                    let copy_r = RectF::new(cr.x + 10.0, cy, 42.0, 18.0);
                    p.pill_button(
                        copy_r,
                        s.ai_copy,
                        Rgba::rgba8(255, 255, 255, 0.08),
                        theme.text_secondary,
                        None,
                        Action::AiCopyMessage(idx),
                    );
                    if extract_first_code_block(&msg.text).is_some() {
                        let code_r = RectF::new(copy_r.x + copy_r.w + 6.0, cy, 66.0, 18.0);
                        p.pill_button(
                            code_r,
                            s.ai_copy_code,
                            theme.accent_soft,
                            theme.accent,
                            None,
                            Action::AiCopyCode(idx),
                        );
                    }
                }
            }
            y += card_h + gap;
            total_h += card_h + gap;
        }
        p.pop_clip();
    }

    // Attachment chip
    if let Some(lbl) = attachment_label {
        let chip_w = (p.measure_text_width(lbl, 10.5, 500) + 54.0).min(area.w);
        let chip = RectF::new(area.x, input_y - 26.0, chip_w, 21.0);
        p.fill_round_rect(chip, 10.5, theme.accent_soft);
        p.stroke_round_rect(chip, 10.5, 1.0, theme.accent.with_alpha(0.45));
        p.text(
            RectF::new(chip.x + 10.0, chip.y, chip.w - 32.0, chip.h),
            &format!("{}: {lbl}", s.ai_attached_file),
            10.5,
            500,
            theme.accent,
            TextAlign::Left,
        );
        p.pill_button(
            RectF::new(chip.x + chip.w - 20.0, chip.y + 1.5, 18.0, 18.0),
            "×",
            Rgba::rgba8(255, 255, 255, 0.0),
            theme.accent,
            None,
            Action::AiClearAttachment,
        );
    }

    // Input box + Send/Stop button
    let send_w = 56.0;
    let input_r = RectF::new(area.x, input_y, area.w - send_w - 8.0, 36.0);
    p.fill_round_rect(input_r, 12.0, Rgba::rgba8(0, 0, 0, 0.36));
    p.stroke_round_rect(
        input_r,
        12.0,
        1.0,
        if ai_input.focused {
            theme.accent.with_alpha(0.75)
        } else if pilot_mode {
            Rgba::rgba8(52, 211, 153, 0.55)
        } else {
            theme.border
        },
    );
    p.hit(input_r, Action::FocusAiInput);

    let text_x = input_r.x + 12.0;
    let inner_w = input_r.w - 24.0;
    let placeholder = if pilot_mode {
        s.ai_pilot_placeholder
    } else {
        s.ai_input_placeholder
    };
    if ai_input.text.is_empty() {
        p.text(
            RectF::new(text_x, input_r.y, inner_w, input_r.h),
            placeholder,
            12.0,
            450,
            theme.text_muted,
            TextAlign::Left,
        );
        if ai_input.focused && caret_visible {
            p.text_cursor(text_x, input_r.y + 9.0, 18.0, theme.accent);
        }
    } else {
        p.push_clip(RectF::new(text_x, input_r.y, inner_w, input_r.h));
        p.text(
            RectF::new(text_x, input_r.y, inner_w, input_r.h),
            &ai_input.text,
            12.0,
            450,
            theme.text_primary,
            TextAlign::Left,
        );
        if ai_input.focused && caret_visible {
            let prefix_w = p.measure_text_width(ai_input.before_cursor(), 12.0, 450);
            let cx = (text_x + prefix_w).min(input_r.x + input_r.w - 12.0);
            p.text_cursor(cx, input_r.y + 9.0, 18.0, theme.accent);
        }
        p.pop_clip();
    }

    let send_r = RectF::new(input_r.x + input_r.w + 8.0, input_y, send_w, 36.0);
    if streaming {
        p.pill_button(
            send_r,
            s.ai_stop,
            Rgba::rgba8(244, 63, 94, 0.28),
            Rgba::rgba8(254, 205, 211, 1.0),
            Some(Rgba::rgba8(244, 63, 94, 0.55)),
            Action::AiStopStream,
        );
    } else {
        p.pill_button(
            send_r,
            s.ai_send,
            theme.accent_soft,
            theme.accent,
            Some(theme.accent.with_alpha(0.5)),
            Action::AiSend,
        );
    }

    total_h
}
