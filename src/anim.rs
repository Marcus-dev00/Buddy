//! Disney 12-Principles spring physics & choreography engine for Buddy v2.
//!
//! Principles implemented:
//! 01 Squash & Stretch   — volume-preserving shell, eyes, rhythm jelly bounce, tab droplet stretch
//! 02 Anticipation       — brief crouch before expand / inward gather before collapse / pre-blink widen
//! 03 Staging            — content fades and settles gently behind the expanding shell
//! 04 Pose-to-Pose       — crisp spring-driven keyframes between IslandMode shapes & tab indices
//! 05 Follow Through     — outer eye neon aura lags behind core; inner content trails shell by ~45ms
//! 06 Slow In / Slow Out — second-order damped harmonic oscillator (natural ease-in/out + overshoot)
//! 07 Arcs               — curved orbital eye tracking path & sine-arc sleeping zZ float
//! 08 Secondary Action   — animated equalizer bars, emerald watch halo pulse, specular highlight shift
//! 09 Timing             — distinct speed/mass per MotionProfile (Bouncy / Smooth / Reduced)
//! 10 Exaggeration       — drag-hover excitement widen, Mute/Error horizontal micro-shake
//! 11 Solid Drawing      — paired with Painter::glass_rim top specular & bottom inner depth
//! 12 Appeal             — warm organic spring blinks, joyful hover response, 0% idle CPU
//!
//! When every spring settles and no ambient visual is active, `desired_cadence()` returns
//! `AnimCadence::Idle` so the UI timer stops completely (0.0% idle CPU).

use crate::config::MotionProfile;
use crate::presence::{IslandShape, RectF, CANVAS_W};

/// Second-order damped harmonic oscillator (`x'' + 2ζωx' + ω²(x - target) = 0`).
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub pos: f32,
    pub vel: f32,
    pub target: f32,
}

impl Spring {
    pub const fn new(value: f32) -> Self {
        Self {
            pos: value,
            vel: 0.0,
            target: value,
        }
    }

    pub fn snap(&mut self, value: f32) {
        self.pos = value;
        self.vel = 0.0;
        self.target = value;
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn impulse(&mut self, dv: f32) {
        self.vel += dv;
    }

    /// Advances the spring using sub-stepped semi-implicit Euler for unconditional stability.
    pub fn step(&mut self, dt: f32, omega: f32, zeta: f32) {
        let clamped_dt = dt.clamp(0.0, 0.033);
        if clamped_dt <= 0.0 {
            return;
        }
        let steps = 2usize;
        let h = clamped_dt / steps as f32;
        let omega2 = omega * omega;
        let damp = 2.0 * zeta * omega;
        for _ in 0..steps {
            let accel = -omega2 * (self.pos - self.target) - damp * self.vel;
            self.vel += accel * h;
            self.pos += self.vel * h;
        }
    }

    pub fn is_settled(&self, eps_pos: f32, eps_vel: f32) -> bool {
        (self.pos - self.target).abs() <= eps_pos && self.vel.abs() <= eps_vel
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimCadence {
    Idle,
    Ambient8Hz,
    Fast60Hz,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnticipationKind {
    None,
    ExpandCrouch,
    CollapseGather,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlinkPhase {
    Open,
    PreWiden,
    Squish,
    Rebound,
}

pub struct IslandAnimator {
    // Shell geometry (01 Squash & Stretch, 04 Pose-to-Pose, 06 Slow In/Out)
    pub shell_w: Spring,
    pub shell_h: Spring,
    pub shell_y: Spring,
    pub shell_r: Spring,
    canvas_w: f32,
    final_shape: IslandShape,

    // 02 Anticipation before expand/collapse
    anticipation: AnticipationKind,
    anticipation_timer: f32,

    // 03 Staging & 05 Follow Through for expanded panel content
    pub content_alpha: Spring,
    pub content_offset_y: Spring,
    pub content_scale: Spring,

    // 01 Liquid tab droplet + slide overlap
    pub tab_pill_idx: Spring,
    pub tab_slide_x: Spring,

    // 05 Follow-through 3-layer parallax eyes + 07 Arcs
    pub eye_dx: Spring,
    pub eye_dy: Spring,
    pub aura_dx: Spring,
    pub aura_dy: Spring,
    pub drag_excite: Spring,

    // 01 Spring blink choreography
    blink_phase: BlinkPhase,
    blink_timer: f32,
    pub blink_scale_y: Spring,
    pub blink_scale_x: Spring,

    // 01 Rhythm jelly bounce
    pub rhythm_smooth: Spring,

    // 10 Exaggeration micro-shake (Mute / Error OSD)
    pub shake_x: Spring,

    // 08 Secondary Action clock phase (equalizer, watch pulse, zZ arc)
    pub clock_phase: f32,
    profile: MotionProfile,
}

impl IslandAnimator {
    pub fn new(initial: IslandShape, profile: MotionProfile) -> Self {
        Self {
            shell_w: Spring::new(initial.rect.w),
            shell_h: Spring::new(initial.rect.h),
            shell_y: Spring::new(initial.rect.y),
            shell_r: Spring::new(initial.radius),
            canvas_w: CANVAS_W,
            final_shape: initial,
            anticipation: AnticipationKind::None,
            anticipation_timer: 0.0,
            content_alpha: Spring::new(1.0),
            content_offset_y: Spring::new(0.0),
            content_scale: Spring::new(1.0),
            tab_pill_idx: Spring::new(0.0),
            tab_slide_x: Spring::new(0.0),
            eye_dx: Spring::new(0.0),
            eye_dy: Spring::new(0.0),
            aura_dx: Spring::new(0.0),
            aura_dy: Spring::new(0.0),
            drag_excite: Spring::new(0.0),
            blink_phase: BlinkPhase::Open,
            blink_timer: 0.0,
            blink_scale_y: Spring::new(1.0),
            blink_scale_x: Spring::new(1.0),
            rhythm_smooth: Spring::new(0.0),
            shake_x: Spring::new(0.0),
            clock_phase: 0.0,
            profile,
        }
    }

    pub fn set_profile(&mut self, profile: MotionProfile) {
        self.profile = profile;
        if profile == MotionProfile::Reduced {
            self.anticipation = AnticipationKind::None;
            self.shake_x.snap(0.0);
        }
    }

    #[allow(dead_code)]
    pub fn profile(&self) -> MotionProfile {
        self.profile
    }

    pub fn transition_to(&mut self, next: IslandShape, animate: bool, is_osd_pop: bool) {
        let prev_h = self.final_shape.rect.h;
        self.final_shape = next;

        if !animate || self.profile == MotionProfile::Reduced {
            self.anticipation = AnticipationKind::None;
            self.shell_w.snap(next.rect.w);
            self.shell_h.snap(next.rect.h);
            self.shell_y.snap(next.rect.y);
            self.shell_r.snap(next.radius);
            self.content_alpha.snap(1.0);
            self.content_offset_y.snap(0.0);
            self.content_scale.snap(1.0);
            return;
        }

        let expanding = next.rect.h > prev_h + 100.0;
        let collapsing = prev_h > next.rect.h + 100.0;

        if self.profile == MotionProfile::Bouncy && expanding {
            // 02 Anticipation: brief crouch before springing open!
            self.anticipation = AnticipationKind::ExpandCrouch;
            self.anticipation_timer = 0.048;
            self.shell_w.set_target(self.shell_w.pos + 12.0);
            self.shell_h.set_target((self.shell_h.pos - 3.5).max(8.0));
            self.shell_y.set_target(self.shell_y.pos + 2.5);
            self.content_alpha.snap(0.0);
            self.content_offset_y.snap(-14.0);
            self.content_scale.snap(0.95);
        } else if self.profile == MotionProfile::Bouncy && collapsing {
            // 02 Anticipation: brief gather inward before collapsing home
            self.anticipation = AnticipationKind::CollapseGather;
            self.anticipation_timer = 0.032;
            self.shell_w.set_target(self.shell_w.pos + 8.0);
            self.shell_h.set_target(self.shell_h.pos - 6.0);
            self.content_alpha.set_target(0.0);
            self.content_offset_y.set_target(-8.0);
            self.content_scale.set_target(0.96);
        } else {
            self.anticipation = AnticipationKind::None;
            self.shell_w.set_target(next.rect.w);
            self.shell_h.set_target(next.rect.h);
            self.shell_y.set_target(next.rect.y);
            self.shell_r.set_target(next.radius);
            if expanding {
                self.content_alpha.snap(0.15);
                self.content_offset_y.snap(-10.0);
                self.content_scale.snap(0.97);
                self.content_alpha.set_target(1.0);
                self.content_offset_y.set_target(0.0);
                self.content_scale.set_target(1.0);
            } else {
                self.content_alpha.set_target(1.0);
                self.content_offset_y.set_target(0.0);
                self.content_scale.set_target(1.0);
            }
            if is_osd_pop && self.profile == MotionProfile::Bouncy {
                self.shell_y.impulse(190.0);
                self.shell_h.impulse(120.0);
                self.shell_w.impulse(160.0);
            }
        }
    }

    pub fn select_tab(&mut self, index: usize) {
        let target = index as f32;
        if (target - self.tab_pill_idx.target).abs() < 0.01 {
            return;
        }
        let dir = if target > self.tab_pill_idx.target { 1.0 } else { -1.0 };
        if self.profile == MotionProfile::Reduced {
            self.tab_pill_idx.snap(target);
            self.tab_slide_x.snap(0.0);
            return;
        }
        self.tab_pill_idx.set_target(target);
        let slide = if self.profile == MotionProfile::Bouncy { 22.0 } else { 10.0 };
        self.tab_slide_x.snap(dir * slide);
        self.tab_slide_x.set_target(0.0);
        self.content_alpha.snap(if self.profile == MotionProfile::Bouncy { 0.45 } else { 0.72 });
        self.content_alpha.set_target(1.0);
    }

    pub fn set_eye_target(&mut self, dx: f32, dy: f32) {
        let cx = dx.clamp(-1.0, 1.0);
        let cy = dy.clamp(-1.0, 1.0);
        if self.profile == MotionProfile::Reduced {
            self.eye_dx.snap(cx);
            self.eye_dy.snap(cy);
            self.aura_dx.snap(cx);
            self.aura_dy.snap(cy);
            return;
        }
        self.eye_dx.set_target(cx);
        self.eye_dy.set_target(cy);
        self.aura_dx.set_target(cx);
        self.aura_dy.set_target(cy);
    }

    pub fn set_drag_excited(&mut self, excited: bool) {
        self.drag_excite.set_target(if excited { 1.0 } else { 0.0 });
        if excited && self.profile == MotionProfile::Bouncy {
            self.eye_dy.set_target(0.85);
            self.aura_dy.set_target(0.85);
            self.shell_h.impulse(140.0);
        }
    }

    pub fn trigger_blink(&mut self) {
        if self.profile == MotionProfile::Reduced {
            return;
        }
        if self.blink_phase == BlinkPhase::Open {
            if self.profile == MotionProfile::Bouncy {
                // 02 Anticipation: widen slightly before squishing shut
                self.blink_phase = BlinkPhase::PreWiden;
                self.blink_timer = 0.032;
                self.blink_scale_y.set_target(1.10);
                self.blink_scale_x.set_target(0.95);
            } else {
                self.blink_phase = BlinkPhase::Squish;
                self.blink_timer = 0.085;
                self.blink_scale_y.set_target(0.14);
                self.blink_scale_x.set_target(1.12);
            }
        }
    }

    /// 10 Exaggeration: crisp damped horizontal shake on Mute or Error toast.
    pub fn trigger_shake(&mut self) {
        if self.profile == MotionProfile::Reduced {
            return;
        }
        let mag = if self.profile == MotionProfile::Bouncy { 320.0 } else { 140.0 };
        self.shake_x.impulse(mag);
    }

    /// Returns the active shell shape including volume-preserving Squash & Stretch.
    pub fn current_shape(&self) -> IslandShape {
        let base_w = self.shell_w.pos.max(20.0);
        let base_h = self.shell_h.pos.max(2.0);
        let stretch = if self.profile == MotionProfile::Bouncy && base_h >= 12.0 {
            (-self.shell_h.vel * 0.020).clamp(-16.0, 16.0)
        } else {
            0.0
        };
        let w = (base_w + stretch).clamp(24.0, self.canvas_w - 8.0);
        let h = base_h;
        let x = ((self.canvas_w - w) * 0.5).round();
        let y = self.shell_y.pos;
        let r = self.shell_r.pos.clamp(2.0, (h * 0.5).max(2.0));
        IslandShape {
            rect: RectF::new(x, y, w, h),
            radius: r,
        }
    }

    /// Advances all active springs and choreography timers.
    pub fn tick(
        &mut self,
        dt: f32,
        rhythm_target: f32,
        music_playing: bool,
        pilot_watching: bool,
        is_sleeping: bool,
    ) {
        let clamped_dt = dt.clamp(0.001, 0.033);
        if music_playing || pilot_watching || is_sleeping {
            self.clock_phase += clamped_dt;
            if self.clock_phase > 1000.0 {
                self.clock_phase -= 1000.0;
            }
        }

        // Advance 02 Anticipation before releasing to final target
        if self.anticipation != AnticipationKind::None {
            self.anticipation_timer -= clamped_dt;
            if self.anticipation_timer <= 0.0 {
                let was_expand = self.anticipation == AnticipationKind::ExpandCrouch;
                self.anticipation = AnticipationKind::None;
                self.shell_w.set_target(self.final_shape.rect.w);
                self.shell_h.set_target(self.final_shape.rect.h);
                self.shell_y.set_target(self.final_shape.rect.y);
                self.shell_r.set_target(self.final_shape.radius);
                if was_expand {
                    // Launch impulse for juicy pop
                    self.shell_w.impulse(220.0);
                    self.shell_h.impulse(320.0);
                    self.content_alpha.set_target(1.0);
                    self.content_offset_y.set_target(0.0);
                    self.content_scale.set_target(1.0);
                }
            }
        }

        // Advance spring blink state machine
        match self.blink_phase {
            BlinkPhase::Open => {}
            BlinkPhase::PreWiden => {
                self.blink_timer -= clamped_dt;
                if self.blink_timer <= 0.0 {
                    self.blink_phase = BlinkPhase::Squish;
                    self.blink_timer = 0.092;
                    self.blink_scale_y.set_target(0.14);
                    self.blink_scale_x.set_target(1.26);
                }
            }
            BlinkPhase::Squish => {
                self.blink_timer -= clamped_dt;
                if self.blink_timer <= 0.0 {
                    self.blink_phase = BlinkPhase::Rebound;
                    self.blink_timer = 0.14;
                    self.blink_scale_y.set_target(1.0);
                    self.blink_scale_x.set_target(1.0);
                    if self.profile == MotionProfile::Bouncy {
                        self.blink_scale_y.impulse(3.2);
                        self.blink_scale_x.impulse(-1.4);
                    }
                }
            }
            BlinkPhase::Rebound => {
                self.blink_timer -= clamped_dt;
                if self.blink_timer <= 0.0 {
                    self.blink_phase = BlinkPhase::Open;
                }
            }
        }

        // 09 Timing presets by MotionProfile
        let (sh_w, sh_z, tab_w, tab_z, ct_w, ct_z, ec_w, ec_z, ea_w, ea_z) = match self.profile {
            MotionProfile::Bouncy => (20.5, 0.62, 26.0, 0.66, 18.0, 0.72, 20.0, 0.70, 10.5, 0.76),
            MotionProfile::Smooth => (22.0, 0.88, 24.0, 0.90, 22.0, 0.92, 18.0, 0.88, 12.5, 0.90),
            MotionProfile::Reduced => (46.0, 1.0, 46.0, 1.0, 46.0, 1.0, 46.0, 1.0, 46.0, 1.0),
        };

        self.shell_w.step(clamped_dt, sh_w, sh_z);
        self.shell_h.step(clamped_dt, sh_w, sh_z);
        self.shell_y.step(clamped_dt, sh_w, sh_z);
        self.shell_r.step(clamped_dt, sh_w, sh_z);

        self.content_alpha.step(clamped_dt, ct_w, ct_z);
        self.content_offset_y.step(clamped_dt, ct_w, ct_z);
        self.content_scale.step(clamped_dt, ct_w, ct_z);

        self.tab_pill_idx.step(clamped_dt, tab_w, tab_z);
        self.tab_slide_x.step(clamped_dt, tab_w * 0.85, tab_z);

        self.eye_dx.step(clamped_dt, ec_w, ec_z);
        self.eye_dy.step(clamped_dt, ec_w, ec_z);
        self.aura_dx.step(clamped_dt, ea_w, ea_z);
        self.aura_dy.step(clamped_dt, ea_w, ea_z);
        self.drag_excite.step(clamped_dt, 18.0, 0.65);

        self.blink_scale_y.step(clamped_dt, 28.0, 0.58);
        self.blink_scale_x.step(clamped_dt, 28.0, 0.58);

        self.rhythm_smooth.set_target(rhythm_target.clamp(0.0, 1.0));
        self.rhythm_smooth.step(clamped_dt, 24.0, 0.68);

        self.shake_x.step(clamped_dt, 34.0, 0.36);

        // Snap microscopic residuals so resting frames are razor-crisp.
        if self.anticipation == AnticipationKind::None && self.shell_settled() {
            self.shell_w.snap(self.final_shape.rect.w);
            self.shell_h.snap(self.final_shape.rect.h);
            self.shell_y.snap(self.final_shape.rect.y);
            self.shell_r.snap(self.final_shape.radius);
        }
        if self.shake_x.is_settled(0.15, 0.8) {
            self.shake_x.snap(0.0);
        }
    }

    fn shell_settled(&self) -> bool {
        self.shell_w.is_settled(0.15, 0.5)
            && self.shell_h.is_settled(0.15, 0.5)
            && self.shell_y.is_settled(0.15, 0.5)
            && self.shell_r.is_settled(0.15, 0.5)
    }

    /// Determines the minimum timer cadence needed right now (drops to `Idle` for 0% CPU!).
    pub fn desired_cadence(
        &self,
        music_playing: bool,
        show_equalizer: bool,
        pilot_watching: bool,
        is_sleeping: bool,
    ) -> AnimCadence {
        let active_motion = self.anticipation != AnticipationKind::None
            || self.blink_phase != BlinkPhase::Open
            || !self.shell_settled()
            || !self.content_alpha.is_settled(0.008, 0.05)
            || !self.content_offset_y.is_settled(0.15, 0.5)
            || !self.content_scale.is_settled(0.004, 0.02)
            || !self.tab_pill_idx.is_settled(0.006, 0.04)
            || !self.tab_slide_x.is_settled(0.15, 0.5)
            || !self.eye_dx.is_settled(0.008, 0.04)
            || !self.eye_dy.is_settled(0.008, 0.04)
            || !self.aura_dx.is_settled(0.008, 0.04)
            || !self.aura_dy.is_settled(0.008, 0.04)
            || !self.drag_excite.is_settled(0.01, 0.05)
            || !self.blink_scale_y.is_settled(0.008, 0.04)
            || !self.blink_scale_x.is_settled(0.008, 0.04)
            || !self.rhythm_smooth.is_settled(0.01, 0.05)
            || !self.shake_x.is_settled(0.15, 0.8);

        if active_motion || (music_playing && show_equalizer) {
            return AnimCadence::Fast60Hz;
        }
        if pilot_watching || is_sleeping {
            return AnimCadence::Ambient8Hz;
        }
        AnimCadence::Idle
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::IdleFace;
    use crate::presence::{target_shape, IslandMode};

    #[test]
    fn spring_converges_and_bouncy_overshoots_more_than_reduced() {
        let mut bouncy = Spring::new(0.0);
        bouncy.set_target(100.0);
        let mut max_bouncy = 0.0f32;
        for _ in 0..80 {
            bouncy.step(1.0 / 60.0, 20.5, 0.62);
            max_bouncy = max_bouncy.max(bouncy.pos);
        }
        assert!(max_bouncy > 103.0, "bouncy spring should overshoot, got {max_bouncy}");
        assert!((bouncy.pos - 100.0).abs() < 0.5);

        let mut reduced = Spring::new(0.0);
        reduced.set_target(100.0);
        let mut max_reduced = 0.0f32;
        for _ in 0..40 {
            reduced.step(1.0 / 60.0, 46.0, 1.0);
            max_reduced = max_reduced.max(reduced.pos);
        }
        assert!(max_reduced <= 100.2, "reduced spring should not overshoot, got {max_reduced}");
    }

    #[test]
    fn animator_runs_anticipation_then_settles_to_idle_cpu() {
        let collapsed = target_shape(IslandMode::Collapsed, IdleFace::Tool, false, false, CANVAS_W);
        let expanded = target_shape(IslandMode::Expanded, IdleFace::Tool, false, false, CANVAS_W);
        let mut anim = IslandAnimator::new(collapsed, MotionProfile::Bouncy);

        anim.transition_to(expanded, true, false);
        assert_eq!(anim.anticipation, AnticipationKind::ExpandCrouch);
        assert_eq!(anim.desired_cadence(false, false, false, false), AnimCadence::Fast60Hz);

        // After 60ms anticipation releases to full expanded target
        for _ in 0..4 {
            anim.tick(0.016, 0.0, false, false, false);
        }
        assert_eq!(anim.anticipation, AnticipationKind::None);
        assert_eq!(anim.shell_w.target, expanded.rect.w);

        // After ~1.5s everything settles cleanly back to Idle (0% CPU)
        for _ in 0..100 {
            anim.tick(0.016, 0.0, false, false, false);
        }
        assert_eq!(anim.desired_cadence(false, false, false, false), AnimCadence::Idle);
        assert_eq!(anim.current_shape().rect.w, expanded.rect.w);
    }
}
