use super::*;
mod station;
use kestrel::{
    math::Affine2,
    project::{Environment, Glyph, SpriteStyle},
};

fn rgba(n: u32, a: f32) -> Vec4 {
    Color::rgb(n).rgba(a)
}
fn alpha(c: Vec4, a: f32) -> Vec4 {
    c.truncate().extend(c.w * a)
}
fn shade(c: Vec4, f: f32) -> Vec4 {
    (c.truncate() * f).extend(c.w)
}
fn glow(l: &mut DrawList, p: Vec2, r: f32, c: Vec4) {
    for i in (1..=8).rev() {
        let t = i as f32 / 8.;
        l.circle(p, r * t, alpha(c, 0.118 * (1. - t * 0.9)));
    }
}

pub fn backdrop(l: &mut DrawList, env: Environment, size: Vec2, time: f32) {
    l.gradient_rect(
        Rect::new(0., 0., size.x, size.y),
        env.sky.rgba(1.),
        env.horizon.rgba(1.),
    );
    if env.stars {
        let mut rng = Rng::new(1527);
        for _ in 0..56 {
            let t = rng.unit();
            let p = vec2(
                size.x * t,
                size.y * (0.82 - t * 0.63 + rng.range(-0.19, 0.19)),
            );
            let c = if t > 0.58 { 0x805ade } else { 0x6357ad };
            l.ellipse(
                p,
                vec2(
                    size.x * rng.range(0.04, 0.25),
                    size.y * rng.range(0.07, 0.29),
                ),
                rgba(c, 0.029),
            );
        }
        for _ in 0..540 {
            let p = vec2(size.x * rng.unit(), size.y * rng.unit());
            let r = rng.range(0.47, 1.24);
            let flicker = 0.82 + 0.18 * (time * 1.6 + p.x).sin();
            let color = rgba(
                [0xfaf4ff, 0xb4abff, 0x7ecaf0, 0xffd0de][rng.index(4).unwrap()],
                rng.range(0.28, 0.92) * flicker,
            );
            if rng.unit() < 0.042 {
                let a = vec2(r * 3.2, 0.);
                let b = vec2(0., r * 4.5);
                l.line(p - a, p + a, 0.95, color);
                l.line(p - b, p + b, 0.95, color);
                l.circle(p, r * 3., alpha(color, 0.135));
            }
            l.circle(p, r, color);
        }
    }
}

/// Render a unit sprite centred on its origin, using an absolute pixel transform.
pub fn sprite(l: &mut DrawList, style: SpriteStyle, model: Affine2, time: f32, seed: u32) {
    let origin = Vec2::ZERO;
    let c = style.color.rgba(style.opacity);
    let white = rgba(0xfff7ed, c.w);
    let dark = rgba(0x14192e, c.w);
    l.push_transform(model);
    match style.shape {
        Glyph::Deck => station::deck(l, c, seed),
        Glyph::Bulkhead => station::wall(l, c),
        Glyph::Field => station::field(l, c, time),
        Glyph::Cargo => station::cargo(l, c),
        Glyph::Relay => station::relay(l, c, time),
        Glyph::Rover => station::rover(l, c, time),
        Glyph::Airlock => station::airlock(l, c, time),
        Glyph::Sentry => station::sentry(l, c, time),
        Glyph::Scout => {
            let sway = (time * 3.3).sin() * 0.016;
            let ink = rgba(0x30273d, c.w);
            l.ellipse(
                vec2(0., 0.382),
                vec2(0.39, 0.124),
                rgba(0x132a3a, 0.32 * c.w),
            );
            for sign in [-1., 1.] {
                l.ellipse(vec2(sign * 0.138, 0.338), vec2(0.113, 0.121), ink);
                l.ellipse(
                    vec2(sign * 0.138, 0.339),
                    vec2(0.08, 0.077),
                    rgba(0x75483a, c.w),
                );
            }
            l.triangle(
                vec2(-0.13, 0.12),
                vec2(-0.55, 0.19 + sway),
                vec2(-0.32, 0.32 + sway),
                rgba(0xffaf36, c.w),
            );
            l.ellipse(vec2(0., 0.213), vec2(0.294, 0.184), ink);
            l.ellipse(vec2(0., 0.207), vec2(0.25, 0.15), rgba(0x448697, c.w));
            l.ellipse(
                vec2(0., 0.128 + sway),
                vec2(0.303, 0.106),
                rgba(0xffc550, c.w),
            );
            l.circle(vec2(0., 0.233 + sway), 0.052, rgba(0xffda70, c.w));
            l.ellipse(vec2(0., -0.14 + sway), vec2(0.394, 0.347), ink);
            l.ellipse(vec2(0., -0.144 + sway), vec2(0.356, 0.308), shade(c, 0.7));
            l.ellipse(vec2(0., -0.175 + sway), vec2(0.352, 0.282), c);
            l.ellipse(
                vec2(-0.1, -0.348 + sway),
                vec2(0.105, 0.042),
                alpha(white, 0.54),
            );
            l.ellipse(
                vec2(0., -0.046 + sway),
                vec2(0.265, 0.178),
                rgba(0xffba73, c.w),
            );
            l.ellipse(vec2(0., -0.035 + sway), vec2(0.243, 0.158), ink);
            for sign in [-1., 1.] {
                l.ellipse(
                    vec2(sign * 0.105, -0.035 + sway),
                    vec2(0.036, 0.054),
                    rgba(0xffe39c, c.w),
                );
            }
            l.circle(vec2(0.32, 0.226 + sway), 0.085, ink);
            l.circle(vec2(0.32, 0.226 + sway), 0.058, rgba(0xffd84f, c.w));
        }
        Glyph::Rect => l.rect(Rect::new(-0.5, -0.5, 1., 1.), c),
        Glyph::Disc => l.circle(origin, 0.5, c),
        Glyph::Orb => {
            glow(l, origin, 0.84, alpha(c, 0.74));
            l.circle(origin, 0.5, shade(c, 0.6));
            l.circle(vec2(-0.043, -0.041), 0.436, c);
            l.circle(vec2(-0.14, -0.13), 0.245, alpha(white, 0.23));
            l.circle(vec2(-0.18, -0.18), 0.109, white);
            l.circle_outline(origin, 0.451, 0.032, alpha(white, 0.64));
        }
        Glyph::Ship => {
            let p = vec2(-0.34, 0.);
            let a = 0.26 + 0.08 * (time * 26.).sin();
            glow(l, p, 0.57, c);
            l.triangle(vec2(-0.21, -0.096), vec2(-0.21, 0.096), p - Vec2::X * a, c);
            l.triangle(
                vec2(-0.22, -0.044),
                vec2(-0.22, 0.044),
                p - Vec2::X * (a * 0.58),
                white,
            );
            for sign in [-1., 1.] {
                let tail = vec2(-0.43, sign * 0.38);
                l.triangle(vec2(0.23, 0.), tail, vec2(-0.17, 0.), shade(c, 0.61));
                l.triangle(vec2(0.31, 0.), tail, vec2(-0.195, sign * 0.126), c);
                l.line(tail, vec2(-0.06, sign * 0.196), 0.025, white);
                l.triangle(
                    vec2(-0.36, sign * 0.102),
                    vec2(0.51, 0.),
                    vec2(-0.272, sign * 0.221),
                    shade(white, if sign > 0. { 0.65 } else { 0.98 }),
                );
                l.line(
                    vec2(-0.27, sign * 0.136),
                    vec2(-0.18, sign * 0.137),
                    0.061,
                    dark,
                );
                l.line(
                    vec2(-0.368, sign * 0.142),
                    vec2(-0.285, sign * 0.142),
                    0.044,
                    c,
                );
            }
            l.triangle(
                vec2(-0.25, -0.14),
                vec2(0.524, 0.),
                vec2(-0.25, 0.14),
                white,
            );
            l.ellipse(vec2(0.027, 0.), vec2(0.19, 0.097), dark);
            l.ellipse(vec2(0.042, -0.016), vec2(0.141, 0.054), shade(c, 0.7));
            l.ellipse(vec2(0.115, -0.038), vec2(0.034, 0.013), white);
        }
        Glyph::Star => {
            glow(l, origin, 1., alpha(c, 0.94));
            let r = 0.42 + 0.061 * (time * 3.1 + seed as f32).sin();
            for i in 0..8 {
                let tip = |k: u32| {
                    Vec2::from_angle(TAU * k as f32 / 8.)
                        * (if k.is_multiple_of(2) { r } else { 0.156 })
                };
                l.triangle(
                    origin,
                    tip(i),
                    tip(i + 1),
                    if i % 2 == 0 { c } else { shade(c, 0.826) },
                );
            }
            l.circle(origin, 0.124, white);
            l.circle_outline(origin, 0.516, 0.013, alpha(c, 0.67));
        }
        Glyph::Hexagon | Glyph::Asteroid => {
            let mut rng = Rng::new(seed.into());
            let hex = style.shape == Glyph::Hexagon;
            let n = if hex { 6 } else { 12 };
            let mut pts = [Vec2::ZERO; 12];
            for (i, p) in pts.iter_mut().take(n).enumerate() {
                *p = Vec2::from_angle(TAU * i as f32 / n as f32)
                    * if hex { 0.5 } else { rng.range(0.394, 0.52) };
            }
            for i in 0..n {
                let p = pts[i];
                let q = pts[(i + 1) % n];
                l.triangle(
                    origin,
                    p,
                    q,
                    if hex { c } else { shade(c, 0.76 - p.y * 0.56) },
                );
                if !hex {
                    l.triangle(p, q, q * 0.73, shade(c, 1. - p.y * 0.66));
                }
            }
            if !hex {
                l.polyline(&pts[..n], true, 0.024, shade(c, 0.51));
                for (x, y, r) in [
                    (-0.127, -0.129, 0.116),
                    (0.165, 0.114, 0.133),
                    (-0.138, 0.212, 0.056),
                    (0.153, -0.192, 0.038),
                ] {
                    l.circle(vec2(x, y + 0.019), r, shade(c, 1.09));
                    l.circle(vec2(x, y), r, shade(c, 0.51));
                    l.circle(vec2(x, y + 0.025), r * 0.76, shade(c, 0.62));
                }
            }
        }
        Glyph::Planet => {
            l.push_transform(Affine2::from_angle(-0.329));
            glow(l, origin, 0.836, c);
            let ring = |l: &mut DrawList, start: f32| {
                for (r, width, col) in [
                    (0.615, 0.033, c),
                    (0.664, 0.03, rgba(0xf7b5c0, c.w)),
                    (0.729, 0.008, c),
                    (0.757, 0.012, rgba(0xffd9ba, c.w)),
                ] {
                    let points: [Vec2; 57] = std::array::from_fn(|i| {
                        let a = start + PI * i as f32 / 56.;
                        vec2(a.cos() * r, a.sin() * r * 0.245)
                    });
                    l.polyline(&points, false, width, alpha(col, 0.71));
                }
            };
            ring(l, PI);
            l.circle(origin, 0.49, shade(c, 0.64));
            for i in 0..43 {
                let top = (i as f32 / 43. - 0.5) * 0.96;
                let y = top + 0.011;
                let x = (0.48_f32.powi(2) - y * y).max(0.).sqrt();
                let t = ((i * 17) % 5) as f32;
                l.line(
                    vec2(-x, y),
                    vec2(x, y),
                    0.024,
                    shade(c, 0.84 - y * 0.67 + t * 0.028),
                );
            }
            l.circle_outline(origin, 0.486, 0.014, alpha(white, 0.48));
            l.ellipse(
                vec2(0.118, 0.145),
                vec2(0.32, 0.207),
                rgba(0x472460, 0.18 * c.w),
            );
            ring(l, 0.);
            l.pop_transform();
        }
        Glyph::Gate => {
            for i in 0..12 {
                let angle = i as f32 * TAU / 12.;
                let points: [Vec2; 10] =
                    std::array::from_fn(|k| Vec2::from_angle(angle + k as f32 * 0.044) * 0.45);
                l.polyline(&points, false, 0.032, alpha(c, 0.51));
                l.circle(points[0] * 1.1, 0.013, c);
            }
            l.circle_outline(origin, 0.401, 0.009, alpha(c, 0.68));
        }
        Glyph::Comet => {
            for (w, d, opacity) in [(0.12, 1.32, 0.16), (0.075, 0.98, 0.54), (0.03, 0.74, 0.94)] {
                l.triangle(
                    vec2(0., w),
                    vec2(0., -w),
                    vec2(-d, -d * 0.38),
                    alpha(c, opacity),
                );
            }
            glow(l, origin, 0.35, c);
            l.circle(origin, 0.071, white);
        }
    }
    l.pop_transform();
}
