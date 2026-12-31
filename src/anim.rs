//! Disney 12-Principles pure-math spring physics & GPU keyframe trajectory generators.
//!
//! Every generator ALWAYS emits `t = 0.0` (`from` state) as its first keyframe
//! and `t = 1.0` (exact `to` state) as its last keyframe so `Windows.UI.Composition`
//! never suffers a 1-frame snap or teleport jump.

use crate::config::MotionProfile;
use crate::presence::{IslandShape, RectF};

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

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn impulse(&mut self, dv: f32) {
        self.vel += dv;
    }

    pub fn is_settled(&self, eps: f32) -> bool {
        (self.pos - self.target).abs() <= eps && self.vel.abs() <= eps * 12.0
    }

    pub fn snap(&mut self) {
        self.pos = self.target;
        self.vel = 0.0;
    }

    /// Advances the spring using sub-stepped semi-implicit Euler for stability.
    pub fn step(&mut self, dt: f32, omega: f32, zeta: f32) {
        let clamped_dt = dt.clamp(0.0, 0.033);
        if clamped_dt <= 0.0 {
            return;
        }
        let steps = 4usize;
        let h = clamped_dt / steps as f32;
        let omega2 = omega * omega;
        let damp = 2.0 * zeta * omega;
        for _ in 0..steps {
            let accel = -omega2 * (self.pos - self.target) - damp * self.vel;
            self.vel += accel * h;
            self.pos += self.vel * h;
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MorphSample {
    pub t: f32,
    pub shape: IslandShape,
}

/// Samples a flush-top concave-ear notch morph trajectory between `from` and `to`.
/// Always begins at `(0.0, from)` and ends exactly at `(1.0, to)`.
pub fn sample_morph_keyframes(
    from: IslandShape,
    to: IslandShape,
    canvas_w: f32,
    profile: MotionProfile,
    is_osd_pop: bool,
) -> (u32, Vec<MorphSample>) {
    if profile == MotionProfile::Reduced {
        return (
            1,
            vec![
                MorphSample { t: 0.0, shape: from },
                MorphSample { t: 1.0, shape: to },
            ],
        );
    }

    let expanding = to.rect.h > from.rect.h + 80.0;
    let collapsing = from.rect.h > to.rect.h + 80.0;
    let to_thin = to.rect.h <= 12.0;
    let from_thin = from.rect.h <= 12.0;

    let (dur_ms, count, omega_w, zeta_w, omega_h, zeta_h) = match profile {
        MotionProfile::Smooth => {
            if to_thin {
                (250u32, 18usize, 24.0f32, 0.94f32, 24.0f32, 0.96f32)
            } else {
                (260u32, 18usize, 24.0f32, 0.94f32, 24.0f32, 0.94f32)
            }
        }
        MotionProfile::Bouncy => {
            if expanding {
                (380u32, 22usize, 21.0f32, 0.62f32, 21.0f32, 0.62f32)
            } else if collapsing && to_thin {
                (290u32, 20usize, 22.0f32, 0.78f32, 24.0f32, 0.92f32)
            } else if collapsing {
                (300u32, 20usize, 22.0f32, 0.66f32, 22.0f32, 0.66f32)
            } else if to_thin {
                (230u32, 18usize, 23.0f32, 0.78f32, 24.0f32, 0.92f32)
            } else if from_thin {
                (280u32, 18usize, 22.0f32, 0.66f32, 22.0f32, 0.64f32)
            } else {
                (280u32, 18usize, 23.0f32, 0.68f32, 23.0f32, 0.68f32)
            }
        }
        MotionProfile::Reduced => unreachable!(),
    };

    let dur_s = dur_ms as f32 / 1000.0;
    let dt = dur_s / count as f32;

    let mut sw = Spring::new(from.rect.w);
    let mut sh = Spring::new(from.rect.h);
    let mut sr = Spring::new(from.radius);
    let mut se = Spring::new(from.ear_radius);

    let (crouch_until_s, mut launched) = match profile {
        MotionProfile::Bouncy if expanding => {
            sw.set_target(from.rect.w + 8.0);
            sh.set_target((from.rect.h - 2.0).max(from.rect.h * 0.72));
            sr.set_target(from.radius);
            se.set_target(from.ear_radius);
            (0.034f32, false)
        }
        MotionProfile::Bouncy if collapsing => {
            sw.set_target(from.rect.w + 6.0);
            sh.set_target((from.rect.h - 5.0).max(from.rect.h * 0.72));
            sr.set_target(from.radius);
            se.set_target(from.ear_radius);
            (0.028f32, false)
        }
        MotionProfile::Bouncy if from_thin && !expanding => {
            sw.set_target(from.rect.w + 6.0);
            sh.set_target(from.rect.h);
            sr.set_target(from.radius);
            se.set_target(from.ear_radius);
            (0.022f32, false)
        }
        MotionProfile::Bouncy if to_thin && !collapsing => {
            sw.set_target(from.rect.w + 4.0);
            sh.set_target((from.rect.h - 2.0).max(from.rect.h * 0.72));
            sr.set_target(from.radius);
            se.set_target(from.ear_radius);
            (0.020f32, false)
        }
        _ => {
            sw.set_target(to.rect.w);
            sh.set_target(to.rect.h);
            sr.set_target(to.radius);
            se.set_target(to.ear_radius);
            if is_osd_pop && profile == MotionProfile::Bouncy {
                sh.impulse(80.0);
                sw.impulse(100.0);
            }
            (0.0f32, true)
        }
    };

    let mut samples = Vec::with_capacity(count + 1);
    // Explicit 0.0 keyframe prevents any 1-frame jump on animation start.
    samples.push(MorphSample { t: 0.0, shape: from });

    for i in 1..=count {
        let elapsed = i as f32 * dt;
        let t = (i as f32 / count as f32).clamp(0.0, 1.0);

        if i == count {
            samples.push(MorphSample { t: 1.0, shape: to });
            break;
        }

        if !launched && elapsed >= crouch_until_s {
            launched = true;
            sw.set_target(to.rect.w);
            sh.set_target(to.rect.h);
            sr.set_target(to.radius);
            se.set_target(to.ear_radius);
            if expanding {
                sw.impulse(140.0);
                sh.impulse(210.0);
            } else if from_thin && !to_thin {
                sh.impulse(120.0);
            }
        }

        sw.step(dt, omega_w, zeta_w);
        sh.step(dt, omega_h, zeta_h);
        sr.step(dt, omega_h, zeta_h);
        se.step(dt, omega_h, zeta_h);

        let base_w = sw.pos.max(20.0);
        let base_h = sh.pos.max(2.0);
        let h_factor = ((base_h - 6.0) / 36.0).clamp(0.0, 1.0);
        let stretch = if profile == MotionProfile::Bouncy {
            (-sh.vel * 0.011 * h_factor).clamp(-10.0, 10.0)
        } else {
            0.0
        };
        let r = sr.pos.clamp(1.0, (base_h * 0.5).max(1.0));
        let ear = se.pos.clamp(0.0, (base_h * 0.34).min((base_h - r).max(0.0)));
        let max_w = (canvas_w - ear * 2.0 - 4.0).max(20.0);
        let w = (base_w + stretch).clamp(20.0, max_w);
        let h = base_h;
        let x = (canvas_w - w) * 0.5;

        samples.push(MorphSample {
            t,
            shape: IslandShape {
                rect: RectF::new(x, 0.0, w, h),
                radius: r,
                ear_radius: ear,
            },
        });
    }

    (dur_ms, samples)
}

/// Samples a liquid variable-width pill slide `(duration_ms, Vec<(t, x, w)>)`.
/// Always includes `(0.0, from_x, from_w)` and `(1.0, to_x, to_w)`.
pub fn sample_pill_slide_keyframes(
    from_x: f32,
    from_w: f32,
    to_x: f32,
    to_w: f32,
    profile: MotionProfile,
) -> (u32, Vec<(f32, f32, f32)>) {
    if profile == MotionProfile::Reduced
        || ((to_x - from_x).abs() < 0.5 && (to_w - from_w).abs() < 0.5)
    {
        return (1, vec![(0.0, from_x, from_w), (1.0, to_x, to_w)]);
    }

    let (dur_ms, count, omega, zeta) = match profile {
        MotionProfile::Bouncy => (300u32, 20usize, 24.0f32, 0.66f32),
        MotionProfile::Smooth => (220u32, 16usize, 26.0f32, 0.94f32),
        MotionProfile::Reduced => unreachable!(),
    };

    let dt = (dur_ms as f32 / 1000.0) / count as f32;
    let mut cx = Spring::new(from_x + from_w * 0.5);
    cx.set_target(to_x + to_w * 0.5);
    let mut bw = Spring::new(from_w);
    bw.set_target(to_w);

    let min_x = from_x.min(to_x) - 4.0;
    let max_right = (from_x + from_w).max(to_x + to_w) + 4.0;

    let mut out = Vec::with_capacity(count + 1);
    out.push((0.0, from_x, from_w));

    for i in 1..=count {
        let t = (i as f32 / count as f32).clamp(0.0, 1.0);
        if i == count {
            out.push((1.0, to_x, to_w));
            break;
        }
        cx.step(dt, omega, zeta);
        bw.step(dt, omega, zeta);
        let stretch = if profile == MotionProfile::Bouncy {
            (cx.vel.abs() * 0.015).min(18.0)
        } else {
            0.0
        };
        let w = (bw.pos.max(8.0) + stretch).min(max_right - min_x);
        let x = (cx.pos - w * 0.5).clamp(min_x, max_right - w);
        out.push((t, x, w));
    }

    (dur_ms, out)
}

/// Samples a liquid active tab pill slide `(duration_ms, Vec<(t, x, w)>)`.
/// Always includes `(0.0, from_x, pill_w)` and `(1.0, to_x, pill_w)`.
#[allow(dead_code)]
pub fn sample_tab_pill_keyframes(
    from_x: f32,
    to_x: f32,
    pill_w: f32,
    profile: MotionProfile,
) -> (u32, Vec<(f32, f32, f32)>) {
    sample_pill_slide_keyframes(from_x, pill_w, to_x, pill_w, profile)
}

/// Samples a crisp damped horizontal shake `(duration_ms, Vec<(t, dx)>)` for Mute / Error OSD.
/// Always includes `(0.0, 0.0)` and `(1.0, 0.0)`.
pub fn sample_shake_keyframes(profile: MotionProfile) -> (u32, Vec<(f32, f32)>) {
    if profile == MotionProfile::Reduced {
        return (1, vec![(0.0, 0.0), (1.0, 0.0)]);
    }

    let dur_ms = 240u32;
    let count = 14usize;
    let dt = (dur_ms as f32 / 1000.0) / count as f32;
    let mut sx = Spring::new(0.0);
    let mag = if profile == MotionProfile::Bouncy {
        260.0
    } else {
        110.0
    };
    sx.impulse(mag);

    let mut out = Vec::with_capacity(count + 1);
    out.push((0.0, 0.0));
    for i in 1..=count {
        let t = (i as f32 / count as f32).clamp(0.0, 1.0);
        if i == count {
            out.push((1.0, 0.0));
            break;
        }
        sx.step(dt, 40.0, 0.34);
        out.push((t, sx.pos));
    }

    (dur_ms, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::IdleFace;
    use crate::presence::{target_shape, IslandMode, CANVAS_W};
    use crate::ui::PanelId;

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
    fn morph_keyframes_start_at_from_overshoot_in_bouncy_and_end_exact() {
        let collapsed = target_shape(
            IslandMode::Collapsed,
            IdleFace::Eyes,
            false,
            false,
            crate::config::PillWidget::None,
            false,
            false,
            PanelId::Home,
            None,
            false,
            false,
            0,
            0,
            crate::config::IslandSize::Normal,
            CANVAS_W,
        );
        let expanded = target_shape(
            IslandMode::Expanded,
            IdleFace::Eyes,
            false,
            false,
            crate::config::PillWidget::None,
            false,
            false,
            PanelId::Ai,
            None,
            false,
            false,
            0,
            0,
            crate::config::IslandSize::Normal,
            CANVAS_W,
        );

        let (dur_b, samples_b) =
            sample_morph_keyframes(collapsed, expanded, CANVAS_W, MotionProfile::Bouncy, false);
        assert!(dur_b >= 300);
        assert_eq!(samples_b[0].t, 0.0);
        assert_eq!(samples_b[0].shape, collapsed);
        assert_eq!(samples_b.last().unwrap().t, 1.0);
        assert_eq!(samples_b.last().unwrap().shape, expanded);
        let max_h_b = samples_b.iter().map(|s| s.shape.rect.h).fold(0.0f32, f32::max);
        assert!(max_h_b > expanded.rect.h + 3.0, "bouncy expand should overshoot height, got {max_h_b}");

        let (dur_s, samples_s) =
            sample_morph_keyframes(collapsed, expanded, CANVAS_W, MotionProfile::Smooth, false);
        assert!(dur_s >= 220);
        assert_eq!(samples_s[0].t, 0.0);
        assert_eq!(samples_s.last().unwrap().shape, expanded);
        let max_h_s = samples_s.iter().map(|s| s.shape.rect.h).fold(0.0f32, f32::max);
        assert!(max_h_s <= expanded.rect.h + 1.5, "smooth expand should not overshoot, got {max_h_s}");
    }

    #[test]
    fn tab_pill_and_shake_keyframes_include_zero_and_end_exact() {
        let (dur, samples) = sample_tab_pill_keyframes(10.0, 220.0, 68.0, MotionProfile::Bouncy);
        assert!(dur >= 240);
        assert_eq!(samples[0], (0.0, 10.0, 68.0));
        let max_w = samples.iter().map(|s| s.2).fold(0.0f32, f32::max);
        assert!(max_w > 70.0, "bouncy tab pill should stretch during flight, got {max_w}");
        assert_eq!(samples.last().unwrap().1, 220.0);
        assert_eq!(samples.last().unwrap().2, 68.0);

        let (s_dur, s_samples) = sample_shake_keyframes(MotionProfile::Bouncy);
        assert!(s_dur >= 200);
        assert_eq!(s_samples[0], (0.0, 0.0));
        assert_eq!(s_samples.last().unwrap().1, 0.0);
    }

    #[test]
    fn pill_slide_morphs_variable_width_smoothly() {
        for profile in [MotionProfile::Bouncy, MotionProfile::Smooth] {
            let (dur, samples) =
                sample_pill_slide_keyframes(2.0, 76.0, 82.0, 84.0, profile);
            assert!(dur >= 200);
            assert_eq!(samples[0], (0.0, 2.0, 76.0));
            assert_eq!(*samples.last().unwrap(), (1.0, 82.0, 84.0));
            assert!(samples.iter().all(|s| s.2 >= 8.0));
            let mid = &samples[samples.len() / 2];
            assert!(mid.1 > 2.0 && mid.1 < 86.0);
        }
    }

    #[test]
    fn expanded_to_slim_morph_is_monotonic_and_smooth_without_floor_bounce() {
        let expanded = target_shape(
            IslandMode::Expanded,
            IdleFace::Tool,
            false,
            false,
            crate::config::PillWidget::None,
            false,
            false,
            PanelId::Home,
            None,
            false,
            false,
            0,
            0,
            crate::config::IslandSize::Normal,
            CANVAS_W,
        );
        let slim = target_shape(
            IslandMode::Slim,
            IdleFace::Tool,
            false,
            false,
            crate::config::PillWidget::None,
            false,
            false,
            PanelId::Home,
            None,
            false,
            false,
            0,
            0,
            crate::config::IslandSize::Normal,
            CANVAS_W,
        );

        for profile in [MotionProfile::Bouncy, MotionProfile::Smooth] {
            let (dur, samples) =
                sample_morph_keyframes(expanded, slim, CANVAS_W, profile, false);
            assert!(dur >= 230);
            assert_eq!(samples[0].shape, expanded);
            assert_eq!(samples.last().unwrap().shape, slim);
            for s in &samples {
                assert!(
                    s.shape.rect.h >= slim.rect.h - 0.5,
                    "height bounced below slim target ({profile:?}): {}",
                    s.shape.rect.h
                );
                assert!(s.shape.ear_radius <= s.shape.rect.h * 0.36 + 0.05);
            }
        }
    }

    #[test]
    fn slim_to_expanded_and_slim_to_collapsed_morph_cleanly() {
        let slim = target_shape(
            IslandMode::Slim,
            IdleFace::Tool,
            false,
            false,
            crate::config::PillWidget::None,
            false,
            false,
            PanelId::Home,
            None,
            false,
            false,
            0,
            0,
            crate::config::IslandSize::Normal,
            CANVAS_W,
        );
        let collapsed = target_shape(
            IslandMode::Collapsed,
            IdleFace::Tool,
            false,
            false,
            crate::config::PillWidget::None,
            false,
            false,
            PanelId::Home,
            None,
            false,
            false,
            0,
            0,
            crate::config::IslandSize::Normal,
            CANVAS_W,
        );
        let expanded = target_shape(
            IslandMode::Expanded,
            IdleFace::Tool,
            false,
            false,
            crate::config::PillWidget::None,
            false,
            false,
            PanelId::Ai,
            None,
            false,
            false,
            0,
            0,
            crate::config::IslandSize::Normal,
            CANVAS_W,
        );

        let (d1, s1) = sample_morph_keyframes(slim, expanded, CANVAS_W, MotionProfile::Bouncy, false);
        assert!(d1 >= 300);
        assert_eq!(s1[0].shape, slim);
        assert_eq!(s1.last().unwrap().shape, expanded);
        assert!(s1[1].shape.rect.h <= slim.rect.h + 0.1, "crouch from slim must not pop upward");

        let (d2, s2) = sample_morph_keyframes(slim, collapsed, CANVAS_W, MotionProfile::Bouncy, false);
        assert!(d2 >= 240);
        assert_eq!(s2[0].shape, slim);
        assert_eq!(s2.last().unwrap().shape, collapsed);
    }
}
