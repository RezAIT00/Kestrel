use super::*;
use kestrel::{
    math::IVec2,
    terrain::{Generator, Preset},
};

pub(super) fn terrain(shape: Shape) -> Mesh {
    let preset = if shape == Shape::Meadow {
        Preset::Meadow
    } else {
        Preset::Archipelago
    };
    let generator = Generator::new(42, preset);
    let mut options = generator.preset.mesh_options();
    options.lod = 0;
    let mut terrain = generator.chunk_mesh(IVec2::ZERO, 64, 1., options).unwrap();
    let center = terrain.bounds().unwrap().center();
    for p in &mut terrain.vertices {
        p.position = (p.position - center) * 0.25;
    }
    terrain
}

fn coast(a: f32) -> Vec3 {
    let (s, c) = a.sin_cos();
    let k =
        1. + 0.042 * (3. * a + 1.35).sin() + 0.036 * (5. * a + 0.8).sin() + 0.017 * (12. * a).cos();
    v(c * 6.58 * k, 0., s * 5.13 * k)
}

pub(super) fn island(b: &mut Builder) {
    let n = 54;
    let mut rng = Rng::new(715);
    let mut band = |scale: f32, y: f32, noise: f32| -> Vec<Vec3> {
        (0..n)
            .map(|i| {
                coast(TAU * i as f32 / n as f32) * (scale + rng.range(-noise, noise))
                    + Y * (y + rng.range(-noise, noise) * 0.84)
            })
            .collect()
    };
    let head = band(0.831, 0., 0.009);
    let grassy = band(0.863, -0.069, 0.012);
    let edge = band(0.891, -0.174, 0.014);
    let rock = band(0.916, -0.403, 0.023);
    let sand = band(1.016, -0.478, 0.021);
    let beach = band(1.091, -0.775, 0.025);
    let base = band(1.119, -1.461, 0.02);
    for i in 0..n {
        let j = (i + 1) % n;
        let grass = [0x94bd59, 0x95bd58, 0x94bd58][i % 3];
        b.tri(Vec3::ZERO, head[j], head[i], grass);
        for (top, bottom, palette) in [
            (&head, &grassy, [0x86ac47, 0x94ba53, 0x9cc65c]),
            (&grassy, &edge, [0x728f43, 0x658b46, 0x86a754]),
            (&edge, &rock, [0x95684c, 0x996e58, 0x795342]),
            (&rock, &sand, [0xe0b373, 0xe2b680, 0xe9bd82]),
            (&sand, &beach, [0xe1b478, 0xe2b875, 0xe6bd87]),
            (&beach, &base, [0x859786, 0x9d9b84, 0x669386]),
        ] {
            b.quad(
                top[i],
                top[j],
                bottom[j],
                bottom[i],
                palette[rng.index(3).unwrap()],
            );
        }
    }
    // Packed-dirt paths between doors and the jetty. Slightly irregular edges
    // keep the silhouette natural without requiring a terrain texture.
    fn path(b: &mut Builder, points: &[(f32, f32)], width: f32, y: f32) {
        let mut prev = None;
        for (i, &(x, z)) in points.iter().enumerate() {
            let (ax, az) = points[i.saturating_sub(1)];
            let (bx, bz) = points[(i + 1).min(points.len() - 1)];
            let side = v(bz - az, 0., ax - bx).normalize() * width;
            let p = v(x, y, z);
            let (left, right) = (p - side, p + side);
            if let Some((l, r)) = prev {
                b.quad(l, left, right, r, 0xdac080);
            }
            prev = Some((left, right));
        }
    }
    path(
        b,
        &[
            (-2.6, -0.1),
            (-2.6, 0.72),
            (-1.69, 1.64),
            (-0.27, 2.18),
            (0.48, 2.39),
            (1.74, 2.58),
            (2.7, 3.39),
            (2.73, 4.02),
        ],
        0.384,
        0.013,
    );
    path(
        b,
        &[(1.17, 0.49), (1.06, 1.23), (0.83, 2.07), (0.44, 2.45)],
        0.321,
        0.016,
    );
    // A low fence at the cliff and patches of tussock grass.
    let mut prev = None;
    for i in 0..11 {
        let a = 3.65 + i as f32 * 0.124;
        let p = coast(a) * 0.765;
        b.brick(p + Y * 0.265, v(0.112, 0.59, 0.11), 0xa77348);
        if let Some(last) = prev {
            for h in [0.21, 0.42] {
                b.beam(last + Y * h, p + Y * h, 0.079, 0xd6a968);
            }
        }
        prev = Some(p);
    }
    for _ in 0..177 {
        let p = coast(rng.unit() * TAU) * rng.range(0.42, 0.81);
        if p.z > 0.2 && p.x.abs() < 3.28 {
            continue;
        }
        let col = [0x89ab44, 0xb6d567, 0x77a244][rng.index(3).unwrap()];
        for k in 0..3 {
            let h = rng.range(0.067, 0.203);
            let offset = X * (k as f32 - 1.) * 0.051;
            b.cloth(
                p + offset - X * 0.039,
                p + offset + X * 0.039,
                p + offset * 2. + Y * h + Z * 0.033,
                col,
            );
        }
    }
    for _ in 0..88 {
        let p = coast(rng.unit() * TAU) * rng.range(0.934, 1.057) - Y * 0.531;
        let r = rng.range(0.045, 0.23);
        b.pebble(
            p,
            v(r, r * 0.77, r * 0.78),
            Q::from_rotation_y(rng.unit() * TAU),
            0xc59565,
        );
    }
}

pub(super) fn sea(b: &mut Builder) {
    let mut rng = Rng::new(448);
    // Broad, shallow rings hug the same outline as the beach. Each ring
    // interpolates its vertex colors toward the next offshore swatch.
    let profile = [
        (0., 0x77dbca),
        (1.037, 0x7addca),
        (1.084, 0x96e6d1),
        (1.19, 0x5fdac4),
        (1.52, 0x2bc4c4),
        (2.04, 0x20a7bb),
        (3.56, 0x248caa),
        (6.4, 0x307fa5),
        (12.0, 0x5499bd),
        (22., 0x86bed6),
        (50., 0xb2d7e3),
    ];
    let n = 78;
    for (i, &(factor, color)) in profile.iter().enumerate() {
        for k in 0..n {
            let p = coast(TAU * k as f32 / n as f32) * factor;
            let shade = if i < 6 { rng.range(0.971, 1.025) } else { 1. };
            let mut vert = Vertex::new(p, Y, vec2(p.x, p.z));
            vert.color = (Color::rgb(color).0 * shade).extend(1.);
            b.mesh.vertices.push(vert);
            if i > 0 {
                let a = (i - 1) * n + k;
                let d = (i - 1) * n + (k + 1) % n;
                if i > 1 {
                    b.mesh.indices.extend([a, d, d + n].map(|i| i as u32));
                }
                b.mesh.indices.extend([a, d + n, a + n].map(|i| i as u32));
            }
        }
    }
    for i in 0..168 {
        if rng.unit() < 0.23 {
            continue;
        }
        let a = i as f32 * TAU / 168.;
        let p = coast(a) * 1.081;
        let tangent = (coast(a + 0.01) - coast(a - 0.01)).normalize();
        let normal = Y.cross(tangent);
        let length = rng.range(0.083, 0.277);
        let w = rng.range(0.037, 0.118);
        let c = p + Y * 0.011;
        b.quad(
            c - tangent * length,
            c + tangent * length,
            c + tangent * length + normal * w,
            c - tangent * length + normal * w * 0.62,
            0xd8f9db,
        );
    }
    for _ in 0..396 {
        let a = TAU * rng.unit();
        let p = coast(a) * rng.range(1.115, 3.6) + Y * 0.018;
        let d = Q::from_rotation_y(0.46) * X * rng.range(0.064, 0.354);
        let w = Q::from_rotation_y(0.46) * Z * rng.range(0.009, 0.048);
        let tint = [0x52caca, 0x60d3d0, 0x9ae6dc, 0xbff0e3][rng.index(4).unwrap()];
        b.quad(p - d, p + w, p + d, p - w, tint);
    }
}
