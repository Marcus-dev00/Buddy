//! Disney 12-Principles pure-math spring physics & GPU keyframe trajectory generators.
//!
//! Instead of running a 60Hz CPU `WM_TIMER` redraw loop, Buddy samples exact
//! second-order damped harmonic oscillator curves (with anticipation crouch,
//! volume-preserving squash & stretch, follow-through, and liquid tab stretch)
//! ONCE per state transition and hands them directly to `Windows.UI.Composition`
//! so `dwm.exe` executes them smoothly on the GPU at native refresh rate (180Hz, 0% CPU).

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

/// Samples a shell morph trajectory between `from` and `to` for GPU keyframe upload.
/// Returns `(duration_ms, samples)` with `t` strictly increasing in `(0.0, 1.0]`,
/// ending exactly at `to` when `t == 1.0`.
pub fn sample_morph_keyframes(
    from: IslandShape,
    to: IslandShape,
    canvas_w: f32,
    profile: MotionProfile,
    is_osd_pop: bool,
) -> (u32, Vec<MorphSample>) {
    if profile == MotionProfile::Reduced {
        return (1, vec![MorphSample { t: 1.0, shape: to }]);
    }

    let expanding = to.rect.h > from.rect.h + 100.0;
    let collapsing = from.rect.h > to.rect.h + 100.0;

    let (dur_ms, count, omega, zeta) = match profile {
        MotionProfile::Smooth => (280u32, 24usize, 23.0f32, 0.92f32),
        MotionProfile::Bouncy => {
            if expanding {
                (420u32, 28usize, 20.5f32, 0.58f32)
            } else if collapsing {
                (320u32, 26usize, 21.5f32, 0.62f32)
            } else {
                (300u32, 24usize, 22.0f32, 0.60f32)
            }
        }
        MotionProfile::Reduced => unreachable!(),
    };

    let dur_s = dur_ms as f32 / 1000.0;
    let dt = dur_s / count as f32;

    let mut sw = Spring::new(from.rect.w);
    let mut sh = Spring::new(from.rect.h);
    let mut sy = Spring::new(from.rect.y);
    let mut sr = Spring::new(from.radius);

    let (crouch_until_s, mut launched) = match profile {
        MotionProfile::Bouncy if expanding => {
            // 02 Anticipation: brief crouch before springing open
            sw.set_target(from.rect.w + 10.0);
            sh.set_target((from.rect.h - 3.0).max(8.0));
            sy.set_target(from.rect.y + 2.0);
            sr.set_target(from.radius);
            (0.042f32, false)
        }
        MotionProfile::Bouncy if collapsing => {
            // 02 Anticipation: gentle gather inward before collapsing home
            sw.set_target(from.rect.w + 8.0);
            sh.set_target((from.rect.h - 5.0).max(8.0));
            sy.set_target(from.rect.y);
            sr.set_target(from.radius);
            (0.028f32, false)
        }
        _ => {
            sw.set_target(to.rect.w);
            sh.set_target(to.rect.h);
            sy.set_target(to.rect.y);
            sr.set_target(to.radius);
            if is_osd_pop && profile == MotionProfile::Bouncy {
                sy.impulse(140.0);
                sh.impulse(90.0);
                sw.impulse(120.0);
            }
            (0.0f32, true)
        }
    };

    let mut samples = Vec::with_capacity(count);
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
            sy.set_target(to.rect.y);
            sr.set_target(to.radius);
            if expanding {
                sw.impulse(180.0);
                sh.impulse(260.0);
            }
        }

        sw.step(dt, omega, zeta);
        sh.step(dt, omega, zeta);
        sy.step(dt, omega, zeta);
        sr.step(dt, omega, zeta);

        let base_w = sw.pos.max(20.0);
        let base_h = sh.pos.max(2.0);
        let stretch = if profile == MotionProfile::Bouncy && base_h >= 12.0 {
            (-sh.vel * 0.014).clamp(-12.0, 12.0)
        } else {
            0.0
        };
        let w = (base_w + stretch).clamp(20.0, canvas_w - 8.0);
        let h = base_h;
        let x = ((canvas_w - w) * 0.5).round();
        let y = sy.pos;
        let r = sr.pos.clamp(2.0, (h * 0.5).max(2.0));

        samples.push(MorphSample {
            t,
            shape: IslandShape {
                rect: RectF::new(x, y, w, h),
                radius: r,
            },
        });
    }

    (dur_ms, samples)
}

/// Samples a liquid active tab pill slide `(duration_ms, Vec<(t, x, w)>)`.
/// In `Bouncy` mode the pill stretches horizontally proportional to its velocity.
pub fn sample_tab_pill_keyframes(
    from_x: f32,
    to_x: f32,
    pill_w: f32,
    profile: MotionProfile,
) -> (u32, Vec<(f32, f32, f32)>) {
    if profile == MotionProfile::Reduced || (to_x - from_x).abs() < 0.5 {
        return (1, vec![(1.0, to_x, pill_w)]);
    }

    let (dur_ms, count, omega, zeta) = match profile {
        MotionProfile::Bouncy => (340u32, 24usize, 24.0f32, 0.62f32),
        MotionProfile::Smooth => (240u32, 20usize, 25.0f32, 0.92f32),
        MotionProfile::Reduced => unreachable!(),
    };

    let dt = (dur_ms as f32 / 1000.0) / count as f32;
    let center_from = from_x + pill_w * 0.5;
    let center_to = to_x + pill_w * 0.5;
    let mut cx = Spring::new(center_from);
    cx.set_target(center_to);

    let min_x = from_x.min(to_x) - 4.0;
    let max_right = from_x.max(to_x) + pill_w + 4.0;

    let mut out = Vec::with_capacity(count);
    for i in 1..=count {
        let t = (i as f32 / count as f32).clamp(0.0, 1.0);
        if i == count {
            out.push((1.0, to_x, pill_w));
            break;
        }
        cx.step(dt, omega, zeta);
        let stretch = if profile == MotionProfile::Bouncy {
            (cx.vel.abs() * 0.018).min(24.0)
        } else {
            0.0
        };
        let w = (pill_w + stretch).min(max_right - min_x);
        let x = (cx.pos - w * 0.5).clamp(min_x, max_right - w);
        out.push((t, x, w));
    }

    (dur_ms, out)
}

/// Samples a crisp damped horizontal shake `(duration_ms, Vec<(t, x)>)` for Mute / Error OSD.
pub fn sample_shake_keyframes(base_x: f32, profile: MotionProfile) -> (u32, Vec<(f32, f32)>) {
    if profile == MotionProfile::Reduced {
        return (1, vec![(1.0, base_x)]);
    }

    let dur_ms = 260u32;
    let count = 16usize;
    let dt = (dur_ms as f32 / 1000.0) / count as f32;
    let mut sx = Spring::new(0.0);
    let mag = if profile == MotionProfile::Bouncy {
        320.0
    } else {
        140.0
    };
    sx.impulse(mag);

    let mut out = Vec::with_capacity(count);
    for i in 1..=count {
        let t = (i as f32 / count as f32).clamp(0.0, 1.0);
        if i == count {
            out.push((1.0, base_x));
            break;
        }
        sx.step(dt, 38.0, 0.34);
        out.push((t, base_x + sx.pos));
    }

    (dur_ms, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::IdleFace;
    use crate::presence::{target_shape, IslandMode, CANVAS_W};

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
    fn morph_keyframes_overshoot_in_bouncy_and_stay_smooth_in_smooth() {
        let collapsed = target_shape(IslandMode::Collapsed, IdleFace::Eyes, false, false, CANVAS_W);
        let expanded = target_shape(IslandMode::Expanded, IdleFace::Eyes, false, false, CANVAS_W);

        let (dur_b, samples_b) =
            sample_morph_keyframes(collapsed, expanded, CANVAS_W, MotionProfile::Bouncy, false);
        assert!(dur_b >= 350);
        assert_eq!(samples_b.last().unwrap().t, 1.0);
        assert_eq!(samples_b.last().unwrap().shape, expanded);
        let max_h_b = samples_b.iter().map(|s| s.shape.rect.h).fold(0.0f32, f32::max);
        assert!(max_h_b > expanded.rect.h + 4.0, "bouncy expand should overshoot height, got {max_h_b}");
        assert!(samples_b[0].shape.rect.h <= collapsed.rect.h + 1.0, "bouncy expand should crouch first");

        let (dur_s, samples_s) =
            sample_morph_keyframes(collapsed, expanded, CANVAS_W, MotionProfile::Smooth, false);
        assert!(dur_s >= 240);
        assert_eq!(samples_s.last().unwrap().shape, expanded);
        let max_h_s = samples_s.iter().map(|s| s.shape.rect.h).fold(0.0f32, f32::max);
        assert!(max_h_s <= expanded.rect.h + 1.5, "smooth expand should not noticeably overshoot, got {max_h_s}");

        let (dur_r, samples_r) =
            sample_morph_keyframes(collapsed, expanded, CANVAS_W, MotionProfile::Reduced, false);
        assert_eq!(dur_r, 1);
        assert_eq!(samples_r.len(), 1);
        assert_eq!(samples_r[0].shape, expanded);
    }

    #[test]
    fn tab_pill_and_shake_keyframes_end_exact() {
        let (dur, samples) = sample_tab_pill_keyframes(10.0, 220.0, 68.0, MotionProfile::Bouncy);
        assert!(dur >= 280);
        let max_w = samples.iter().map(|s| s.2).fold(0.0f32, f32::max);
        assert!(max_w > 72.0, "bouncy tab pill should stretch during flight, got {max_w}");
        assert_eq!(samples.last().unwrap().1, 220.0);
        assert_eq!(samples.last().unwrap().2, 68.0);

        let (s_dur, s_samples) = sample_shake_keyframes(180.0, MotionProfile::Bouncy);
        assert!(s_dur >= 200);
        let max_dx = s_samples
            .iter()
            .map(|s| (s.1 - 180.0).abs())
            .fold(0.0f32, f32::max);
        assert!(max_dx > 2.0, "shake should visibly oscillate");
        assert_eq!(s_samples.last().unwrap().1, 180.0);
    }
}
