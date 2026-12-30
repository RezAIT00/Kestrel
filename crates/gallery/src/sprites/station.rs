//! An original, scalable set of vector props for industrial levels.
use super::*;

fn plate(l: &mut DrawList, p: Vec2, size: Vec2, color: Vec4) {
    l.rect(
        Rect::new(p.x - size.x * 0.5, p.y - size.y * 0.5, size.x, size.y),
        color,
    );
}
fn bolt(l: &mut DrawList, p: Vec2, size: f32, color: Vec4) {
    let pts = [
        vec2(0.19, -0.52),
        vec2(-0.34, 0.08),
        vec2(-0.02, 0.08),
        vec2(-0.2, 0.53),
        vec2(0.35, -0.09),
        vec2(0.041, -0.09),
    ]
    .map(|v| p + v * size);
    let _ = l.polygon(&pts, color);
}
pub(super) fn deck(l: &mut DrawList, c: Vec4, seed: u32) {
    // A low-contrast 4 by 6 deck. Mechanical details stay below the actors.
    let ink = rgba(0x0c1622, c.w);
    let seam = rgba(0x8ca3b5, 0.09 * c.w);
    let mut rng = Rng::new(117 + u64::from(seed));
    plate(l, Vec2::ZERO, Vec2::ONE, ink);
    for j in 0..6 {
        for i in 0..4 {
            let p = vec2(-0.375 + 0.25 * i as f32, (j as f32 - 2.5) / 6.);
            let a = vec2(0.246, 0.163);
            let fill = shade(c, rng.range(0.905, 1.035));
            plate(l, p, a, fill);
            plate(l, p - vec2(0., 0.079), vec2(a.x, 0.003), seam);
            if rng.unit() < 0.24 {
                for k in -2..=2 {
                    let center = p + vec2(0., k as f32 * 0.015);
                    plate(l, center, vec2(0.104, 0.008), shade(fill, 0.62));
                    plate(l, center + vec2(0., 0.005), vec2(0.104, 0.0016), seam);
                }
            } else if rng.unit() < 0.5 {
                for sign in [-1., 1.] {
                    let q = p + vec2(0.096, 0.062) * sign;
                    plate(l, q, vec2(0.018, 0.003), seam);
                }
            }
            let q = p + vec2(-0.123, -0.081);
            plate(l, q, vec2(0.028, 0.018), ink);
            plate(l, q, vec2(0.012, 0.008), shade(c, 1.55));
        }
    }
    for sign in [-1., 1.] {
        let p = vec2(0.408, 0.436) * sign;
        for n in 0..4 {
            let base = p + vec2(n as f32 * 0.028 - 0.049, 0.);
            l.line(
                base - vec2(0.011, -0.014),
                base + vec2(0.011, -0.014),
                0.012,
                alpha(c.lerp(Vec4::ONE, 0.23), 0.48),
            );
        }
    }
}
pub(super) fn wall(l: &mut DrawList, c: Vec4) {
    let ink = rgba(0x08121e, c.w);
    plate(l, vec2(0., 0.11), vec2(1., 1.09), alpha(ink, 0.66));
    plate(l, Vec2::ZERO, Vec2::ONE, ink);
    plate(l, vec2(0., 0.014), vec2(0.985, 0.87), shade(c, 0.49));
    plate(l, vec2(0., -0.07), vec2(0.985, 0.68), c);
    plate(
        l,
        vec2(0., -0.374),
        vec2(0.985, 0.065),
        c.lerp(rgba(0xffffff, c.w), 0.44),
    );
    plate(l, vec2(0., 0.13), vec2(0.988, 0.165), shade(c, 0.74));
    for n in -1..=1 {
        let x = n as f32 * 0.328;
        plate(l, vec2(x, -0.08), vec2(0.175, 0.25), shade(c, 0.35));
        plate(l, vec2(x, -0.08), vec2(0.145, 0.095), rgba(0x95e7ed, c.w));
    }
    for i in 0..=3 {
        let x = (i as f32 - 1.5) * 0.31;
        plate(l, vec2(x, -0.023), vec2(0.046, 0.9), ink);
        plate(l, vec2(x, -0.012), vec2(0.035, 0.8), shade(c, 0.68));
        plate(l, vec2(x, -0.21), vec2(0.035, 0.34), shade(c, 1.2));
    }
}
pub(super) fn field(l: &mut DrawList, c: Vec4, time: f32) {
    plate(l, Vec2::ZERO, Vec2::ONE, alpha(c, 0.13));
    for x in [-0.29, 0., 0.29] {
        let color = alpha(c, 0.88 + 0.12 * (time * 6. + x).sin());
        plate(l, vec2(x, 0.), vec2(0.185, 1.), alpha(color, 0.25));
        plate(l, vec2(x, 0.), vec2(0.085, 1.), color);
        plate(l, vec2(x, 0.), vec2(0.027, 1.), rgba(0xfff1da, c.w));
    }
    let dark = rgba(0x132336, c.w);
    for sign in [-1., 1.] {
        plate(l, vec2(0., sign * 0.42), vec2(1., 0.16), dark);
        plate(l, vec2(0., sign * 0.418), vec2(0.8, 0.093), shade(c, 0.55));
        plate(l, vec2(0., sign * 0.39), vec2(0.66, 0.03), c);
    }
}
pub(super) fn cargo(l: &mut DrawList, c: Vec4) {
    let dark = rgba(0x0a1322, c.w);
    l.rounded_rect(
        Rect::new(-0.48, -0.395, 0.98, 0.97),
        0.075,
        alpha(dark, 0.67),
    );
    l.rounded_rect(Rect::new(-0.5, -0.5, 1., 1.), 0.065, dark);
    l.rounded_rect(
        Rect::new(-0.455, -0.456, 0.91, 0.904),
        0.052,
        shade(c, 0.57),
    );
    l.rounded_rect(Rect::new(-0.455, -0.456, 0.91, 0.79), 0.041, c);
    plate(
        l,
        vec2(0., -0.405),
        vec2(0.84, 0.047),
        c.lerp(rgba(0xffefd8, c.w), 0.42),
    );
    plate(l, vec2(0., -0.038), vec2(0.62, 0.542), shade(c, 0.7));
    for sign in [-1., 1.] {
        l.line(
            vec2(-0.29, 0.22 * sign - 0.04),
            vec2(0.29, -0.22 * sign - 0.04),
            0.073,
            c,
        );
        for side in [-1., 1.] {
            let p = vec2(side * 0.371, sign * 0.333 - 0.024);
            plate(l, p, vec2(0.116, 0.161), shade(c, 0.38));
            plate(l, p, vec2(0.046, 0.046), shade(c, 1.08));
        }
    }
    plate(l, vec2(0., -0.04), vec2(0.28, 0.18), dark);
    for i in -1..=1 {
        let center = vec2(i as f32 * 0.071, -0.04);
        l.line(
            center - vec2(-0.021, 0.051),
            center + vec2(-0.021, 0.051),
            0.036,
            rgba(0xfff5c9, c.w),
        );
    }
}
pub(super) fn relay(l: &mut DrawList, c: Vec4, time: f32) {
    let dark = rgba(0x0a1927, c.w);
    let p = Vec2::ZERO;
    let t = (time * 4.).sin() * 0.5 + 0.5;
    glow(l, p, 0.76 + t * 0.08, c);
    l.circle(p, 0.5, dark);
    l.circle_outline(p, 0.453, 0.055, shade(c, 0.64));
    for n in 0..8 {
        let v = Vec2::from_angle(n as f32 * TAU / 8. + 0.06 * time);
        let a = v.perp() * 0.065;
        l.line(v * 0.449 - a, v * 0.449 + a, 0.042, c);
    }
    l.circle(p, 0.346, shade(c, 0.23));
    l.circle_outline(p, 0.336, 0.029, c);
    l.circle(p, 0.267, shade(c, 0.71 + 0.18 * t));
    bolt(l, p, 0.398, dark);
    bolt(l, p - vec2(0., 0.014), 0.337, rgba(0xffffea, c.w));
}
pub(super) fn airlock(l: &mut DrawList, c: Vec4, time: f32) {
    let dark = rgba(0x0b1726, c.w);
    glow(l, Vec2::ZERO, 0.75, c);
    for (s, k) in [
        (1., dark),
        (0.928, shade(c, 0.48)),
        (0.79, dark),
        (0.655, c),
        (0.593, dark),
    ] {
        l.rounded_rect(Rect::new(-s * 0.5, -s * 0.5, s, s), 0.12 * s, k);
    }
    for i in 0..3 {
        let x = 0.11 * i as f32 - 0.13;
        let w = alpha(c, 0.5 + 0.5 * (time * 4.5 - 2. * i as f32).sin());
        l.polyline(
            &[vec2(x, -0.113), vec2(x + 0.085, 0.), vec2(x, 0.113)],
            false,
            0.044,
            w,
        );
    }
    for side in [-1., 1.] {
        for dir in [-1., 1.] {
            let p = vec2(side * 0.427, dir * 0.253);
            plate(l, p, vec2(0.05, 0.128), c);
            plate(l, vec2(p.y, p.x), vec2(0.128, 0.05), c);
        }
    }
}
pub(super) fn rover(l: &mut DrawList, c: Vec4, time: f32) {
    let ink = rgba(0x081321, c.w);
    let shell = rgba(0xf7f8e8, c.w);
    l.ellipse(vec2(-0.025, 0.08), vec2(0.49, 0.418), alpha(ink, 0.63));
    for sign in [-1., 1.] {
        let v = vec2(0., sign * 0.361);
        l.rounded_rect(Rect::new(-0.338, v.y - 0.127, 0.65, 0.254), 0.09, ink);
        for i in -2..=2 {
            plate(
                l,
                v + vec2(i as f32 * 0.106, 0.),
                vec2(0.065, 0.179),
                rgba(0x3c5063, c.w),
            );
        }
        l.line(vec2(-0.33, 0.), vec2(-0.426, sign * 0.209), 0.041, ink);
        l.circle(vec2(-0.426, sign * 0.209), 0.052, c);
        let lamp = vec2(0.374, 0.19 * sign);
        glow(l, lamp, 0.3, c);
        l.circle(lamp, 0.062, shell);
    }
    l.rounded_rect(Rect::new(-0.393, -0.348, 0.793, 0.696), 0.207, ink);
    l.rounded_rect(
        Rect::new(-0.351, -0.304, 0.711, 0.608),
        0.169,
        shade(shell, 0.65),
    );
    l.rounded_rect(Rect::new(-0.335, -0.304, 0.673, 0.546), 0.169, shell);
    l.rounded_rect(Rect::new(-0.275, -0.247, 0.236, 0.45), 0.104, c);
    l.rounded_rect(Rect::new(-0.012, -0.26, 0.325, 0.49), 0.137, ink);
    let open = if time.rem_euclid(3.7) > 3.55 {
        0.015
    } else {
        0.055
    };
    for sign in [-1., 1.] {
        let p = vec2(0.158, sign * 0.102 - 0.021);
        l.ellipse(p, vec2(open, 0.044), rgba(0x75fff0, c.w));
        l.circle(p + vec2(0.012, -0.009), 0.018, shell);
    }
    l.circle(vec2(-0.164, -0.027), 0.057, shell);
}
pub(super) fn sentry(l: &mut DrawList, c: Vec4, time: f32) {
    let dark = rgba(0x20182e, c.w);
    glow(l, Vec2::ZERO, 0.872, c);
    for i in 0..4 {
        let d = Vec2::from_angle(time * 0.86 + i as f32 * HALF_PI);
        l.triangle(
            d * 0.21 - d.perp() * 0.161,
            d * 0.21 + d.perp() * 0.161,
            d * 0.53,
            c,
        );
        l.circle(d * 0.31, 0.054, dark);
    }
    l.circle(Vec2::ZERO, 0.321, dark);
    l.circle_outline(Vec2::ZERO, 0.265, 0.046, c);
    l.ellipse(Vec2::ZERO, vec2(0.199, 0.077), c);
    l.circle(Vec2::ZERO, 0.059, rgba(0xffecdc, c.w));
}
