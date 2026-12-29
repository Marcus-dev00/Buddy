//! Crisp geometric Direct2D vector icon library (replaces all raw emojis & inconsistent glyphs).
//! Every icon scales cleanly at 100% / 125% / 150% / 175% DPI with rounded caps and zero assets.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN,
};
use windows_numerics::Vector2;

use crate::config::Rgba;
use crate::presence::RectF;
use crate::ui::Painter;

#[inline]
fn s(size: f32) -> f32 {
    (size * 0.115).clamp(1.15, 2.1)
}

pub fn music_note(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.5;
    let sw = s(size);
    p.fill_ellipse(cx - u * 0.34, cy + u * 0.48, u * 0.28, u * 0.22, color);
    p.fill_ellipse(cx + u * 0.38, cy + u * 0.30, u * 0.28, u * 0.22, color);
    p.line(cx - u * 0.12, cy + u * 0.44, cx - u * 0.12, cy - u * 0.48, sw, color);
    p.line(cx + u * 0.60, cy + u * 0.26, cx + u * 0.60, cy - u * 0.66, sw, color);
    p.line(cx - u * 0.12, cy - u * 0.48, cx + u * 0.60, cy - u * 0.66, sw * 1.4, color);
}

pub fn play(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.44;
    p.fill_polygon(
        &[
            (cx - u * 0.52, cy - u * 0.86),
            (cx + u * 0.88, cy),
            (cx - u * 0.52, cy + u * 0.86),
        ],
        color,
    );
}

pub fn pause(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let w = (size * 0.20).max(2.4);
    let h = size * 0.72;
    let gap = size * 0.16;
    p.fill_round_rect(
        RectF::new(cx - gap * 0.5 - w, cy - h * 0.5, w, h),
        w * 0.45,
        color,
    );
    p.fill_round_rect(RectF::new(cx + gap * 0.5, cy - h * 0.5, w, h), w * 0.45, color);
}

pub fn prev_track(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.42;
    let bw = (size * 0.13).max(1.8);
    p.fill_round_rect(
        RectF::new(cx - u * 0.92, cy - u * 0.72, bw, u * 1.44),
        bw * 0.5,
        color,
    );
    p.fill_polygon(
        &[
            (cx + u * 0.78, cy - u * 0.72),
            (cx - u * 0.52, cy),
            (cx + u * 0.78, cy + u * 0.72),
        ],
        color,
    );
}

pub fn next_track(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.42;
    let bw = (size * 0.13).max(1.8);
    p.fill_round_rect(
        RectF::new(cx + u * 0.92 - bw, cy - u * 0.72, bw, u * 1.44),
        bw * 0.5,
        color,
    );
    p.fill_polygon(
        &[
            (cx - u * 0.78, cy - u * 0.72),
            (cx + u * 0.52, cy),
            (cx - u * 0.78, cy + u * 0.72),
        ],
        color,
    );
}

pub fn volume(p: &Painter, cx: f32, cy: f32, size: f32, muted: bool, level: f32, color: Rgba) {
    let u = size * 0.46;
    let sw = s(size);
    // Speaker cone
    p.fill_polygon(
        &[
            (cx - u * 0.92, cy - u * 0.30),
            (cx - u * 0.48, cy - u * 0.30),
            (cx + u * 0.04, cy - u * 0.72),
            (cx + u * 0.04, cy + u * 0.72),
            (cx - u * 0.48, cy + u * 0.30),
            (cx - u * 0.92, cy + u * 0.30),
        ],
        color,
    );
    if muted || level <= 0.01 {
        let xr = u * 0.28;
        let xcx = cx + u * 0.58;
        p.line(xcx - xr, cy - xr, xcx + xr, cy + xr, sw, color);
        p.line(xcx + xr, cy - xr, xcx - xr, cy + xr, sw, color);
        return;
    }
    // Curved sound waves
    let draw_arc = |rad: f32| {
        let Some(b) = p.set_brush(color) else { return };
        unsafe {
            let Ok(path) = p.d2d_factory().CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = path.Open() else { return };
            let sx = cx + u * 0.14 + rad * 0.48;
            let ty = rad * 0.78;
            sink.BeginFigure(Vector2 { X: sx, Y: cy - ty }, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: Vector2 {
                    X: sx + rad * 0.46,
                    Y: cy - ty * 0.45,
                },
                point2: Vector2 {
                    X: sx + rad * 0.46,
                    Y: cy + ty * 0.45,
                },
                point3: Vector2 { X: sx, Y: cy + ty },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            p.dc().DrawGeometry(&path, b, sw, Some(p.round_stroke()));
        }
    };
    draw_arc(u * 0.46);
    if level > 0.45 {
        draw_arc(u * 0.92);
    }
}

pub fn sun(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.22;
    let sw = s(size);
    p.fill_ellipse(cx, cy, r, r, color);
    let r0 = size * 0.34;
    let r1 = size * 0.46;
    for i in 0..8 {
        let ang = i as f32 * std::f32::consts::FRAC_PI_4;
        let (sn, cs) = ang.sin_cos();
        p.line(cx + cs * r0, cy + sn * r0, cx + cs * r1, cy + sn * r1, sw, color);
    }
}

pub fn wifi(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.48;
    let sw = s(size);
    let base_y = cy + u * 0.56;
    p.fill_ellipse(cx, base_y, u * 0.14, u * 0.14, color);
    for k in [0.46f32, 0.84f32] {
        let Some(b) = p.set_brush(color) else { return };
        unsafe {
            let Ok(path) = p.d2d_factory().CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = path.Open() else { return };
            let rx = u * k;
            let ry = u * k * 0.72;
            sink.BeginFigure(
                Vector2 {
                    X: cx - rx,
                    Y: base_y - ry * 0.78,
                },
                D2D1_FIGURE_BEGIN_HOLLOW,
            );
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: Vector2 {
                    X: cx - rx * 0.42,
                    Y: base_y - ry * 1.48,
                },
                point2: Vector2 {
                    X: cx + rx * 0.42,
                    Y: base_y - ry * 1.48,
                },
                point3: Vector2 {
                    X: cx + rx,
                    Y: base_y - ry * 0.78,
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let _ = sink.Close();
            p.dc().DrawGeometry(&path, b, sw, Some(p.round_stroke()));
        }
    }
}

pub fn bluetooth(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.44;
    let sw = s(size);
    p.stroke_polyline(
        &[
            (cx - u * 0.48, cy - u * 0.42),
            (cx + u * 0.50, cy + u * 0.42),
            (cx, cy + u * 0.90),
            (cx, cy - u * 0.90),
            (cx + u * 0.50, cy - u * 0.42),
            (cx - u * 0.48, cy + u * 0.42),
        ],
        sw,
        color,
        false,
    );
}

pub fn moon(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.38;
    let sw = s(size);
    let Some(b) = p.set_brush(color) else { return };
    unsafe {
        let Ok(path) = p.d2d_factory().CreatePathGeometry() else {
            return;
        };
        let Ok(sink) = path.Open() else { return };
        sink.BeginFigure(
            Vector2 {
                X: cx + r * 0.16,
                Y: cy - r * 0.96,
            },
            D2D1_FIGURE_BEGIN_HOLLOW,
        );
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: Vector2 {
                X: cx - r * 1.18,
                Y: cy - r * 0.86,
            },
            point2: Vector2 {
                X: cx - r * 1.18,
                Y: cy + r * 1.05,
            },
            point3: Vector2 {
                X: cx + r * 0.20,
                Y: cy + r * 0.98,
            },
        });
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: Vector2 {
                X: cx + r * 0.72,
                Y: cy + r * 0.95,
            },
            point2: Vector2 {
                X: cx + r * 0.98,
                Y: cy + r * 0.54,
            },
            point3: Vector2 {
                X: cx + r * 0.98,
                Y: cy + r * 0.28,
            },
        });
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: Vector2 {
                X: cx + r * 0.18,
                Y: cy + r * 0.42,
            },
            point2: Vector2 {
                X: cx - r * 0.24,
                Y: cy - r * 0.12,
            },
            point3: Vector2 {
                X: cx + r * 0.16,
                Y: cy - r * 0.96,
            },
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        let _ = sink.Close();
        p.dc().DrawGeometry(&path, b, sw, Some(p.round_stroke()));
    }
}

pub fn bell_off(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.40;
    let sw = s(size);
    p.stroke_polyline(
        &[
            (cx - u * 0.76, cy + u * 0.52),
            (cx - u * 0.56, cy - u * 0.20),
            (cx - u * 0.26, cy - u * 0.68),
            (cx + u * 0.26, cy - u * 0.68),
            (cx + u * 0.56, cy - u * 0.20),
            (cx + u * 0.76, cy + u * 0.52),
        ],
        sw,
        color,
        true,
    );
    p.fill_ellipse(cx, cy + u * 0.74, u * 0.18, u * 0.14, color);
    p.line(cx - u * 0.84, cy - u * 0.78, cx + u * 0.84, cy + u * 0.78, sw, color);
}

pub fn bolt(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.46;
    p.fill_polygon(
        &[
            (cx + u * 0.18, cy - u * 0.92),
            (cx - u * 0.58, cy + u * 0.08),
            (cx + u * 0.04, cy + u * 0.08),
            (cx - u * 0.18, cy + u * 0.92),
            (cx + u * 0.58, cy - u * 0.08),
            (cx - u * 0.04, cy - u * 0.08),
        ],
        color,
    );
}

pub fn eyes(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let ew = (size * 0.24).max(2.6);
    let eh = (size * 0.48).max(5.0);
    let gap = size * 0.22;
    p.fill_round_rect(
        RectF::new(cx - gap - ew * 0.5, cy - eh * 0.5, ew, eh),
        ew * 0.5,
        color,
    );
    p.fill_round_rect(
        RectF::new(cx + gap - ew * 0.5, cy - eh * 0.5, ew, eh),
        ew * 0.5,
        color,
    );
}

pub fn clock(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.40;
    let sw = s(size);
    p.stroke_ellipse(cx, cy, r, r, sw, color);
    p.line(cx, cy, cx, cy - r * 0.55, sw, color);
    p.line(cx, cy, cx + r * 0.44, cy + r * 0.18, sw, color);
}

pub fn settings_gear(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let sw = s(size);
    let r = size * 0.28;
    p.stroke_ellipse(cx, cy, r, r, sw, color);
    let r0 = size * 0.30;
    let r1 = size * 0.45;
    for i in 0..8 {
        let ang = i as f32 * std::f32::consts::FRAC_PI_4;
        let (sn, cs) = ang.sin_cos();
        p.line(cx + cs * r0, cy + sn * r0, cx + cs * r1, cy + sn * r1, sw * 1.15, color);
    }
}

pub fn close_x(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.30;
    let sw = s(size);
    p.line(cx - u, cy - u, cx + u, cy + u, sw, color);
    p.line(cx + u, cy - u, cx - u, cy + u, sw, color);
}

pub fn search_glass(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.27;
    let sw = s(size);
    let ox = cx - size * 0.08;
    let oy = cy - size * 0.08;
    p.stroke_ellipse(ox, oy, r, r, sw, color);
    p.line(
        ox + r * 0.72,
        oy + r * 0.72,
        cx + size * 0.38,
        cy + size * 0.38,
        sw,
        color,
    );
}

pub fn scissors(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.38;
    let sw = s(size);
    p.stroke_ellipse(cx - u * 0.62, cy - u * 0.56, u * 0.32, u * 0.32, sw, color);
    p.stroke_ellipse(cx - u * 0.62, cy + u * 0.56, u * 0.32, u * 0.32, sw, color);
    p.line(cx - u * 0.36, cy - u * 0.36, cx + u * 0.90, cy + u * 0.58, sw, color);
    p.line(cx - u * 0.36, cy + u * 0.36, cx + u * 0.90, cy - u * 0.58, sw, color);
}

pub fn folder(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.42;
    let sw = s(size);
    p.stroke_polyline(
        &[
            (cx - u * 0.92, cy - u * 0.62),
            (cx - u * 0.24, cy - u * 0.62),
            (cx - u * 0.04, cy - u * 0.34),
            (cx + u * 0.92, cy - u * 0.34),
            (cx + u * 0.92, cy + u * 0.68),
            (cx - u * 0.92, cy + u * 0.68),
        ],
        sw,
        color,
        true,
    );
}

pub fn file_doc(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.42;
    let sw = s(size);
    p.stroke_polyline(
        &[
            (cx - u * 0.64, cy - u * 0.86),
            (cx + u * 0.22, cy - u * 0.86),
            (cx + u * 0.68, cy - u * 0.40),
            (cx + u * 0.68, cy + u * 0.86),
            (cx - u * 0.64, cy + u * 0.86),
        ],
        sw,
        color,
        true,
    );
    p.line(cx - u * 0.32, cy + u * 0.06, cx + u * 0.36, cy + u * 0.06, sw * 0.85, color);
    p.line(cx - u * 0.32, cy + u * 0.44, cx + u * 0.36, cy + u * 0.44, sw * 0.85, color);
}

pub fn image_frame(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.42;
    let sw = s(size);
    p.stroke_round_rect(
        RectF::new(cx - u * 0.92, cy - u * 0.72, u * 1.84, u * 1.44),
        2.2,
        sw,
        color,
    );
    p.fill_ellipse(cx - u * 0.40, cy - u * 0.26, u * 0.16, u * 0.16, color);
    p.stroke_polyline(
        &[
            (cx - u * 0.76, cy + u * 0.56),
            (cx - u * 0.14, cy + u * 0.04),
            (cx + u * 0.24, cy + u * 0.38),
            (cx + u * 0.50, cy + u * 0.12),
            (cx + u * 0.78, cy + u * 0.56),
        ],
        sw * 0.85,
        color,
        false,
    );
}

pub fn tray_upload(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.42;
    let sw = s(size);
    // Up arrow
    p.line(cx, cy + u * 0.24, cx, cy - u * 0.74, sw, color);
    p.stroke_polyline(
        &[
            (cx - u * 0.36, cy - u * 0.36),
            (cx, cy - u * 0.76),
            (cx + u * 0.36, cy - u * 0.36),
        ],
        sw,
        color,
        false,
    );
    // Tray base
    p.stroke_polyline(
        &[
            (cx - u * 0.88, cy + u * 0.24),
            (cx - u * 0.88, cy + u * 0.76),
            (cx + u * 0.88, cy + u * 0.76),
            (cx + u * 0.88, cy + u * 0.24),
        ],
        sw,
        color,
        false,
    );
}

pub fn copy(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.38;
    let sw = s(size);
    p.stroke_round_rect(
        RectF::new(cx - u * 0.34, cy - u * 0.34, u * 1.18, u * 1.24),
        1.8,
        sw,
        color,
    );
    p.stroke_polyline(
        &[
            (cx - u * 0.58, cy + u * 0.52),
            (cx - u * 0.84, cy + u * 0.52),
            (cx - u * 0.84, cy - u * 0.86),
            (cx + u * 0.38, cy - u * 0.86),
            (cx + u * 0.38, cy - u * 0.58),
        ],
        sw,
        color,
        false,
    );
}

pub fn ocr_scan(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.40;
    let sw = s(size);
    let c = u * 0.44;
    // 4 scan corners
    p.stroke_polyline(&[(cx - u, cy - u + c), (cx - u, cy - u), (cx - u + c, cy - u)], sw, color, false);
    p.stroke_polyline(&[(cx + u - c, cy - u), (cx + u, cy - u), (cx + u, cy - u + c)], sw, color, false);
    p.stroke_polyline(&[(cx - u, cy + u - c), (cx - u, cy + u), (cx - u + c, cy + u)], sw, color, false);
    p.stroke_polyline(&[(cx + u - c, cy + u), (cx + u, cy + u), (cx + u, cy + u - c)], sw, color, false);
    p.line(cx - u * 0.52, cy, cx + u * 0.52, cy, sw, color);
}

pub fn pin_tack(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.40;
    let sw = s(size);
    p.stroke_polyline(
        &[
            (cx - u * 0.44, cy - u * 0.78),
            (cx + u * 0.44, cy - u * 0.78),
            (cx + u * 0.34, cy - u * 0.14),
            (cx + u * 0.68, cy + u * 0.18),
            (cx - u * 0.68, cy + u * 0.18),
            (cx - u * 0.34, cy - u * 0.14),
        ],
        sw,
        color,
        true,
    );
    p.line(cx, cy + u * 0.18, cx, cy + u * 0.90, sw, color);
}

pub fn sparkle_ai(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.46;
    p.fill_polygon(
        &[
            (cx, cy - u),
            (cx + u * 0.24, cy - u * 0.24),
            (cx + u, cy),
            (cx + u * 0.24, cy + u * 0.24),
            (cx, cy + u),
            (cx - u * 0.24, cy + u * 0.24),
            (cx - u, cy),
            (cx - u * 0.24, cy - u * 0.24),
        ],
        color,
    );
}

pub fn star(p: &Painter, cx: f32, cy: f32, size: f32, filled: bool, color: Rgba) {
    let outer = size * 0.44;
    let inner = outer * 0.44;
    let mut pts = [(0.0f32, 0.0f32); 10];
    for (i, pt) in pts.iter_mut().enumerate() {
        let ang = -std::f32::consts::FRAC_PI_2 + i as f32 * (std::f32::consts::PI / 5.0);
        let r = if i % 2 == 0 { outer } else { inner };
        *pt = (cx + ang.cos() * r, cy + ang.sin() * r);
    }
    if filled {
        p.fill_polygon(&pts, color);
    } else {
        p.stroke_polyline(&pts, s(size) * 0.92, color, true);
    }
}

pub fn trash(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.40;
    let sw = s(size);
    p.line(cx - u * 0.80, cy - u * 0.46, cx + u * 0.80, cy - u * 0.46, sw, color);
    p.line(cx - u * 0.30, cy - u * 0.78, cx + u * 0.30, cy - u * 0.78, sw, color);
    p.stroke_polyline(
        &[
            (cx - u * 0.58, cy - u * 0.46),
            (cx - u * 0.46, cy + u * 0.82),
            (cx + u * 0.46, cy + u * 0.82),
            (cx + u * 0.58, cy - u * 0.46),
        ],
        sw,
        color,
        false,
    );
}

pub fn external_arrow(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.34;
    let sw = s(size);
    p.line(cx - u * 0.85, cy + u * 0.85, cx + u * 0.85, cy - u * 0.85, sw, color);
    p.stroke_polyline(
        &[
            (cx - u * 0.12, cy - u * 0.85),
            (cx + u * 0.85, cy - u * 0.85),
            (cx + u * 0.85, cy + u * 0.12),
        ],
        sw,
        color,
        false,
    );
}

pub fn send_arrow(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.38;
    let sw = s(size) * 1.15;
    p.line(cx, cy + u * 0.88, cx, cy - u * 0.76, sw, color);
    p.stroke_polyline(
        &[
            (cx - u * 0.68, cy - u * 0.08),
            (cx, cy - u * 0.80),
            (cx + u * 0.68, cy - u * 0.08),
        ],
        sw,
        color,
        false,
    );
}

pub fn stop_square(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let w = size * 0.52;
    p.fill_round_rect(
        RectF::new(cx - w * 0.5, cy - w * 0.5, w, w),
        (w * 0.22).max(1.5),
        color,
    );
}

#[allow(dead_code)]
pub fn globe(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let r = size * 0.40;
    let sw = s(size) * 0.92;
    p.stroke_ellipse(cx, cy, r, r, sw, color);
    p.stroke_ellipse(cx, cy, r * 0.46, r, sw * 0.85, color);
    p.line(cx - r * 0.92, cy, cx + r * 0.92, cy, sw * 0.85, color);
}

#[allow(dead_code)]
pub fn clipboard(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.40;
    let sw = s(size);
    p.stroke_round_rect(
        RectF::new(cx - u * 0.72, cy - u * 0.62, u * 1.44, u * 1.50),
        2.0,
        sw,
        color,
    );
    p.fill_round_rect(
        RectF::new(cx - u * 0.34, cy - u * 0.86, u * 0.68, u * 0.42),
        1.5,
        color,
    );
}

#[allow(dead_code)]
pub fn chevron_down(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.28;
    p.stroke_polyline(
        &[(cx - u, cy - u * 0.45), (cx, cy + u * 0.55), (cx + u, cy - u * 0.45)],
        s(size),
        color,
        false,
    );
}

#[allow(dead_code)]
pub fn chevron_right(p: &Painter, cx: f32, cy: f32, size: f32, color: Rgba) {
    let u = size * 0.28;
    p.stroke_polyline(
        &[(cx - u * 0.45, cy - u), (cx + u * 0.55, cy), (cx - u * 0.45, cy + u)],
        s(size),
        color,
        false,
    );
}
