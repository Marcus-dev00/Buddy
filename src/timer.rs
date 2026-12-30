//! Lightweight Live Activities Focus / Pomodoro Timer state machine + native system chime.

use std::time::Instant;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
use windows_core::w;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimerKind {
    #[default]
    Focus,
    Break,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimerPhase {
    #[default]
    Idle,
    Running,
    Paused,
    Finished,
}

#[derive(Clone, Debug)]
pub struct FocusTimer {
    pub phase: TimerPhase,
    pub kind: TimerKind,
    pub total_secs: u32,
    pub remaining_secs: u32,
    pub last_focus_mins: u32,
    pub custom_mins: u32,
    last_tick: Option<Instant>,
    carry_ms: u32,
}

impl Default for FocusTimer {
    fn default() -> Self {
        Self {
            phase: TimerPhase::Idle,
            kind: TimerKind::Focus,
            total_secs: 25 * 60,
            remaining_secs: 0,
            last_focus_mins: 25,
            custom_mins: 25,
            last_tick: None,
            carry_ms: 0,
        }
    }
}

impl FocusTimer {
    pub fn start(&mut self, mins: u32, kind: TimerKind) {
        let clamped = mins.clamp(1, 180);
        if kind == TimerKind::Focus {
            self.last_focus_mins = clamped;
        }
        self.kind = kind;
        self.phase = TimerPhase::Running;
        self.total_secs = clamped * 60;
        self.remaining_secs = self.total_secs;
        self.last_tick = Some(Instant::now());
        self.carry_ms = 0;
    }

    pub fn adjust_custom(&mut self, dir: i32) {
        let next = if dir > 0 {
            if self.custom_mins < 10 {
                self.custom_mins + 1
            } else {
                self.custom_mins + 5
            }
        } else if dir < 0 {
            if self.custom_mins <= 10 {
                self.custom_mins.saturating_sub(1)
            } else {
                self.custom_mins.saturating_sub(5)
            }
        } else {
            self.custom_mins
        };
        self.custom_mins = next.clamp(1, 180);
    }

    pub fn toggle_pause(&mut self) {
        match self.phase {
            TimerPhase::Running => {
                self.phase = TimerPhase::Paused;
                self.last_tick = None;
            }
            TimerPhase::Paused => {
                self.phase = TimerPhase::Running;
                self.last_tick = Some(Instant::now());
            }
            _ => {}
        }
    }

    pub fn add_minute(&mut self) {
        if self.is_live() {
            self.remaining_secs = self.remaining_secs.saturating_add(60);
            self.total_secs = self.total_secs.max(self.remaining_secs);
        }
    }

    pub fn cancel(&mut self) {
        self.phase = TimerPhase::Idle;
        self.remaining_secs = 0;
        self.last_tick = None;
        self.carry_ms = 0;
    }

    pub fn dismiss_finished(&mut self) {
        if self.phase == TimerPhase::Finished {
            self.cancel();
        }
    }

    /// Advances the countdown clock using monotonic `Instant`.
    /// Returns `(second_changed, just_finished)`.
    pub fn tick(&mut self, now: Instant) -> (bool, bool) {
        if self.phase != TimerPhase::Running {
            return (false, false);
        }
        let Some(prev) = self.last_tick else {
            self.last_tick = Some(now);
            return (false, false);
        };
        let elapsed_ms = now.saturating_duration_since(prev).as_millis() as u32;
        self.last_tick = Some(now);
        self.carry_ms = self.carry_ms.saturating_add(elapsed_ms);
        let secs = self.carry_ms / 1000;
        if secs == 0 {
            return (false, false);
        }
        self.carry_ms %= 1000;
        if secs >= self.remaining_secs {
            self.remaining_secs = 0;
            self.phase = TimerPhase::Finished;
            self.last_tick = None;
            self.carry_ms = 0;
            (true, true)
        } else {
            self.remaining_secs -= secs;
            (true, false)
        }
    }

    pub fn is_live(&self) -> bool {
        matches!(self.phase, TimerPhase::Running | TimerPhase::Paused)
    }

    pub fn is_finished(&self) -> bool {
        self.phase == TimerPhase::Finished
    }

    pub fn progress(&self) -> f32 {
        if self.total_secs == 0 {
            0.0
        } else {
            (self.remaining_secs as f32 / self.total_secs as f32).clamp(0.0, 1.0)
        }
    }

    pub fn format_remaining(&self) -> String {
        if self.remaining_secs >= 3600 {
            let h = self.remaining_secs / 3600;
            let m = (self.remaining_secs % 3600) / 60;
            let s = self.remaining_secs % 60;
            format!("{h}:{m:02}:{s:02}")
        } else {
            let m = self.remaining_secs / 60;
            let s = self.remaining_secs % 60;
            format!("{m:02}:{s:02}")
        }
    }
}

/// Plays a gentle non-blocking Windows notification chime when the timer finishes.
pub fn play_timer_chime() {
    unsafe {
        let flags = SND_ALIAS | SND_ASYNC | SND_NODEFAULT;
        if !PlaySoundW(w!("Notification.Default"), None, flags).as_bool() {
            let _ = PlaySoundW(w!("SystemNotification"), None, flags);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn focus_timer_lifecycle_pause_add_and_finish() {
        let mut t = FocusTimer::default();
        assert!(!t.is_live());
        assert!(!t.is_finished());

        t.start(1, TimerKind::Focus);
        assert!(t.is_live());
        assert_eq!(t.remaining_secs, 60);
        assert_eq!(t.format_remaining(), "01:00");
        assert_eq!(t.last_focus_mins, 1);

        t.add_minute();
        assert_eq!(t.remaining_secs, 120);
        assert_eq!(t.total_secs, 120);

        let base = t.last_tick.unwrap();
        assert_eq!(t.tick(base + Duration::from_millis(500)), (false, false));
        assert_eq!(t.tick(base + Duration::from_millis(2000)), (true, false));
        assert_eq!(t.remaining_secs, 118);

        t.toggle_pause();
        assert_eq!(t.phase, TimerPhase::Paused);
        assert_eq!(t.tick(base + Duration::from_secs(10)), (false, false));
        assert_eq!(t.remaining_secs, 118);

        t.toggle_pause();
        let resumed = t.last_tick.unwrap();
        assert_eq!(t.tick(resumed + Duration::from_secs(120)), (true, true));
        assert!(t.is_finished());
        assert!(!t.is_live());
        assert_eq!(t.format_remaining(), "00:00");

        t.dismiss_finished();
        assert_eq!(t.phase, TimerPhase::Idle);
    }

    #[test]
    fn focus_timer_custom_step_and_hour_format() {
        let mut t = FocusTimer::default();
        t.custom_mins = 9;
        t.adjust_custom(1);
        assert_eq!(t.custom_mins, 10);
        t.adjust_custom(1);
        assert_eq!(t.custom_mins, 15);
        t.adjust_custom(-1);
        assert_eq!(t.custom_mins, 10);
        t.adjust_custom(-1);
        assert_eq!(t.custom_mins, 9);

        t.start(65, TimerKind::Focus);
        assert_eq!(t.format_remaining(), "1:05:00");
    }
}
