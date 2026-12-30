//! Mechanical kit. Local Y is up and the gate faces +Z.
use super::*;
const STEEL: u32 = 0x596b7e;
const DARK: u32 = 0x202b3c;
const SHELL: u32 = 0xd5e1de;
const COPPER: u32 = 0xe46c2b;
const MINT: u32 = 0x76fff4;

fn sector(b: &mut Builder, radii: [f32; 2], depth: [f32; 2], angles: [f32; 2], color: u32) {
    let [r0, r1] = radii;
    let [back, front] = depth;
    let [from, to] = angles;
    let ring = |angle: f32| {
        let (s, c) = angle.sin_cos();
        let axis = v(c, s, 0.);
        [
            axis * r0 + Z * back,
            axis * r1 + Z * back,
            axis * r1 + Z * front,
            axis * r0 + Z * front,
        ]
    };
    let mut prev = ring(from);
    b.quad(prev[0], prev[1], prev[2], prev[3], color);
    let steps = ((to - from) * 12.).ceil().max(1.) as u32;
    for i in 1..=steps {
        let next = ring(from + (to - from) * i as f32 / steps as f32);
        for j in 0..4 {
            let k = (j + 1) % 4;
            b.quad(prev[j], next[j], next[k], prev[k], color);
        }
        prev = next;
    }
    b.quad(prev[3], prev[2], prev[1], prev[0], color);
}

pub(super) fn iris(b: &mut Builder) {
    // Alternating ceramic armour and exposed dark actuator cages.
    for (r, z, col) in [
        ([1.81, 2.58], [-0.29, 0.17], DARK),
        ([1.79, 1.88], [0.16, 0.27], STEEL),
        ([2.53, 2.63], [-0.23, 0.24], STEEL),
        ([2.35, 2.42], [0.18, 0.25], COPPER),
    ] {
        sector(b, r, z, [0., TAU], col);
    }
    for i in 0..16 {
        let center = TAU * i as f32 / 16.;
        let to = |a: f32| [center - a, center + a];
        let q = Q::from_rotation_z(center);
        let col = if i % 4 == 0 {
            COPPER
        } else if i % 2 == 0 {
            0x9dafbd
        } else {
            SHELL
        };
        sector(b, [2.02, 2.48], [0.19, 0.39], to(0.178), col);
        sector(
            b,
            [2.12, 2.45],
            [0.39, 0.425],
            to(0.14),
            if i % 4 == 0 { 0xffad36 } else { col },
        );
        sector(b, [1.87, 1.97], [0.18, 0.31], to(0.164), 0x172539);
        for j in [-1., 1.] {
            b.box_rot(
                q * v(2.27, j * 0.315, 0.424),
                v(0.11, 0.046, 0.048),
                q,
                DARK,
            );
        }
        if i % 2 == 0 {
            for j in -1..=1 {
                b.box_rot(
                    q * v(2.34, 0.09 * j as f32, 0.437),
                    v(0.14, 0.04, 0.032),
                    q,
                    DARK,
                );
            }
        } else {
            b.box_rot(q * v(2.29, 0., 0.437), v(0.072, 0.39, 0.024), q, STEEL);
        }
    }
}
pub(super) fn pylon(b: &mut Builder) {
    let cross = |side: f32, h: f32| v(side, h, side);
    for (y, h, size, col) in [
        (0.16, 0.32, 1.54, DARK),
        (0.42, 0.2, 1.38, STEEL),
        (2.4, 3.8, 1.04, DARK),
        (4.32, 0.25, 1.34, STEEL),
        (4.57, 0.25, 1.5, DARK),
        (4.76, 0.12, 1.38, COPPER),
    ] {
        b.brick(Y * y, cross(size, h), col);
    }
    for i in 0..4 {
        let q = Q::from_rotation_y(i as f32 * HALF_PI);
        let mut plate = |pos: Vec3, size: Vec3, color| b.box_rot(q * pos, size, q, color);
        plate(v(0., 1.22, 0.53), v(0.8, 1.31, 0.21), SHELL);
        plate(v(0., 0.81, 0.65), v(0.53, 0.27, 0.036), DARK);
        for z in 0..3 {
            plate(
                v(0., 0.71 + z as f32 * 0.09, 0.686),
                v(0.46, 0.045, 0.055),
                STEEL,
            );
        }
        plate(v(0., 2.08, 0.53), v(0.8, 0.26, 0.2), COPPER);
        plate(v(0., 2.71, 0.515), v(0.8, 0.92, 0.09), STEEL);
        plate(v(0., 2.71, 0.56), v(0.53, 0.72, 0.09), DARK);
        plate(v(0., 2.71, 0.61), v(0.1, 0.56, 0.04), MINT);
        plate(v(0., 3.66, 0.55), v(0.8, 0.9, 0.25), SHELL);
        plate(v(0., 3.66, 0.68), v(0.51, 0.1, 0.03), COPPER);
        for x in [-0.49, 0.49] {
            plate(v(x, 2.34, 0.51), v(0.12, 3.62, 0.19), 0x768a99);
        }
    }
}
pub(super) fn conduit(b: &mut Builder) {
    for (y, r, col) in [
        (-0.16, 0.118, STEEL),
        (0.14, 0.112, COPPER),
        (0.36, 0.05, 0x97b1be),
    ] {
        b.pole(v(-2., y, 0.), v(2., y, 0.), r, col);
        for x in [-1.25, 1.25] {
            b.pole(v(x - 0.055, y, 0.), v(x + 0.055, y, 0.), r + 0.034, DARK);
        }
    }
    for x in [-1.89, 0., 1.89] {
        b.brick(v(x, 0.06, 0.), v(0.12, 0.94, 0.34), DARK);
        b.brick(v(x, 0.06, 0.18), v(0.061, 0.63, 0.042), STEEL);
    }
}
pub(super) fn cradle(b: &mut Builder) {
    for (y, r, h, col) in [
        (0.04, 0.81, 0.08, DARK),
        (0.13, 0.72, 0.1, STEEL),
        (0.195, 0.61, 0.03, DARK),
        (0.22, 0.34, 0.05, 0xf59d20),
    ] {
        b.drum(Y * y, r, h, col);
    }
    for i in 0..12 {
        let a = TAU * i as f32 / 12.;
        let q = Q::from_rotation_y(a);
        b.box_rot(
            q * v(0.67, 0.2, 0.),
            v(0.22, 0.07, 0.16),
            q,
            if i % 3 == 0 { COPPER } else { SHELL },
        );
    }
}
pub(super) fn cell(b: &mut Builder) {
    let mut core = Mesh::frustum(0.165, 0.23, 0.52, 6);
    core.append(
        &Mesh::cone(0.165, 0.24, 6),
        Mat4::from_translation(Y * 0.38),
    )
    .unwrap();
    core.append(
        &Mesh::frustum(0.23, 0., 0.21, 6),
        Mat4::from_translation(-Y * 0.365),
    )
    .unwrap();
    b.add(
        core.flat_shaded().unwrap(),
        Vec3::ZERO,
        I,
        Vec3::ONE,
        0xffcc40,
    );
    for i in 0..3 {
        let q = Q::from_rotation_y(i as f32 * TAU / 3.);
        b.box_rot(q * v(0.325, 0., 0.), v(0.062, 0.47, 0.078), q, 0xff8318);
    }
    b.ring(Vec3::ZERO, 0.407, 0.018, Q::from_rotation_x(0.45), 0xffad19);
}
pub(super) fn chevrons(b: &mut Builder) {
    for j in 0..2 {
        let z = 0.31 * j as f32 - 0.275;
        for sign in [-1., 1.] {
            b.beam(v(0., 0., z), v(sign * 0.42, 0., z + 0.24), 0.088, 0xffffff);
        }
    }
}
