//! AI Assistant + App Pilot tab (`532×388`): Apple minimalist borderless bubbles,
//! ghost Fluent toolbar, restrained App Pilot banners, and floating pill composer.

use crate::ai::{extract_first_code_block, ChatMessage};
use crate::config::{Config, Rgba, Theme};
use crate::i18n;
use crate::pilot::PilotStatus;
use crate::presence::RectF;
use crate::ui::{icons, Action, Painter, TextAlign, TextField};

fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let k = t.clamp(0.0, 1.0);
    Rgba {
        r: a.r + (b.r - a.r) * k,
        g: a.g + (b.g - a.g) * k,
        b: a.b + (b.b - a.b) * k,
        a: a.a + (b.a - a.a) * k,
    }
}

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
    pilot_t: f32,
    web_t: f32,
    pilot_status: &PilotStatus,
    attachment_label: Option<&str>,
    scroll_y: f32,
) -> f32 {
    let s = i18n::strings(cfg.language);
    let white = Rgba::rgba8(245, 245, 247, 0.96);
    let obsidian = Rgba::rgba8(10, 11, 14, 0.96);
    let transparent = Rgba::rgba8(0, 0, 0, 0.0);
    let ghost_hov = Rgba::rgba8(255, 255, 255, 0.11);

    // 1. Minimal frameless toolbar
    let top_y = area.y + 2.0;
    let model_label = if cfg.ai.is_ready() {
        cfg.ai.model.clone()
    } else {
        s.ai_config_btn.to_string()
    };
    let mw = (p.measure_text_width(&model_label, 11.0, 550) + 32.0).clamp(80.0, 174.0);
    let mr = RectF::new(area.x, top_y, mw, 24.0);
    let model_ready = cfg.ai.is_ready();
    let dot_c = if model_ready {
        Rgba::rgba8(52, 211, 153, 0.92)
    } else {
        Rgba::rgba8(251, 113, 133, 0.92)
    };
    p.fill_round_rect(
        mr,
        12.0,
        if p.is_hovered(Action::AiOpenConfig) {
            Rgba::rgba8(255, 255, 255, 0.12)
        } else {
            theme.surface_elevated
        },
    );
    p.fill_ellipse(mr.x + 11.0, mr.y + 12.0, 3.0, 3.0, dot_c);
    p.text(
        RectF::new(mr.x + 20.0, mr.y, mr.w - 28.0, mr.h),
        &model_label,
        11.0,
        500,
        if model_ready { white } else { Rgba::rgba8(253, 164, 175, 0.96) },
        TextAlign::Left,
    );
    p.hit(mr, Action::AiOpenConfig);

    let mut bx = area.x + area.w;
    let new_r = RectF::new(bx - 26.0, top_y, 26.0, 24.0);
    p.icon_button(new_r, 12.0, transparent, ghost_hov, None, Action::AiClearChat, |p, br, hov| {
        p.fluent_icon(br, icons::ADD, 12.0, if hov { white } else { theme.text_muted });
    });
    bx = new_r.x - 4.0;

    let pt = pilot_t.clamp(0.0, 1.0);
    let wt = web_t.clamp(0.0, 1.0);
    let pilot_r = RectF::new(bx - 52.0, top_y, 52.0, 24.0);
    p.pill_button(
        pilot_r,
        s.ai_pilot_btn,
        Rgba::rgba8(52, 211, 153, 0.20 * pt),
        lerp_rgba(theme.text_muted, Rgba::rgba8(110, 231, 183, 0.98), pt),
        None,
        Action::AiTogglePilotMode,
    );
    bx = pilot_r.x - 4.0;

    let web_r = RectF::new(bx - 26.0, top_y, 26.0, 24.0);
    p.icon_button(
        web_r,
        12.0,
        Rgba::rgba8(255, 255, 255, 0.14 * wt),
        ghost_hov,
        None,
        Action::AiToggleWebSearch,
        |p, br, hov| {
            p.fluent_icon(
                br,
                icons::GLOBE,
                12.0,
                if hov {
                    white
                } else {
                    lerp_rgba(theme.text_muted, white, wt)
                },
            );
        },
    );
    bx = web_r.x - 4.0;

    let shot_r = RectF::new(bx - 26.0, top_y, 26.0, 24.0);
    p.icon_button(shot_r, 12.0, transparent, ghost_hov, None, Action::AiAttachLatestShot, |p, br, hov| {
        p.fluent_icon(br, icons::IMAGE, 12.0, if hov { white } else { theme.text_muted });
    });
    bx = shot_r.x - 4.0;

    let clip_r = RectF::new(bx - 26.0, top_y, 26.0, 24.0);
    p.icon_button(clip_r, 12.0, transparent, ghost_hov, None, Action::AiAttachClipboard, |p, br, hov| {
        p.fluent_icon(br, icons::CLIPBOARD, 12.0, if hov { white } else { theme.text_muted });
    });

    // 2. App Pilot status / approval banner
    let mut feed_top = top_y + 32.0;
    match pilot_status {
        PilotStatus::Idle if pt > 0.01 => {
            let ease = pt;
            let br = RectF::new(area.x, feed_top, area.w, 32.0 * ease);
            let inner = RectF::new(area.x, feed_top, area.w, 32.0);
            p.push_clip(br);
            p.set_alpha(ease);
            p.fill_round_rect(inner, 10.0, Rgba::rgba8(52, 211, 153, 0.12));
            p.text(
                RectF::new(inner.x + 12.0, inner.y, inner.w - 126.0, inner.h),
                s.ai_pilot_desc,
                10.5,
                450,
                white,
                TextAlign::Left,
            );
            let btn_r = RectF::new(inner.x + inner.w - 106.0, inner.y + 5.0, 98.0, 22.0);
            if ease > 0.6 {
                p.pill_button(
                    btn_r,
                    s.pilot_watch_active,
                    Rgba::rgba8(52, 211, 153, 0.25),
                    Rgba::rgba8(167, 243, 208, 1.0),
                    None,
                    Action::PilotWatchActive,
                );
            } else {
                p.fill_round_rect(btn_r, 11.0, Rgba::rgba8(52, 211, 153, 0.25));
                p.text(
                    btn_r,
                    s.pilot_watch_active,
                    11.0,
                    550,
                    Rgba::rgba8(167, 243, 208, 1.0),
                    TextAlign::Center,
                );
            }
            p.set_alpha(1.0);
            p.pop_clip();
            feed_top += 40.0 * ease;
        }
        PilotStatus::AwaitingApproval(plan) => {
            let br = RectF::new(area.x, feed_top, area.w, 56.0);
            p.fill_round_rect(br, 12.0, Rgba::rgba8(251, 191, 36, 0.14));
            p.text(
                RectF::new(br.x + 12.0, br.y + 5.0, br.w - 166.0, 18.0),
                &format!("{} · {}", s.pilot_approval_title, plan.target_app),
                11.0,
                600,
                Rgba::rgba8(253, 224, 71, 0.98),
                TextAlign::Left,
            );
            p.text(
                RectF::new(br.x + 12.0, br.y + 25.0, br.w - 166.0, 24.0),
                &plan.prompt,
                11.0,
                450,
                white,
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 148.0, br.y + 16.0, 80.0, 24.0),
                s.pilot_approve,
                Rgba::rgba8(52, 211, 153, 0.28),
                Rgba::rgba8(167, 243, 208, 1.0),
                None,
                Action::PilotApprove,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 62.0, br.y + 16.0, 52.0, 24.0),
                s.pilot_cancel,
                Rgba::rgba8(255, 255, 255, 0.08),
                theme.text_secondary,
                None,
                Action::PilotCancel,
            );
            feed_top += 64.0;
        }
        PilotStatus::Takeover { app, step } => {
            let br = RectF::new(area.x, feed_top, area.w, 32.0);
            p.fill_round_rect(br, 10.0, Rgba::rgba8(244, 63, 94, 0.16));
            p.text(
                RectF::new(br.x + 12.0, br.y, br.w - 86.0, br.h),
                &format!("{} · {app}: {step}", s.pilot_takeover),
                11.0,
                550,
                Rgba::rgba8(253, 164, 175, 0.98),
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 66.0, br.y + 5.0, 58.0, 22.0),
                s.pilot_stop,
                Rgba::rgba8(244, 63, 94, 0.35),
                white,
                None,
                Action::PilotStop,
            );
            feed_top += 40.0;
        }
        PilotStatus::Watching {
            app,
            checks,
            last_note,
            ..
        } => {
            let br = RectF::new(area.x, feed_top, area.w, 32.0);
            p.fill_round_rect(br, 10.0, Rgba::rgba8(52, 211, 153, 0.13));
            p.fill_ellipse(
                br.x + 13.0,
                br.y + br.h * 0.5,
                3.5,
                3.5,
                Rgba::rgba8(52, 211, 153, 1.0),
            );
            p.text(
                RectF::new(br.x + 23.0, br.y, br.w - 100.0, br.h),
                &format!("{} · {app} (#{checks}) · {last_note}", s.pilot_watching),
                11.0,
                550,
                Rgba::rgba8(167, 243, 208, 0.98),
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 66.0, br.y + 5.0, 58.0, 22.0),
                s.pilot_stop,
                Rgba::rgba8(255, 255, 255, 0.09),
                white,
                None,
                Action::PilotStop,
            );
            feed_top += 40.0;
        }
        PilotStatus::NeedsInput {
            app,
            hwnd_raw,
            reason,
        } => {
            let br = RectF::new(area.x, feed_top, area.w, 38.0);
            p.fill_round_rect(br, 10.0, Rgba::rgba8(251, 191, 36, 0.16));
            p.text(
                RectF::new(br.x + 12.0, br.y + 3.0, br.w - 134.0, 32.0),
                &format!("{} · {app}: {reason}", s.pilot_needs_input),
                11.0,
                550,
                Rgba::rgba8(254, 240, 138, 0.98),
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 118.0, br.y + 8.0, 56.0, 22.0),
                s.pilot_focus,
                Rgba::rgba8(255, 255, 255, 0.14),
                white,
                None,
                Action::PilotFocusWindow(*hwnd_raw),
            );
            p.pill_button(
                RectF::new(br.x + br.w - 56.0, br.y + 8.0, 48.0, 22.0),
                s.pilot_dismiss,
                transparent,
                theme.text_secondary,
                None,
                Action::PilotDismiss,
            );
            feed_top += 46.0;
        }
        PilotStatus::Done {
            app,
            hwnd_raw,
            summary,
        } => {
            let br = RectF::new(area.x, feed_top, area.w, 34.0);
            p.fill_round_rect(br, 10.0, Rgba::rgba8(52, 211, 153, 0.15));
            p.text(
                RectF::new(br.x + 12.0, br.y, br.w - 134.0, br.h),
                &format!("{} · {app}: {summary}", s.pilot_done),
                11.0,
                550,
                Rgba::rgba8(167, 243, 208, 0.98),
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 118.0, br.y + 6.0, 56.0, 22.0),
                s.pilot_focus,
                Rgba::rgba8(255, 255, 255, 0.14),
                white,
                None,
                Action::PilotFocusWindow(*hwnd_raw),
            );
            p.pill_button(
                RectF::new(br.x + br.w - 56.0, br.y + 6.0, 48.0, 22.0),
                s.pilot_dismiss,
                transparent,
                theme.text_secondary,
                None,
                Action::PilotDismiss,
            );
            feed_top += 42.0;
        }
        PilotStatus::Stopped { reason } => {
            let br = RectF::new(area.x, feed_top, area.w, 28.0);
            p.fill_round_rect(br, 10.0, Rgba::rgba8(255, 255, 255, 0.06));
            p.text(
                RectF::new(br.x + 12.0, br.y, br.w - 72.0, br.h),
                &format!("{} · {reason}", s.pilot_stopped),
                10.5,
                500,
                theme.text_secondary,
                TextAlign::Left,
            );
            p.pill_button(
                RectF::new(br.x + br.w - 56.0, br.y + 3.0, 48.0, 22.0),
                s.pilot_dismiss,
                transparent,
                theme.text_secondary,
                None,
                Action::PilotDismiss,
            );
            feed_top += 36.0;
        }
        PilotStatus::Idle => {}
    }

    // 3. Feed + floating borderless pill composer
    let input_h = 36.0;
    let input_y = area.y + area.h - input_h;
    let attach_h = if attachment_label.is_some() { 26.0 } else { 0.0 };
    let feed_h = (input_y - attach_h - 8.0 - feed_top).max(40.0);
    let feed_r = RectF::new(area.x, feed_top, area.w, feed_h);

    let mut total_h = 0.0f32;
    if messages.is_empty() {
        let cx = feed_r.x + feed_r.w * 0.5;
        let cy = feed_r.y + feed_r.h * 0.36;
        p.fill_ellipse(cx, cy, 20.0, 20.0, theme.surface_elevated);
        p.stroke_ellipse(cx, cy, 20.0, 20.0, 1.0, theme.border);
        p.fluent_icon(
            RectF::new(cx - 12.0, cy - 12.0, 24.0, 24.0),
            icons::SPARKLE,
            15.0,
            white,
        );
        let hint = if !cfg.ai.is_ready() {
            s.ai_config_needed
        } else {
            s.ai_empty_hint
        };
        p.text_wrap(
            RectF::new(feed_r.x + 36.0, cy + 26.0, feed_r.w - 72.0, 48.0),
            hint,
            11.5,
            450,
            theme.text_muted,
            TextAlign::Center,
        );
    } else {
        p.push_clip(feed_r);
        let mut y = feed_r.y - scroll_y;
        let gap = 8.0;

        for (idx, msg) in messages.iter().enumerate() {
            let is_user = msg.role == "user";
            let bubble_max_w = if is_user { area.w * 0.76 } else { area.w - 2.0 };
            let text_w = bubble_max_w - 26.0;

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
            let body_h = estimate_wrapped_height(display_text, text_w, 12.0);
            let footer_h = if !is_user && !msg.text.is_empty() { 22.0 } else { 0.0 };
            let card_h = 12.0 + thought_h + body_h + footer_h;

            let bx_card = if is_user {
                area.x + area.w - bubble_max_w
            } else {
                area.x
            };
            let cr = RectF::new(bx_card, y, bubble_max_w, card_h);
            if cr.y + cr.h >= feed_r.y && cr.y <= feed_r.y + feed_r.h {
                p.fill_round_rect(
                    cr,
                    14.0,
                    if is_user {
                        Rgba::rgba8(255, 255, 255, 0.14)
                    } else {
                        Rgba::rgba8(255, 255, 255, 0.055)
                    },
                );

                let mut cy = cr.y + 7.0;
                if !is_user && !msg.thought.is_empty() {
                    let pill_r = RectF::new(cr.x + 12.0, cy, 96.0, 18.0);
                    let lbl = s.ai_thinking_label;
                    p.icon_button(pill_r, 9.0, transparent, ghost_hov, None, Action::AiToggleThought(idx), |p, br, _| {
                        p.fluent_icon(
                            RectF::new(br.x + 2.0, br.y, 14.0, br.h),
                            if msg.thought_expanded {
                                icons::CHEVRON_DOWN
                            } else {
                                icons::CHEVRON_RIGHT
                            },
                            8.5,
                            theme.text_muted,
                        );
                        p.text(
                            RectF::new(br.x + 18.0, br.y, br.w - 22.0, br.h),
                            lbl,
                            10.5,
                            500,
                            theme.text_muted,
                            TextAlign::Left,
                        );
                    });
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
                    RectF::new(cr.x + 13.0, cy, text_w, body_h),
                    display_text,
                    12.0,
                    450,
                    white,
                    TextAlign::Left,
                );
                cy += body_h;

                if !is_user && !msg.text.is_empty() {
                    let copy_r = RectF::new(cr.x + 12.0, cy, 46.0, 18.0);
                    p.pill_button(
                        copy_r,
                        s.ai_copy,
                        transparent,
                        theme.text_muted,
                        None,
                        Action::AiCopyMessage(idx),
                    );
                    if extract_first_code_block(&msg.text).is_some() {
                        let code_r = RectF::new(copy_r.x + copy_r.w + 4.0, cy, 64.0, 18.0);
                        p.pill_button(
                            code_r,
                            s.ai_copy_code,
                            transparent,
                            theme.text_secondary,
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
        let chip_w = (p.measure_text_width(lbl, 10.5, 500) + 52.0).min(area.w);
        let chip = RectF::new(area.x, input_y - 26.0, chip_w, 20.0);
        p.fill_round_rect(chip, 10.0, Rgba::rgba8(255, 255, 255, 0.11));
        p.fluent_icon(RectF::new(chip.x + 6.0, chip.y, 14.0, chip.h), icons::FILE, 10.0, white);
        p.text(
            RectF::new(chip.x + 22.0, chip.y, chip.w - 42.0, chip.h),
            lbl,
            10.5,
            500,
            white,
            TextAlign::Left,
        );
        p.icon_button(
            RectF::new(chip.x + chip.w - 19.0, chip.y + 1.0, 18.0, 18.0),
            9.0,
            transparent,
            ghost_hov,
            None,
            Action::AiClearAttachment,
            |p, br, _| p.fluent_icon(br, icons::CLOSE, 8.5, theme.text_secondary),
        );
    }

    // Floating borderless pill composer + pure-white Send circle
    let input_r = RectF::new(area.x, input_y, area.w - input_h - 8.0, input_h);
    p.fill_round_rect(input_r, input_h * 0.5, theme.surface_elevated);
    if ai_input.focused {
        p.stroke_round_rect(input_r, input_h * 0.5, 1.0, Rgba::rgba8(255, 255, 255, 0.32));
    } else {
        p.stroke_round_rect(
            input_r,
            input_h * 0.5,
            1.0,
            lerp_rgba(theme.border, Rgba::rgba8(52, 211, 153, 0.45), pt),
        );
    }
    p.hit(input_r, Action::FocusAiInput);

    let text_x = input_r.x + 16.0;
    let inner_w = input_r.w - 30.0;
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
            p.text_cursor(text_x, input_r.y + 9.0, 18.0, white);
        }
    } else {
        p.push_clip(RectF::new(text_x, input_r.y, inner_w, input_r.h));
        p.text(
            RectF::new(text_x, input_r.y, inner_w, input_r.h),
            &ai_input.text,
            12.0,
            450,
            white,
            TextAlign::Left,
        );
        if ai_input.focused && caret_visible {
            let prefix_w = p.measure_text_width(ai_input.before_cursor(), 12.0, 450);
            let cx = (text_x + prefix_w).min(input_r.x + input_r.w - 14.0);
            p.text_cursor(cx, input_r.y + 9.0, 18.0, white);
        }
        p.pop_clip();
    }

    let send_r = RectF::new(input_r.x + input_r.w + 8.0, input_y, input_h, input_h);
    if streaming {
        p.icon_button(
            send_r,
            input_h * 0.5,
            Rgba::rgba8(244, 63, 94, 0.88),
            Rgba::rgba8(244, 63, 94, 1.0),
            None,
            Action::AiStopStream,
            |p, br, _| p.fluent_icon(br, icons::STOP, 11.5, white),
        );
    } else {
        p.icon_button(
            send_r,
            input_h * 0.5,
            white,
            Rgba::rgba8(255, 255, 255, 1.0),
            None,
            Action::AiSend,
            |p, br, _| p.fluent_icon(br, icons::SEND, 13.0, obsidian),
        );
    }

    total_h
}
