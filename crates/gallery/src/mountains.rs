//! Distant landscape made of horizon bands, faceted ridges and fir trees.
//! Positions depend on the camera, independent of the level's tile scale.
use super::*;

fn paint(rgb: u32, alpha: f32) -> Vec4 {
    Color::rgb(rgb).rgba(alpha)
}
fn filled(l: &mut DrawList, a: Vec2, b: Vec2, bottom: f32, c: Vec4) {
    let left = vec2(a.x, bottom);
    let right = vec2(b.x, bottom);
    l.triangle(a, b, left, c);
    l.triangle(left, b, right, c);
}

pub fn mountains(l: &mut DrawList, size: Vec2, camera: Vec2, time: f32) {
    let h = size.y;
    let w = size.x;
    let sun = vec2(w * 0.71 - camera.x * h * 0.001, h * 0.295);
    l.gradient_rect(
        Rect::new(0., 0., w, h * 0.55),
        paint(0xc37686, 0.09),
        paint(0xffae58, 0.97),
    );
    for i in (1..=12).rev() {
        let r = i as f32 / 12.;
        l.circle(
            sun,
            h * (0.115 + r * 0.33),
            paint(0xffbb64, 0.061 * (1. - r * 0.7)),
        );
    }
    l.circle(sun, h * 0.117, paint(0xffda80, 1.));
    l.circle(sun, h * 0.11, paint(0xffedac, 1.));
    let mut rng = Rng::new(802);
    for _ in 0..32 {
        let drift = time * rng.range(0.0008, 0.003) + camera.x * 0.0025;
        let c = vec2(
            (rng.unit() - drift).rem_euclid(1.38) * w - w * 0.19,
            h * rng.range(0.06, 0.47),
        );
        let a = rng.range(0.022, 0.156) * w;
        let b = rng.range(0.002, 0.014) * h;
        l.ellipse(c, vec2(a, b), paint(0xffcc98, 0.22));
        l.ellipse(
            c + vec2(a * 0.38, -b * 0.92),
            vec2(a * 0.5, b * 0.7),
            paint(0xffcf90, 0.21),
        );
    }
    for i in 0..7 {
        let j = i as f32;
        let v = vec2(
            (w * (0.27 - j * 0.026) + time * 5.).rem_euclid(w.max(1.)),
            h * (0.225 + (j * 2.1).sin() * 0.017 - j * 0.013),
        );
        let r = h * (0.007 + 0.0007 * j);
        let dy = r * (0.3 + 0.46 * (time * 2. + j * 0.8).sin());
        let c = paint(0x69435f, 0.92);
        l.triangle(v, v - vec2(r, dy), v - vec2(0., r * 0.23), c);
        l.triangle(v, v + vec2(r, -dy), v - vec2(0., r * 0.23), c);
    }
    for (layer, (depth, base, height, gap, ink, light)) in [
        (0.005, 0.51, 0.27, 0.31, 0xb06778, 0xd88978),
        (0.012, 0.59, 0.19, 0.26, 0x845473, 0xac6676),
        (0.022, 0.68, 0.15, 0.19, 0x5e406a, 0x755071),
        (0.044, 0.79, 0.13, 0.16, 0x39395b, 0x524063),
        (0.067, 0.93, 0.12, 0.135, 0x202e46, 0x333652),
    ]
    .into_iter()
    .enumerate()
    {
        let dx = h * gap;
        if dx < 0.01 {
            continue;
        }
        let scroll = camera.x * h * depth;
        let first = (scroll / dx).floor() as i32 - 1;
        let point = |i: i32| {
            let k = i as f32 + layer as f32 * 23.7;
            let offset = k * 4.72;
            vec2(
                i as f32 * dx - scroll,
                h * (base
                    - height * (0.38 + offset.sin() * 0.34 + (k * 1.5).cos() * 0.23)
                    - (camera.y - 8.) * depth * 0.29),
            )
        };
        let count = ((w / dx).ceil() as i32).clamp(1, 1024);
        for i in first..=first + count + 1 {
            let a = point(i);
            let b = point(i + 1);
            let turn = a.lerp(b, 0.46) + vec2(0., h * height * 0.12 * (i as f32 * 3.8).sin());
            filled(l, a, turn, h, paint(ink, 1.));
            filled(l, turn, b, h, paint(ink, 1.));
            let rim = if b.y < a.y { b } else { a };
            let offset = if b.y < a.y { -1. } else { 1. };
            l.triangle(
                rim,
                turn,
                rim + vec2(dx * offset * 0.19, height * h * 0.73),
                paint(light, 0.63),
            );
            if layer >= 2 {
                let mut rng =
                    Rng::new((i as u32).wrapping_mul(41731).wrapping_add(layer as u32) as u64);
                let n = if layer == 2 { 6 } else { 4 };
                for j in 0..n {
                    let t = (j as f32 + rng.unit()) / n as f32;
                    let trunk = if t < 0.5 {
                        a.lerp(turn, t * 2.)
                    } else {
                        turn.lerp(b, t * 2. - 1.)
                    };
                    let s = h * depth * rng.range(0.55, 2.6);
                    let tip = trunk - vec2(0., s);
                    for branch in 0..3 {
                        let y = branch as f32 * 0.26;
                        let end = tip + vec2(0., s * (y + 0.55));
                        let side = vec2(s * (0.13 + y * 0.17), 0.);
                        l.triangle(
                            tip + vec2(0., s * y),
                            end + side,
                            end - side,
                            paint(ink, 1.),
                        );
                    }
                }
            }
        }
    }
}
