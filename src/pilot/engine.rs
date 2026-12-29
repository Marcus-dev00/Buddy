//! App Pilot state machine: parses directives, waits for 1-time user confirmation,
//! executes a short UIA/vision takeover with E-Stop, and transitions into silent
//! background `PrintWindow` watching with Dynamic Island OSD alerts.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsWindow, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOWNORMAL,
};
use windows_core::{w, PCWSTR};

use crate::ai::one_shot_prompt;
use crate::config::{AiConfig, Lang};
use crate::events::{AppEvent, EventBus};
use crate::i18n;
use crate::memory::media::SelfCopyGuard;
use crate::memory::ocr;
use crate::osd::OsdKind;
use crate::pilot::capture::{
    capture_window_silent, encode_jpeg_b64, find_target_window, frame_diff_ratio, TargetWindow,
};
use crate::pilot::input::EStopGuard;
use crate::pilot::uia::{detect_high_risk_text, find_primary_input_point, try_invoke_button};
use crate::tools::search::AppIndex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PilotPlan {
    pub target_app: String,
    pub prompt: String,
    pub watch_goal: String,
    pub open_if_missing: bool,
    pub start_new_chat: bool,
    pub takeover_required: bool,
}

#[derive(Clone, Debug, Default)]
pub enum PilotStatus {
    #[default]
    Idle,
    AwaitingApproval(PilotPlan),
    Takeover {
        app: String,
        step: String,
    },
    Watching {
        app: String,
        #[allow(dead_code)]
        hwnd_raw: isize,
        #[allow(dead_code)]
        goal: String,
        checks: u32,
        last_note: String,
    },
    NeedsInput {
        app: String,
        hwnd_raw: isize,
        reason: String,
    },
    Done {
        app: String,
        hwnd_raw: isize,
        summary: String,
    },
    Stopped {
        reason: String,
    },
}

impl PilotStatus {
    pub fn is_watching(&self) -> bool {
        matches!(self, Self::Watching { .. } | Self::Takeover { .. })
    }
}

/// Parses natural Chinese/English App Pilot requests into a structured `PilotPlan`.
pub fn parse_pilot_request(raw: &str) -> PilotPlan {
    let trimmed = raw
        .trim()
        .strip_prefix("/pilot")
        .unwrap_or(raw.trim())
        .trim();

    // Watch-only mode: "盯梢 Chrome 等待..." / "watch Chrome until..."
    for prefix in ["盯梢 ", "监控 ", "watch ", "monitor "] {
        if let Some(rest) = trimmed.to_lowercase().strip_prefix(prefix) {
            let orig_rest = &trimmed[prefix.len()..];
            let (app, goal) = split_first_token(orig_rest);
            let _ = rest;
            return PilotPlan {
                target_app: app,
                prompt: String::new(),
                watch_goal: if goal.is_empty() {
                    trimmed.to_string()
                } else {
                    goal
                },
                open_if_missing: false,
                start_new_chat: false,
                takeover_required: false,
            };
        }
    }

    // "/pilot App: prompt" syntax
    if let Some(colon) = trimmed.find(':').or_else(|| trimmed.find('：')) {
        let app = trimmed[..colon].trim().to_string();
        let prompt = trimmed[colon + 1..].trim().to_string();
        if !app.is_empty() && !prompt.is_empty() {
            let app_clean = app
                .strip_prefix("打开")
                .or_else(|| app.strip_prefix("open"))
                .unwrap_or(&app)
                .trim()
                .to_string();
            return PilotPlan {
                target_app: app_clean,
                prompt: prompt.clone(),
                watch_goal: prompt,
                open_if_missing: true,
                start_new_chat: true,
                takeover_required: true,
            };
        }
    }

    // Natural form: "打开 Antigravity 帮我检查测试" / "open Antigravity and fix bug"
    for open_kw in ["打开", "open ", "launch "] {
        if let Some(after) = trimmed.strip_prefix(open_kw) {
            let (app, rest) = split_first_token(after.trim());
            let prompt = rest
                .trim_start_matches([',', '，', '并', '然', '后'])
                .trim()
                .to_string();
            return PilotPlan {
                target_app: app,
                prompt: if prompt.is_empty() {
                    trimmed.to_string()
                } else {
                    prompt.clone()
                },
                watch_goal: if prompt.is_empty() {
                    trimmed.to_string()
                } else {
                    prompt
                },
                open_if_missing: true,
                start_new_chat: true,
                takeover_required: true,
            };
        }
    }

    PilotPlan {
        target_app: "Antigravity".to_string(),
        prompt: trimmed.to_string(),
        watch_goal: trimmed.to_string(),
        open_if_missing: true,
        start_new_chat: false,
        takeover_required: true,
    }
}

fn split_first_token(s: &str) -> (String, String) {
    let t = s.trim();
    if let Some(pos) = t.find(|c: char| c.is_whitespace() || c == ',' || c == '，') {
        (t[..pos].trim().to_string(), t[pos + 1..].trim().to_string())
    } else {
        (t.to_string(), String::new())
    }
}

pub struct PilotController {
    cancel: Arc<AtomicBool>,
}

impl Default for PilotController {
    fn default() -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl PilotController {
    pub fn stop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub fn start_watch_only(
        &mut self,
        win: TargetWindow,
        goal: String,
        ai_cfg: AiConfig,
        data_dir: PathBuf,
        bus: EventBus,
        lang: Lang,
    ) {
        self.stop();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        std::thread::spawn(move || {
            silent_watch_loop(
                win.hwnd_raw,
                if win.exe_name.is_empty() { win.title } else { win.exe_name },
                goal,
                ai_cfg,
                data_dir,
                cancel,
                bus,
                lang,
            );
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_plan(
        &mut self,
        plan: PilotPlan,
        ai_cfg: AiConfig,
        app_index: AppIndex,
        clip_guard: Arc<SelfCopyGuard>,
        data_dir: PathBuf,
        bus: EventBus,
        lang: Lang,
    ) {
        self.stop();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        std::thread::spawn(move || {
            execute_plan(plan, ai_cfg, app_index, clip_guard, data_dir, cancel, bus, lang);
        });
    }
}

impl Drop for PilotController {
    fn drop(&mut self) {
        self.stop();
    }
}

fn emit_status(bus: &EventBus, status: PilotStatus) {
    bus.send(AppEvent::PilotStatusChanged(status));
}

#[allow(clippy::too_many_arguments)]
fn execute_plan(
    plan: PilotPlan,
    ai_cfg: AiConfig,
    app_index: AppIndex,
    clip_guard: Arc<SelfCopyGuard>,
    data_dir: PathBuf,
    cancel: Arc<AtomicBool>,
    bus: EventBus,
    lang: Lang,
) {
    let s = i18n::strings(lang);
    let mut estop = EStopGuard::new(cancel.clone());

    emit_status(
        &bus,
        PilotStatus::Takeover {
            app: plan.target_app.clone(),
            step: "Locating window…".into(),
        },
    );

    let mut target = find_target_window(&plan.target_app);
    if target.is_none() && plan.open_if_missing {
        if let Some(app) = app_index.search(&plan.target_app, 1).into_iter().next() {
            let mut wide: Vec<u16> = app.path.to_string_lossy().encode_utf16().collect();
            wide.push(0);
            unsafe {
                let _ = ShellExecuteW(
                    None,
                    w!("open"),
                    PCWSTR(wide.as_ptr()),
                    None,
                    None,
                    SW_SHOWNORMAL,
                );
            }
            for _ in 0..10 {
                if estop.sleep_checked(500).is_err() {
                    emit_status(&bus, PilotStatus::Stopped { reason: "E-Stop".into() });
                    return;
                }
                if let Some(found) = find_target_window(&plan.target_app) {
                    target = Some(found);
                    break;
                }
            }
        }
    }

    let Some(win) = target else {
        let msg = format!("Window not found: {}", plan.target_app);
        emit_status(&bus, PilotStatus::Stopped { reason: msg.clone() });
        bus.send(AppEvent::Osd(OsdKind::Toast {
            title: s.pilot_stopped.to_string(),
            subtitle: msg,
        }));
        return;
    };

    if plan.takeover_required && !plan.prompt.is_empty() {
        let hwnd = HWND(win.hwnd_raw as *mut _);
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
        if let Err(reason) = estop.sleep_checked(350) {
            emit_status(&bus, PilotStatus::Stopped { reason });
            return;
        }

        // Safety gate before sending any input.
        if let Some(frame) = capture_window_silent(hwnd) {
            if let Ok(txt) = ocr::run_ocr_on_bgra(&frame) {
                if let Some(risk) = detect_high_risk_text(&txt) {
                    emit_status(
                        &bus,
                        PilotStatus::NeedsInput {
                            app: plan.target_app.clone(),
                            hwnd_raw: win.hwnd_raw,
                            reason: format!("{} ({risk})", s.pilot_risk_paused),
                        },
                    );
                    bus.send(AppEvent::Osd(OsdKind::Toast {
                        title: s.pilot_needs_input.to_string(),
                        subtitle: s.pilot_risk_paused.to_string(),
                    }));
                    return;
                }
            }
        }

        if plan.start_new_chat {
            emit_status(
                &bus,
                PilotStatus::Takeover {
                    app: plan.target_app.clone(),
                    step: "Starting new chat…".into(),
                },
            );
            if let Some((bx, by)) = try_invoke_button(hwnd, &["new chat", "new conversation", "新建对话", "新对话"]) {
                if bx >= 0 && by >= 0 {
                    if let Err(reason) = estop.click_at(bx, by) {
                        emit_status(&bus, PilotStatus::Stopped { reason });
                        return;
                    }
                }
                let _ = estop.sleep_checked(250);
            }
        }

        emit_status(
            &bus,
            PilotStatus::Takeover {
                app: plan.target_app.clone(),
                step: "Sending prompt…".into(),
            },
        );

        let input_pt = find_primary_input_point(hwnd).or_else(|| {
            if ai_cfg.is_ready() {
                let frame = capture_window_silent(hwnd)?;
                let b64 = encode_jpeg_b64(&frame, &data_dir, 960)?;
                let reply = one_shot_prompt(
                    &ai_cfg,
                    "Locate the main chat message input box. Reply ONLY as x,y normalized 0..1000 (example: 500,900).",
                    "Where is the text input box?",
                    Some(&b64),
                    &cancel,
                )
                .ok()?;
                parse_norm_xy(&reply, hwnd)
            } else {
                None
            }
        }).or_else(|| {
            // Safe bottom-center fallback inside target window.
            let mut rc = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok() {
                Some(((rc.left + rc.right) / 2, rc.bottom - 72))
            } else {
                None
            }
        });

        if let Some((ix, iy)) = input_pt {
            if let Err(reason) = estop.click_at(ix, iy) {
                emit_status(&bus, PilotStatus::Stopped { reason });
                return;
            }
            if let Err(reason) = estop.sleep_checked(120) {
                emit_status(&bus, PilotStatus::Stopped { reason });
                return;
            }
            if let Err(reason) = estop.paste_text(&plan.prompt, &clip_guard) {
                emit_status(&bus, PilotStatus::Stopped { reason });
                return;
            }
            if let Err(reason) = estop.sleep_checked(120) {
                emit_status(&bus, PilotStatus::Stopped { reason });
                return;
            }
            if let Err(reason) = estop.press_key(VK_RETURN) {
                emit_status(&bus, PilotStatus::Stopped { reason });
                return;
            }
        }
    }

    // Hand control straight back to user and watch silently in the background!
    silent_watch_loop(
        win.hwnd_raw,
        plan.target_app,
        plan.watch_goal,
        ai_cfg,
        data_dir,
        cancel,
        bus,
        lang,
    );
}

fn parse_norm_xy(reply: &str, hwnd: HWND) -> Option<(i32, i32)> {
    let nums: Vec<i32> = reply
        .split(|c: char| !c.is_ascii_digit())
        .filter(|t| !t.is_empty())
        .filter_map(|t| t.parse::<i32>().ok())
        .take(2)
        .collect();
    if nums.len() != 2 || nums[0] > 1000 || nums[1] > 1000 {
        return None;
    }
    let mut rc = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rc).ok()? };
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    Some((rc.left + (w * nums[0]) / 1000, rc.top + (h * nums[1]) / 1000))
}

#[allow(clippy::too_many_arguments)]
fn silent_watch_loop(
    hwnd_raw: isize,
    app_label: String,
    goal: String,
    ai_cfg: AiConfig,
    data_dir: PathBuf,
    cancel: Arc<AtomicBool>,
    bus: EventBus,
    lang: Lang,
) {
    let s = i18n::strings(lang);
    let hwnd = HWND(hwnd_raw as *mut _);
    let mut prev_frame = capture_window_silent(hwnd);
    let mut checks = 0u32;
    let mut saw_activity = false;
    let mut stable_streak = 0u32;

    emit_status(
        &bus,
        PilotStatus::Watching {
            app: app_label.clone(),
            hwnd_raw,
            goal: goal.clone(),
            checks: 0,
            last_note: "Observing silently…".into(),
        },
    );

    loop {
        for _ in 0..25 {
            if cancel.load(Ordering::Acquire) {
                emit_status(&bus, PilotStatus::Stopped { reason: s.pilot_stopped.to_string() });
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }

        if !unsafe { IsWindow(Some(hwnd)).as_bool() } {
            emit_status(
                &bus,
                PilotStatus::Done {
                    app: app_label.clone(),
                    hwnd_raw,
                    summary: "Window closed".into(),
                },
            );
            return;
        }

        let Some(frame) = capture_window_silent(hwnd) else {
            continue;
        };
        checks = checks.saturating_add(1);
        let diff = prev_frame
            .as_ref()
            .map(|p| frame_diff_ratio(p, &frame))
            .unwrap_or(0.0);
        prev_frame = Some(frame.clone());

        if diff >= 0.015 {
            saw_activity = true;
            stable_streak = 0;
        } else {
            stable_streak = stable_streak.saturating_add(1);
        }

        let ocr_text = ocr::run_ocr_on_bgra(&frame).unwrap_or_default();
        if let Some(risk) = detect_high_risk_text(&ocr_text) {
            emit_status(
                &bus,
                PilotStatus::NeedsInput {
                    app: app_label.clone(),
                    hwnd_raw,
                    reason: format!("{} ({risk})", s.pilot_risk_paused),
                },
            );
            bus.send(AppEvent::Osd(OsdKind::Toast {
                title: s.pilot_needs_input.to_string(),
                subtitle: s.pilot_risk_paused.to_string(),
            }));
            return;
        }

        // Only query the LLM when settled after activity (or every 4th check) to keep costs near zero.
        let should_eval = (saw_activity && stable_streak >= 2) || (checks >= 4 && checks % 4 == 0);
        if should_eval && ai_cfg.is_ready() {
            let excerpt: String = ocr_text.chars().take(1200).collect();
            let prompt = format!(
                "Goal: {goal}\nApp: {app_label}\nVisible text excerpt:\n{excerpt}\n\n\
                 Reply strictly with ONE line:\n\
                 - WORKING: <short status>\n\
                 - NEEDS_INPUT: <what user needs to approve/enter>\n\
                 - DONE: <short completion summary>"
            );
            let b64 = encode_jpeg_b64(&frame, &data_dir, 960);
            let pilot_sys = crate::ai::prompts::compose_pilot_system_prompt(&data_dir);
            if let Ok(reply) = one_shot_prompt(
                &ai_cfg,
                &pilot_sys,
                &prompt,
                b64.as_deref(),
                &cancel,
            ) {
                let first = reply.lines().next().unwrap_or("").trim();
                if let Some(rest) = first.strip_prefix("DONE:") {
                    let summary = rest.trim().to_string();
                    emit_status(
                        &bus,
                        PilotStatus::Done {
                            app: app_label.clone(),
                            hwnd_raw,
                            summary: summary.clone(),
                        },
                    );
                    bus.send(AppEvent::Osd(OsdKind::Toast {
                        title: format!("{app_label} · {}", s.pilot_done),
                        subtitle: summary,
                    }));
                    return;
                }
                if let Some(rest) = first.strip_prefix("NEEDS_INPUT:") {
                    let reason = rest.trim().to_string();
                    emit_status(
                        &bus,
                        PilotStatus::NeedsInput {
                            app: app_label.clone(),
                            hwnd_raw,
                            reason: reason.clone(),
                        },
                    );
                    bus.send(AppEvent::Osd(OsdKind::Toast {
                        title: format!("{app_label} · {}", s.pilot_needs_input),
                        subtitle: reason,
                    }));
                    return;
                }
                emit_status(
                    &bus,
                    PilotStatus::Watching {
                        app: app_label.clone(),
                        hwnd_raw,
                        goal: goal.clone(),
                        checks,
                        last_note: first.strip_prefix("WORKING:").unwrap_or(first).trim().to_string(),
                    },
                );
                continue;
            }
        }

        let note = if saw_activity && stable_streak >= 2 {
            "Idle after activity"
        } else if diff >= 0.015 {
            "Screen updating…"
        } else {
            "Observing silently…"
        };
        emit_status(
            &bus,
            PilotStatus::Watching {
                app: app_label.clone(),
                hwnd_raw,
                goal: goal.clone(),
                checks,
                last_note: note.to_string(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pilot_directives_cleanly() {
        let p1 = parse_pilot_request("打开 Antigravity 帮我跑测试");
        assert_eq!(p1.target_app, "Antigravity");
        assert!(p1.takeover_required);
        assert!(p1.open_if_missing);

        let p2 = parse_pilot_request("/pilot Code: fix warnings");
        assert_eq!(p2.target_app, "Code");
        assert_eq!(p2.prompt, "fix warnings");
        assert!(p2.takeover_required);

        let p3 = parse_pilot_request("盯梢 Chrome 等待下载完成");
        assert_eq!(p3.target_app, "Chrome");
        assert!(!p3.takeover_required);
    }
}
