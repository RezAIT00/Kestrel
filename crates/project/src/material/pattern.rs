//! Periodic procedural texture sets. Height wraps at the tile edges before
//! central differences, so the generated tangents tile with the color map.
use super::{MaterialPattern as P, SIDE};
use glam::{Vec2, Vec3, vec2, vec3};
use kestrel_geometry::Image;
use std::f32::consts::TAU;

#[derive(Clone, Copy)]
struct Texel {
    albedo: Vec3,
    height: f32,
    rough: f32,
    metal: f32,
    ao: f32,
    emission: Vec3,
}
impl Texel {
    fn surface(albedo: Vec3, height: f32, rough: f32, metal: f32, ao: f32) -> Self {
        Self {
            albedo,
            height,
            rough,
            metal,
            ao,
            emission: Vec3::ZERO,
        }
    }
}

fn noise(x: i32, y: i32, seed: u32) -> f32 {
    let mut z = seed ^ (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841);
    z = (z ^ (z >> 16)).wrapping_mul(0x7feb_352d);
    z = (z ^ (z >> 15)).wrapping_mul(0x846c_a68b);
    ((z ^ (z >> 16)) >> 8) as f32 / 16777216.
}
fn tiled(uv: Vec2, x: i32, y: i32, seed: u32) -> f32 {
    let p = uv * vec2(x as f32, y as f32);
    let a = p.floor().as_ivec2();
    let f = p - p.floor();
    let t = f * f * (Vec2::splat(3.) - 2. * f);
    let n = |dx: i32, dy: i32| noise((a.x + dx).rem_euclid(x), (a.y + dy).rem_euclid(y), seed);
    let row = |dy| n(0, dy) * (1. - t.x) + n(1, dy) * t.x;
    row(0) * (1. - t.y) + row(1) * t.y
}
fn smooth(x: f32) -> f32 {
    let v = x.clamp(0., 1.);
    v * v * (3. - 2. * v)
}
fn pixel(p: P, uv: Vec2, seed: u32, fuzz: f32) -> Texel {
    let dark = vec3(0.12, 0.15, 0.19);
    match p {
        P::Checker => {
            let q = uv * 8.;
            let c = if ((q.x.floor() + q.y.floor()) as u32).is_multiple_of(2) {
                Vec3::splat(0.96)
            } else {
                dark
            };
            Texel::surface(c, 0., 0.86, 0., 1.)
        }
        P::Panel => {
            let q = uv * 4.;
            let t = q.fract();
            let center = (t - Vec2::splat(0.5)).abs();
            let wall = (0.5 - center.max_element()).min((0.91 - center.x - center.y) * 0.71);
            let bevel = smooth((wall - 0.014) * 23.);
            let panel = noise(q.x as i32, q.y as i32, seed);
            let bolt = (center - Vec2::splat(0.39)).length();
            let rivet = 1. - smooth((bolt - 0.025) * 90.);
            let stripe =
                smooth((0.024 - (t.y - 0.165).abs()) * 90.) * smooth((0.19 - center.x) * 90.);
            let rim = smooth(1. - (wall - 0.045).abs() * 45.);
            let body = vec3(0.42, 0.49, 0.56) * (0.8 + 0.27 * panel + fuzz * 0.08 + rim * 0.17);
            let color =
                dark.lerp(body, bevel) * (1. - rivet * 0.55) + stripe * vec3(0.18, 0.62, 0.72);
            let mut sample = Texel::surface(
                color,
                bevel * 0.72 - rivet * 0.4 - stripe * 0.3,
                0.53 + 0.25 * fuzz,
                0.85,
                0.38 + 0.62 * bevel,
            );
            sample.emission = Vec3::splat(stripe);
            sample
        }
        P::Brick => {
            let mut q = uv * vec2(4., 8.);
            q.x += (q.y.floor() % 2.) * 0.5;
            let tint = noise(q.x.floor() as i32 % 4, q.y.floor() as i32, seed);
            let centered = (q.fract() - Vec2::splat(0.5)).abs();
            let grit = tiled(uv, 39, 43, seed) + 0.45 * fuzz;
            let bound = vec2(2., 1.) * (Vec2::splat(0.5) - centered);
            let bevel = smooth((bound.min_element() + grit * 0.03 - 0.038) * 17.);
            let clay = vec3(0.68, 0.32, 0.20) * (0.66 + 0.45 * tint + grit * 0.19);
            let c = vec3(0.60, 0.55, 0.46).lerp(clay, bevel);
            Texel::surface(
                c,
                bevel * 1.35 + grit * 0.12,
                0.8 + grit * 0.14,
                0.,
                0.6 + 0.4 * bevel,
            )
        }
        P::Wood => {
            let v = uv.y * 6.;
            let row = v.floor() as i32;
            let knot = noise(1, row, seed);
            let t = (uv.x + knot).fract();
            let warp = tiled(uv, 3, 8, seed) * 0.026;
            let grain = tiled(uv + Vec2::Y * warp, 6, 103, seed);
            let rings = (TAU * (uv.y * 44. + 2. * grain + warp * 55.)).sin();
            let edge = (v.fract().min(1. - v.fract())).min(6. * t.min(1. - t));
            let plank = smooth(edge * 42.);
            let c = vec3(0.76, 0.49, 0.27)
                * (0.67 + 0.33 * knot + grain * 0.21 + rings * 0.066 + fuzz * 0.07);
            Texel::surface(
                c * (0.43 + 0.57 * plank),
                plank * 0.64 + grain * 0.15,
                0.6 + 0.18 * grain,
                0.,
                0.55 + plank * 0.45,
            )
        }
        P::Basalt => {
            let broad = tiled(uv, 5, 5, seed);
            let mid = tiled(uv, 14, 14, seed);
            let fine = tiled(uv, 69, 69, seed);
            let noise = 0.53 * broad + 0.29 * mid + 0.18 * fine;
            let vein = smooth((0.032 - (noise - 0.45).abs()) * 31.);
            let c = vec3(0.23, 0.28, 0.33) * (0.38 + noise + fine * 0.38 + fuzz * 0.09)
                + vein * vec3(0.38, 0.43, 0.43);
            Texel::surface(
                c,
                noise * 2.2 + fuzz * 0.08 + vein * 0.13,
                0.9 - 0.5 * vein,
                0.08,
                0.45 + noise * 0.55,
            )
        }
        P::Carbon => {
            let cell = uv * 16.;
            let t = cell.fract();
            let flip = (cell.x as u32 + cell.y as u32).is_multiple_of(2);
            let (u, v) = if flip { (t.x, t.y) } else { (t.y, t.x) };
            let thread = (u * TAU * 4.).sin();
            let weave = (v * TAU * 0.5).sin();
            let c = vec3(0.23, 0.26, 0.29) * (0.46 + 0.52 * weave + 0.17 * thread + fuzz * 0.14);
            Texel::surface(
                c,
                weave * 0.52 + thread * 0.055,
                0.58 - 0.16 * thread,
                0.77,
                0.55 + 0.45 * weave,
            )
        }
        P::None => unreachable!(),
    }
}

pub(super) fn bake(pattern: P, seed: u32) -> [Image; 5] {
    let mut samples = Vec::with_capacity(SIDE * SIDE);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let uv = vec2(x as f32 + 0.5, y as f32 + 0.5) / SIDE as f32;
            samples.push(pixel(
                pattern,
                uv,
                seed,
                noise(x as i32, y as i32, seed) - 0.5,
            ));
        }
    }
    let mut maps: [Image; 5] = std::array::from_fn(|_| Image {
        width: SIDE as u32,
        height: SIDE as u32,
        rgba: Vec::with_capacity(4 * SIDE * SIDE),
    });
    let height = |x: usize, y: usize| samples[(y % SIDE) * SIDE + x % SIDE].height;
    for (i, a) in samples.iter().enumerate() {
        let (x, y) = (i % SIDE, i / SIDE);
        let normal = vec3(
            height(x + SIDE - 1, y) - height(x + 1, y),
            height(x, y + 1) - height(x, y + SIDE - 1),
            0.82,
        )
        .normalize();
        for (image, c) in maps.iter_mut().zip([
            a.albedo,
            normal * 0.5 + Vec3::splat(0.5),
            vec3(a.ao, a.rough, a.metal),
            a.emission,
            Vec3::splat(a.ao),
        ]) {
            let rgb = (c * 255.).round().to_array().map(|n| n as u8);
            image.rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    maps
}
