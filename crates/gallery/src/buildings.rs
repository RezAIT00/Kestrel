use super::*;

pub(super) fn beacon(b: &mut Builder) {
    // Stepped plinth, tapered masonry, alternating limewash and vermilion.
    for (y, h, r0, r1, c) in [
        (-0.06, 0.23, 1.22, 1.22, 0x6e7780),
        (0.16, 0.18, 1.16, 1.1, 0xa7a49a),
        (0.33, 1.12, 1.03, 0.93, WHITE),
        (1.45, 0.84, 0.93, 0.85, RED),
        (2.29, 0.94, 0.85, 0.76, WHITE),
        (3.23, 0.87, 0.76, 0.68, RED),
        (4.10, 0.19, 0.68, 0.68, WHITE),
        (4.29, 0.15, 0.68, 0.97, NAVY),
        (4.44, 0.1, 1.01, 1.01, INK),
        (4.54, 0.07, 0.99, 0.99, WHITE),
        (4.61, 0.14, 0.61, 0.61, NAVY),
        (4.75, 0.73, 0.535, 0.535, 0xffc251),
        (5.48, 0.085, 0.66, 0.66, INK),
        (5.56, 0.52, 0.77, 0.17, 0xe6452d),
        (6.08, 0.10, 0.18, 0.14, INK),
    ] {
        b.taper(y, h, r0, r1, c);
    }
    for i in 0..12 {
        let a = i as f32 * TAU / 12.;
        let d = Q::from_rotation_y(a) * Z;
        b.pole(d * 0.935 + Y * 4.59, d * 0.935 + Y * 5.016, 0.022, INK);
        b.pole(d * 0.545 + Y * 4.73, d * 0.545 + Y * 5.52, 0.037, INK);
        if i % 2 == 0 {
            b.pole(d * 0.73 + Y * 5.58, d * 0.16 + Y * 6.09, 0.019, 0x9e332b);
            b.beam(d * 0.65 + Y * 4.06, d * 0.944 + Y * 4.44, 0.076, NAVY);
        }
    }
    for y in [4.81, 5.01] {
        b.ring(Y * y, 0.94, 0.023, I, INK);
    }
    b.ring(Y * 4.87, 0.536, 0.021, I, NAVY);
    b.ring(Y * 5.33, 0.536, 0.021, I, NAVY);
    b.pole(Y * 6.13, Y * 6.93, 0.03, INK);
    b.pebble(Y * 6.96, Vec3::splat(0.075), I, GOLD);
    b.flag(Y * 6.88, 0.95, RED);

    // Inset portal, rounded transom and lamps.
    b.brick(v(0., 0.69, 1.005), v(0.62, 0.85, 0.21), 0xd9c2a7);
    b.brick(v(0., 0.69, 1.127), v(0.48, 0.8, 0.08), NAVY);
    b.add(
        Mesh::cylinder(0.24, 0.08, 16),
        v(0., 1.07, 1.127),
        Q::from_rotation_x(HALF_PI),
        Vec3::ONE,
        NAVY,
    );
    b.pebble(v(0.135, 0.68, 1.18), Vec3::splat(0.036), I, GOLD);
    b.ring(
        v(0., 1.07, 1.183),
        0.106,
        0.02,
        Q::from_rotation_x(HALF_PI),
        GOLD,
    );
    for i in 0..3 {
        b.brick(
            v(0., 0.29 - i as f32 * 0.107, 1.27 + i as f32 * 0.215),
            v(0.93, 0.125, 0.26),
            0xc2b29d,
        );
    }
    for (y, r, angle) in [
        (0.91, 0.993, 1.2),
        (1.86, 0.897, 0.12),
        (2.78, 0.811, 1.35),
        (2.78, 0.811, -0.75),
        (3.63, 0.725, 0.21),
    ] {
        let q = Q::from_rotation_y(angle);
        let d = q * Z;
        b.box_rot(d * r + Y * y, v(0.32, 0.51, 0.102), q, WHITE);
        b.box_rot(d * (r + 0.055) + Y * y, v(0.226, 0.399, 0.06), q, INK);
        b.box_rot(d * (r + 0.09) + Y * y, v(0.22, 0.035, 0.02), q, 0xb3d8d4);
        b.box_rot(
            d * (r + 0.035) + Y * (y - 0.24),
            v(0.39, 0.066, 0.144),
            q,
            NAVY,
        );
    }
}

pub(super) fn cabin(b: &mut Builder) {
    let walls = 0xf0c685;
    b.brick(v(0., 0.12, 0.), v(2.74, 0.3, 1.91), 0x81776d);
    b.brick(v(0., 0.92, 0.), v(2.62, 1.36, 1.76), walls);
    // Cedar boards and corner posts.
    for i in 0..7 {
        b.brick(
            v(0., 0.31 + i as f32 * 0.19, 0.),
            v(2.65, 0.026, 1.80),
            0xcb8552,
        );
    }
    for x in [-1.27, 1.27] {
        for z in [-0.876, 0.876] {
            b.brick(v(x, 0.94, z), v(0.13, 1.46, 0.125), WHITE);
        }
    }
    for sign in [-1., 1.] {
        let end = sign * 1.307;
        b.cloth(
            v(end, 1.57, -0.89),
            v(end, 1.57, 0.89),
            v(end, 2.35, 0.),
            walls,
        );
        b.brick(v(end, 1., 0.), v(0.075, 0.76, 0.78), WHITE);
        b.brick(v(sign * 1.351, 1., 0.), v(0.045, 0.586, 0.63), NAVY);
        b.brick(v(sign * 1.39, 1., 0.), v(0.03, 0.62, 0.052), WHITE);
        b.brick(v(sign * 1.39, 1., 0.), v(0.03, 0.05, 0.66), WHITE);
        // Overlapping, independently shaded courses of terracotta.
        let q = Q::from_rotation_x(sign * 0.662);
        b.box_rot(v(0., 1.939, sign * 0.55), v(3.07, 0.16, 1.48), q, 0x80372c);
        for row in 0..5 {
            let f = row as f32 * 0.224;
            for col in 0..10 {
                let color =
                    [0xd84629, 0xd84e32, 0xcf4127, 0xe25634, 0xc34327][(col * 7 + row * 3) % 5];
                b.box_rot(
                    v(
                        -1.38 + col as f32 * 0.306,
                        2.438 - 0.787 * f,
                        sign * (0.155 + f),
                    ),
                    v(0.30, 0.07, 0.354),
                    q,
                    color,
                );
            }
        }
        b.brick(v(0., 1.51, sign * 1.135), v(3.13, 0.119, 0.108), WHITE);
        for side in [-1., 1.] {
            b.beam(
                v(side * 1.536, 1.51, sign * 1.14),
                v(side * 1.536, 2.446, 0.),
                0.119,
                WHITE,
            );
        }
    }
    b.pole(v(-1.57, 2.48, 0.), v(1.57, 2.48, 0.), 0.084, 0xb33725);
    b.brick(v(0.838, 2.24, -0.24), v(0.38, 0.94, 0.37), 0xe6c09b);
    b.brick(v(0.838, 2.74, -0.24), v(0.51, 0.148, 0.49), 0x8e4b36);
    b.brick(v(0.838, 2.82, -0.24), v(0.32, 0.032, 0.32), INK);
    for x in [-0.82, 0.82] {
        b.brick(v(x, 0.99, 0.927), v(0.62, 0.75, 0.071), WHITE);
        b.brick(v(x, 0.99, 0.969), v(0.5, 0.61, 0.035), NAVY);
        b.brick(v(x, 0.99, 1.002), v(0.042, 0.642, 0.029), WHITE);
        b.brick(v(x, 0.99, 1.002), v(0.523, 0.046, 0.029), WHITE);
        for side in [-1., 1.] {
            b.brick(
                v(x + side * 0.37, 1.0, 0.941),
                v(0.13, 0.73, 0.08),
                0x487b78,
            );
        }
        b.brick(v(x, 0.606, 0.99), v(0.694, 0.12, 0.191), 0x98603d);
        for d in [-0.17, 0., 0.17] {
            b.pebble(v(x + d, 0.71, 1.03), v(0.13, 0.105, 0.099), I, 0x49804a);
        }
    }
    b.brick(v(0., 0.854, 0.921), v(0.644, 1.27, 0.121), WHITE);
    b.brick(v(0., 0.8, 0.991), v(0.489, 1.22, 0.066), 0x245458);
    b.brick(v(0., 1.159, 1.027), v(0.216, 0.24, 0.038), 0xffcd73);
    b.pebble(v(0.151, 0.782, 1.048), Vec3::splat(0.04), I, GOLD);
    b.brick(v(0., 0.166, 1.16), v(0.935, 0.14, 0.364), WOOD);
    b.brick(v(0., 0.064, 1.367), v(1.014, 0.12, 0.26), 0xb57449);
}

pub(super) fn mill(b: &mut Builder) {
    b.taper(0., 2.76, 0.94, 0.58, WHITE);
    b.taper(2.74, 1.04, 0.92, 0., RED);
    b.brick(v(0., 0.5, 0.845), v(0.5, 1., 0.15), WOOD);
    let hub = v(0., 2.42, 0.964);
    b.pole(v(0., 2.42, 0.), hub + Z * 0.17, 0.14, INK);
    for i in 0..4 {
        let angle = Q::from_rotation_z(i as f32 * HALF_PI + 0.39);
        b.beam(hub, hub + angle * Y * 2.01, 0.09, WOOD);
        b.box_rot(
            hub + angle * v(0.165, 1.275, 0.),
            v(0.33, 1.41, 0.063),
            angle,
            WHITE,
        );
        for j in 0..5 {
            b.box_rot(
                hub + angle * v(0.16, 0.61 + j as f32 * 0.328, 0.045),
                v(0.4, 0.036, 0.05),
                angle,
                WOOD,
            );
        }
    }
}
