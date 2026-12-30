use super::*;

const FLOOR: Vec4 = vec4(0.052, 0.093, 0.152, 1.);

fn round_outline(d: &mut DrawList, inset: f32, width: f32, color: Vec4) {
    let half = HALF - Vec2::splat(inset);
    let r = CORNER - inset;
    let c = half - Vec2::splat(r);
    for side in [-1., 1.] {
        d.line(
            vec2(-c.x, side * half.y),
            vec2(c.x, side * half.y),
            width,
            color,
        );
        d.line(
            vec2(half.x * side, -c.y),
            vec2(half.x * side, c.y),
            width,
            color,
        );
    }
    for i in 0..4 {
        let a = i as f32 * FRAC_PI_2;
        let center = Vec2::from_angle(a + PI / 4.).signum() * c;
        arc(d, center, r, a, a + FRAC_PI_2, width, color);
    }
}

pub(super) fn rink(d: &mut DrawList, time: f32) {
    let w = HALF.x;
    let h = HALF.y;
    let v = Vec2::ZERO;
    d.rounded_rect(
        box_at(vec2(0., 14.), w * 2. + 66., h * 2. + 66.),
        CORNER + 30.,
        fade(Vec4::ZERO, 0.48),
    );
    d.rounded_rect(
        box_at(v, w * 2. + 54., h * 2. + 54.),
        CORNER + 27.,
        vec4(0.061, 0.102, 0.16, 1.),
    );
    round_outline(d, -26., 2., fade(LINE, 0.76));
    round_outline(d, -20., 10., DARK);
    round_outline(d, -12., 9., LINE);
    round_outline(d, -8., 6., INK);
    d.rounded_gradient(
        box_at(v, w * 2., h * 2.),
        CORNER,
        vec4(0.049, 0.088, 0.147, 1.),
        FLOOR,
    );
    // Recessed floor grid. Major markings are intentionally much brighter.
    for col in -15i32..=15 {
        let x = col as f32 * 32.;
        let y = if col.abs() >= 15 { 201. } else { 215. };
        d.line(vec2(x, -y), vec2(x, y), 1., fade(LINE, 0.16));
        for row in -6..=6 {
            if (col + row) % 2 == 0 {
                d.rect(box_at(vec2(x, row as f32 * 32.), 2., 2.), fade(LINE, 0.60));
            }
        }
    }
    for row in -6i32..=6 {
        let y = row as f32 * 32.;
        let x = if row.abs() == 6 { 488. } else { 504. };
        d.line(vec2(-x, y), vec2(x, y), 1., fade(LINE, 0.16));
    }
    round_outline(d, 6., 1., fade(LINE, 0.6));
    round_outline(d, 0., 3., fade(DIM, 0.65));
    for (i, color) in TEAM.into_iter().enumerate() {
        let side = -sign(i);
        let direction = if i == 0 { 0. } else { PI };
        let end = vec2(side * w, 0.);
        let aim = Vec2::X * (-side);
        let mid = vec2(side * 268., 0.);
        d.circle_outline(mid, 100., 1., fade(color, 0.16));
        for s in [-1., 1.] {
            for j in 0..17 {
                let x = (j as f32 * 24. + 37.) * side;
                let g = if j % 4 == 0 { 10. } else { 5. };
                d.line(
                    vec2(x, s * (h + 7.)),
                    vec2(x - side * 5., s * (h + g + 7.)),
                    3.6,
                    fade(color, 0.61),
                );
            }
            for j in 0..9 {
                let x = side * (439. + j as f32 * 6.);
                let y = s * (h + 11. - (j as f32 * 0.45).powi(2));
                d.line(
                    vec2(x, y),
                    vec2(x - 4. * side, y - 6. * s),
                    2.,
                    fade(DIM, 0.50),
                );
            }
            let rail_y = s * h;
            let xa = vec2(side * 46., rail_y);
            let xb = vec2(side * 416., rail_y);
            for (width, opacity) in [(19., 0.06), (10., 0.13), (4., 0.92)] {
                d.line(xa, xb, width, fade(color, opacity));
            }
            let light = (time * 0.33 + i as f32 * 0.33 + s * 0.12).rem_euclid(1.);
            d.line(
                xa.lerp(xb, light * 0.92),
                xa.lerp(xb, light * 0.92 + 0.08),
                2.,
                WHITE,
            );
            let near = vec2(side * w, s * (MOUTH + 6.));
            d.line(near, vec2(side * w, s * 144.), 4., color);
            d.circle(near, 10., INK);
            d.circle(near, 6., color);
            d.circle(near, 3., WHITE);
            arc(
                d,
                vec2(side * (w - CORNER), s * (h - CORNER)),
                CORNER,
                if side == 1. && s == 1. {
                    0.
                } else if side == 1. {
                    -FRAC_PI_2
                } else if s == 1. {
                    FRAC_PI_2
                } else {
                    PI
                },
                if side == 1. && s == 1. {
                    FRAC_PI_2
                } else if side == 1. {
                    0.
                } else if s == 1. {
                    PI
                } else {
                    PI + FRAC_PI_2
                },
                3.5,
                color,
            );
            for k in 0..2 {
                let pos = vec2(side * (w - 113.), s * 146.) + aim * (k as f32 * 18.);
                d.polyline(
                    &[pos + vec2(side * 10., -9.), pos, pos + vec2(side * 10., 9.)],
                    false,
                    3.,
                    fade(color, 0.42),
                );
            }
        }
        // Net, side pocket and crease.
        let pocket = end - aim * 18.;
        d.rounded_rect(box_at(pocket, 48., MOUTH * 2.), 9., INK);
        d.rounded_rect(box_at(pocket, 41., MOUTH * 2. - 10.), 6., fade(color, 0.18));
        for k in -4..=4 {
            let p = pocket + Vec2::Y * k as f32 * 14.;
            d.polyline(
                &[p - aim * 16. - Vec2::Y * 6., p + aim * 16. + Vec2::Y * 6.],
                false,
                1.,
                fade(color, 0.65),
            );
            d.polyline(
                &[p - aim * 16. + Vec2::Y * 6., p + aim * 16. - Vec2::Y * 6.],
                false,
                1.,
                fade(color, 0.65),
            );
        }
        for (width, opacity) in [(22., 0.06), (12., 0.15), (5., 0.85), (1.5, 1.)] {
            let c = if width < 2. {
                WHITE
            } else {
                fade(color, opacity)
            };
            d.line(end + Vec2::Y * MOUTH, end - Vec2::Y * MOUTH, width, c);
        }
        arc(
            d,
            end,
            134.,
            direction - FRAC_PI_2 + 0.045,
            direction + FRAC_PI_2 - 0.045,
            2.5,
            fade(color, 0.5),
        );
        arc(
            d,
            end,
            122.,
            direction - FRAC_PI_2 + 0.06,
            direction + FRAC_PI_2 - 0.06,
            1.,
            fade(color, 0.21),
        );
        halo(d, end + aim * 26., 109., color, 0.24);
        d.circle_outline(end + aim * 93., 7., 2., fade(color, 0.6));
        // The center mark separates the two halves.
        arc(
            d,
            v,
            92.,
            direction + FRAC_PI_2 + 0.13,
            direction + PI + FRAC_PI_2 - 0.13,
            3.,
            fade(color, 0.69),
        );
        arc(
            d,
            v,
            84.,
            direction + FRAC_PI_2 + 0.2,
            direction + PI + FRAC_PI_2 - 0.2,
            1.,
            fade(color, 0.25),
        );
    }
    for sign in [-1., 1.] {
        for i in 0..9 {
            let p = vec2(0., (104. + i as f32 * 13.) * sign);
            d.line(p, p + Vec2::Y * sign * 6., 2., fade(DIM, 0.56));
        }
        let p = Vec2::Y * sign * 222.;
        d.line(p - Vec2::X * 20., p + Vec2::X * 20., 4., DIM);
    }
    for i in 0..36 {
        let dir = Vec2::from_angle(TAU * i as f32 / 36.);
        d.line(
            dir * 63.,
            dir * if i % 3 == 0 { 75. } else { 68. },
            1.8,
            fade(DIM, 0.46),
        );
    }
    d.circle_outline(v, 46., 2., fade(LINE, 0.75));
    d.circle_outline(v, 21., 1., fade(LINE, 0.7));
}

pub(super) fn actors(d: &mut DrawList, game: &GameView, a: &Arena) {
    for (i, color) in [TEAL, FLAME, GOLD].into_iter().enumerate() {
        let disc = i == 2;
        let p = if disc {
            a.disc.pos
        } else {
            a.players[i].motion.pos
        };
        let r = if disc { DISC } else { PAWN };
        let mut last = p;
        for (j, h) in game.trails.iter().enumerate() {
            let f = 1. - (j as f32 / 18.);
            if h[i].distance_squared(last) > 150. * 150. {
                break;
            }
            d.line(last, h[i], r * f * 1.1, fade(color, 0.15 * f));
            d.line(last, h[i], r * f * 0.48, fade(color, 0.28 * f));
            last = h[i];
        }
        halo(d, p, r * 2.5, color, if disc { 0.54 } else { 0.34 });
        d.circle(p + Vec2::Y * 4., r + 4., fade(INK, 0.9));
        if disc {
            if a.impact > 0 {
                let q = a.impact as f32 / 12.;
                d.circle_outline(p, DISC + (1. - q) * 42., 3., fade(GOLD, q * 0.8));
                for j in 0..8 {
                    let axis = Vec2::from_angle(j as f32 * PI / 4. + 0.16);
                    d.line(
                        p + axis * (23. + (1. - q) * 53.),
                        p + axis * (29. + (1. - q) * 59.),
                        2.,
                        fade(WHITE, q),
                    );
                }
            }
            d.circle(p, r + 2., GOLD);
            d.circle(p, r - 1., vec4(1., 0.88, 0.44, 1.));
            d.circle(p, r - 5., WHITE);
            d.circle(p, r - 10., vec4(1., 0.88, 0.44, 1.));
        } else {
            let pawn = a.players[i];
            let heading = pawn.aim;
            let cross = heading.perp();
            let f = 1. - pawn.cooldown as f32 / COOLDOWN as f32;
            let a0 = game.time * 0.65 * sign(i);
            for k in 0..3 {
                let t = a0 + TAU * k as f32 / 3.;
                arc(
                    d,
                    p,
                    PAWN + 8.,
                    t,
                    t + 1.4 * f + 0.15,
                    2.,
                    fade(color, 0.65),
                );
            }
            d.circle(p, r + 2., color);
            d.circle(p, r - 2., INK);
            d.circle(p, r - 6., fade(color, 0.30));
            d.circle_outline(p, r - 6., 1.8, fade(color, 0.8));
            let pt = |x: f32, y: f32| p + heading * x + cross * y;
            poly(
                d,
                &[pt(15., 0.), pt(-10., 13.), pt(-5., 0.), pt(-10., -13.)],
                WHITE,
            );
            d.line(pt(-14., -5.), pt(-14., 5.), 2., color);
            d.triangle(pt(45., 0.), pt(38., 6.), pt(38., -6.), color);
            if pawn.thrust > 0 {
                d.triangle(pt(-50., 0.), pt(-28., 7.), pt(-28., -7.), WHITE);
            }
        }
    }
}
