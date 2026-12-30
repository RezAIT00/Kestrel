use super::*;

pub(super) fn prop(b: &mut Builder, shape: Shape) {
    match shape {
        Shape::Pine => {
            b.taper(0., 1.19, 0.143, 0.081, 0x76442a);
            for (i, (height, radius, y, color)) in [
                (1.24, 0.82, 0.35, 0x216452),
                (1.15, 0.685, 0.9, 0x28895d),
                (1.25, 0.516, 1.386, 0x47a466),
            ]
            .into_iter()
            .enumerate()
            {
                let mut branch = Mesh::cone(radius, height, 9);
                for vertex in &mut branch.vertices {
                    if vertex.position.y < 0. {
                        let a = vertex.position.x.atan2(vertex.position.z);
                        vertex.position.y += 0.078 * (a * 4.).sin();
                    }
                }
                b.add(
                    branch.flat_shaded().unwrap(),
                    Y * (y + height * 0.5),
                    Q::from_rotation_y(0.486 * i as f32),
                    Vec3::ONE,
                    color,
                );
            }
        }
        Shape::Flower => {
            for (p, h, color) in [
                (v(0.15, 0., 0.06), 0.27, 0xfda735),
                (v(-0.09, 0., 0.15), 0.206, 0xffdf66),
                (v(-0.23, 0., -0.06), 0.293, WHITE),
            ] {
                b.beam(p, p + Y * h, 0.021, 0x508244);
                b.pebble(p + Y * h, v(0.114, 0.085, 0.107), I, color);
                b.pebble(p + Y * 0.076, v(0.197, 0.094, 0.129), I, 0x428752);
            }
        }
        Shape::Rock => {
            let mut rock = Mesh::uv_sphere(1., 7, 5);
            for vert in &mut rock.vertices {
                let p = vert.position;
                let f = 0.88 + 0.13 * (p.x * 11.23 + p.z * 8.74).sin();
                vert.position = v(p.x * f, p.y * (0.8 + p.x * 0.18), p.z * f);
            }
            b.add(
                rock.flat_shaded().unwrap(),
                Vec3::ZERO,
                Q::from_rotation_y(0.48),
                v(0.88, 0.77, 0.74),
                0x74868c,
            );
        }
        Shape::Crystal => {
            let mut shard = Mesh::frustum(0.26, 0.37, 0.421, 6);
            shard = shard.transformed(Mat4::from_translation(Y * 0.12)).unwrap();
            shard
                .append(
                    &Mesh::cone(0.26, 0.31, 6),
                    Mat4::from_translation(Y * 0.485),
                )
                .unwrap();
            shard
                .append(
                    &Mesh::frustum(0.37, 0., 0.48, 6),
                    Mat4::from_translation(-Y * 0.33),
                )
                .unwrap();
            b.add(
                shard.flat_shaded().unwrap(),
                Vec3::ZERO,
                I,
                Vec3::ONE,
                0xffffff,
            );
        }
        Shape::Cloud => {
            for (x, y, z, r) in [
                (-1.17, 0., 0., 0.643),
                (-0.54, 0.147, 0.043, 0.8),
                (0.18, 0.36, 0., 0.97),
                (0.83, 0.14, 0.1, 0.719),
                (1.33, 0.04, 0.14, 0.45),
            ] {
                b.add(
                    Mesh::uv_sphere(1., 12, 8),
                    v(x, y, z),
                    I,
                    v(r, r * 0.72, r * 0.84),
                    0xf2faff,
                );
            }
        }
        Shape::Dock | Shape::Bridge => {
            let bridge = shape == Shape::Bridge;
            for i in 0..13 {
                let z = (i as f32 - 6.) * 0.291;
                let y = if bridge {
                    (1. - (z / 1.95).powi(2)) * 0.3
                } else {
                    0.
                };
                let color = [0xc08754, 0xb67546, 0xcf955e, 0xb5774e][i % 4];
                b.box_rot(
                    v(0., y, z),
                    v(1.364 + (i as f32 * 1.38).sin() * 0.074, 0.103, 0.273),
                    Q::from_rotation_y((i as f32 * 1.31).sin() * 0.018),
                    color,
                );
                for side in [-1., 1.] {
                    let x = side * 0.589;
                    b.brick(v(x, y + 0.056, z), v(0.031, 0.015, 0.031), INK);
                    if i % 4 == 0 {
                        let h = if bridge { 0.71 } else { 0.36 };
                        let p = v(side * 0.695, y, z);
                        b.pole(p - Y * 1.21, p + Y * h, 0.106, 0x6d412c);
                        b.pole(p + Y * h, p + Y * (h + 0.019), 0.103, 0xe1a86e);
                        b.ring(p + Y * (h - 0.084), 0.11, 0.019, I, 0xe0cba3);
                        b.ring(p + Y * (h - 0.138), 0.11, 0.019, I, 0xe0cba3);
                        if bridge && i > 0 {
                            let dz = z - 1.164;
                            b.beam(
                                p + Y * 0.59,
                                v(side * 0.695, (1. - (dz / 1.95).powi(2)) * 0.3 + 0.59, dz),
                                0.066,
                                WOOD,
                            );
                        }
                    }
                }
            }
            for sign in [-1., 1.] {
                b.brick(v(sign * 0.489, -0.11, 0.), v(0.16, 0.21, 3.84), 0x79432a);
            }
        }
        Shape::Sailboat => {
            b.add(
                Mesh::frustum(1., 0.595, 0.49, 12).flat_shaded().unwrap(),
                Y * 0.041,
                I,
                v(1.48, 1., 0.581),
                NAVY,
            );
            b.add(
                Mesh::cylinder(1., 0.123, 12),
                Y * 0.289,
                I,
                v(1.52, 1., 0.596),
                WHITE,
            );
            b.add(
                Mesh::cylinder(1., 0.06, 12),
                Y * 0.376,
                I,
                v(1.36, 1., 0.494),
                0xaf7142,
            );
            b.pole(Y * 0.331, Y * 2.95, 0.045, WOOD);
            b.pole(v(-1.13, 0.633, 0.), v(0.09, 0.633, 0.), 0.031, INK);
            let a = v(-0.067, 2.711, 0.);
            let l = v(-1.13, 0.7, 0.);
            let c = v(-0.067, 0.668, 0.);
            for i in 0..5 {
                let t = i as f32 / 5.;
                let t1 = t + 0.2;
                let strip = |p: Vec3, f: f32| a.lerp(p, f) + Z * (0.116 * (PI * f).sin());
                let [p, q, r, s] = [strip(l, t), strip(c, t), strip(c, t1), strip(l, t1)];
                let color = if i % 2 == 0 { WHITE } else { 0xe44731 };
                b.cloth(p, q, r, color);
                b.cloth(p, r, s, color);
            }
            b.cloth(
                v(0.1, 2.412, 0.),
                v(0.1, 0.741, 0.),
                v(1.18, 0.536, 0.016),
                WHITE,
            );
            b.flag(Y * 2.94, 0.608, RED);
            b.pole(Y * 2.701, v(1.32, 0.415, 0.), 0.012, INK);
        }
        Shape::Buoy => {
            b.taper(-0.196, 0.45, 0.36, 0.275, RED);
            b.taper(0.254, 0.11, 0.275, 0.18, WHITE);
            b.taper(0.36, 0.111, 0.18, 0.14, RED);
            b.pole(Y * 0.428, Y * 1.034, 0.032, INK);
            b.pebble(Y * 1.034, Vec3::splat(0.094), I, RED);
            b.ring(Y * 0.029, 0.322, 0.035, I, INK);
        }
        Shape::Pilot => {
            for sign in [-1., 1.] {
                b.brick(v(sign * 0.101, 0.099, 0.04), v(0.154, 0.184, 0.221), INK);
                b.pole(
                    v(sign * 0.203, 0.453, 0.),
                    v(sign * 0.298, 0.278, 0.068),
                    0.081,
                    0xf2a62a,
                );
                b.pebble(v(sign * 0.3, 0.271, 0.07), Vec3::splat(0.075), I, INK);
            }
            b.taper(0.148, 0.37, 0.23, 0.171, GOLD);
            b.brick(v(0., 0.378, -0.218), v(0.281, 0.331, 0.13), WOOD);
            b.pebble(Y * 0.674, v(0.28, 0.262, 0.259), I, 0xf6ac2e);
            b.pebble(v(0., 0.667, 0.121), v(0.263, 0.158, 0.182), I, INK);
            for s in [-1., 1.] {
                b.pebble(
                    v(s * 0.085, 0.681, 0.29),
                    v(0.029, 0.043, 0.021),
                    I,
                    0x8dfff1,
                );
            }
            b.ring(Y * 0.49, 0.19, 0.05, I, RED);
            b.drum(Y * 0.822, 0.351, 0.049, GOLD);
            b.taper(0.831, 0.135, 0.251, 0.186, 0xf6b230);
        }
        Shape::Drone => {
            b.pebble(Vec3::ZERO, v(0.254, 0.187, 0.231), I, 0xf6ede1);
            b.pebble(Z * 0.115, v(0.22, 0.127, 0.143), I, INK);
            b.pebble(Z * 0.246, v(0.091, 0.059, 0.03), I, 0x5ff6e7);
            for s in [-1., 1.] {
                b.brick(X * s * 0.236, v(0.33, 0.069, 0.11), NAVY);
                b.ring(v(s * 0.381, 0.071, 0.), 0.163, 0.038, I, 0xe96c37);
                b.drum(v(s * 0.381, 0.071, 0.), 0.112, 0.016, 0xa5cecc);
            }
        }
        Shape::Crate => {
            b.brick(Vec3::ZERO, Vec3::splat(0.932), 0xa5643c);
            for i in 0..4 {
                let q = Q::from_rotation_y(HALF_PI * i as f32);
                for x in [-0.424, 0.424] {
                    b.box_rot(q * v(x, 0., 0.458), v(0.131, 1., 0.102), q, 0xd39456);
                }
                for y in [-0.431, 0.431] {
                    b.box_rot(q * v(0., y, 0.458), v(0.784, 0.131, 0.102), q, 0xcc8d50);
                }
                b.beam(
                    q * v(-0.346, -0.346, 0.456),
                    q * v(0.346, 0.346, 0.456),
                    0.106,
                    0xc38750,
                );
            }
        }
        _ => unreachable!("handled by gallery mesh dispatcher"),
    }
}
