use super::*;

fn title(d: &mut DrawList, p: Vec2, scale: f32) {
    d.push_transform(Affine2::from_scale_angle_translation(
        Vec2::splat(scale),
        0.,
        p,
    ));
    for (i, c) in [TEAL, WHITE].into_iter().enumerate() {
        let a = Vec2::X * i as f32 * 13.;
        poly(
            d,
            &[
                a + vec2(-4., -13.),
                a + vec2(6., -13.),
                a + vec2(14., 0.),
                a + vec2(6., 13.),
                a + vec2(-4., 13.),
                a + vec2(4., 0.),
            ],
            c,
        );
    }
    d.text("ARC", vec2(40., -11.), 3., WHITE);
    d.text("RALLY", vec2(99., -11.), 3., TEAL);
    d.pop_transform();
}

fn score(d: &mut DrawList, num: u8, pos: Vec2, c: Vec4) {
    let on = match num {
        0 => 0b1110111,
        1 => 0b0100100,
        2 => 0b1011101,
        3 => 0b1101101,
        4 => 0b0101110,
        _ => 0b1101011,
    };
    for (i, (x, y, w, h)) in [
        (0., -24., 23., 7.),
        (-13., -12., 7., 18.),
        (13., -12., 7., 18.),
        (0., 0., 23., 7.),
        (-13., 12., 7., 18.),
        (13., 12., 7., 18.),
        (0., 24., 23., 7.),
    ]
    .into_iter()
    .enumerate()
    {
        let mid = pos + vec2(x, y);
        let col = if on & (1 << i) != 0 {
            c
        } else {
            fade(LINE, 0.18)
        };
        let a = if w > h { Vec2::X } else { Vec2::Y };
        let b = a.perp();
        let len = a * (if w > h { w } else { h }) * 0.5;
        let v = b * 3.3;
        poly(
            d,
            &[
                mid - len - a * 2.5,
                mid - len - v,
                mid + len - v,
                mid + len + a * 2.5,
                mid + len + v,
                mid - len + v,
            ],
            col,
        );
    }
}

fn button(d: &mut DrawList, p: Vec2, w: f32, label: &str, hot: bool, key: Option<&str>) {
    let color = if hot { INK } else { WHITE };
    d.rounded_rect(
        box_at(p, w, 56.),
        10.,
        if hot { TEAL } else { fade(LINE, 0.79) },
    );
    if !hot {
        d.rounded_rect(box_at(p, w - 2., 54.), 9., vec4(0.075, 0.127, 0.195, 1.));
    }
    if let Some(key) = key {
        let x = p - Vec2::X * (w * 0.5 - 26.);
        d.rounded_rect(
            box_at(x, 26., 26.),
            5.,
            if hot {
                fade(INK, 0.16)
            } else {
                fade(WHITE, 0.11)
            },
        );
        text(d, key, x, 1.75, color);
    }
    let x = if key.is_some() { 13. } else { 0. };
    text(d, label, p + Vec2::X * x, 2.15, color);
}

fn scoreboard(d: &mut DrawList, game: &GameView, a: &Arena, l: Layout) {
    let online = game.client.as_ref();
    let seat = online.and_then(Client::seat);
    let humans = online.map_or(0, Client::humans);
    let name = match game.mode {
        Mode::Menu | Mode::Address => ["AZURE", "EMBER"],
        Mode::Local => ["PLAYER 1", "PLAYER 2"],
        Mode::Solo => ["YOU", "CPU"],
        Mode::Online => [0, 1].map(|i| {
            if seat == Some(i) {
                "YOU"
            } else if humans & (1 << i) != 0 {
                "RIVAL"
            } else {
                "CPU"
            }
        }),
    };
    let s = u32::from(a.remaining).div_ceil(60);
    let clock = format!("{:02}:{:02}", s / 60, s % 60);
    d.rounded_rect(box_at(Vec2::ZERO, 134., 62.), 12., fade(INK, 0.92));
    d.rounded_rect(box_at(vec2(0., -30.), 94., 2.), 1., fade(LINE, 0.8));
    text(d, &clock, vec2(0., -7.), 3.15, WHITE);
    text(d, "FIRST TO 5", vec2(0., 15.), 1.3, DIM);
    for (i, c) in TEAM.into_iter().enumerate() {
        let side = -sign(i);
        let p = vec2(side * 105., 0.);
        let x = 206. * side;
        halo(d, p, 60., c, 0.14);
        score(d, a.score[i], p, c);
        let fill = 1. - a.players[i].cooldown as f32 / COOLDOWN as f32;
        text(d, name[i], vec2(x, -11.), 2.25, c);
        for j in 0..10 {
            let color = if (j as f32) < 10. * fill { c } else { LINE };
            let pos = vec2(x + side * (j as f32 - 4.5) * 11., 11.);
            d.line(pos + vec2(-2., 5.), pos + vec2(2., -5.), 6., color);
        }
    }
    if !l.portrait {
        title(d, vec2(-539., 0.), 1.03);
        let (label, c) = match game.mode {
            Mode::Online if humans == 3 => ("2/2 ONLINE", TEAL),
            Mode::Online if humans > 0 => ("1/2 ONLINE", TEAL),
            Mode::Online => ("CONNECTING", GOLD),
            Mode::Solo => ("PRACTICE", TEAL),
            Mode::Local => ("LOCAL VS", TEAL),
            _ => ("KESTREL", DIM),
        };
        let x = 531. - measure_text(label, 1.7).x;
        d.text(label, vec2(x, -6.), 1.7, c);
        for i in 0..4 {
            let h = 5. + 4. * i as f32;
            d.rect(Rect::new(x - 40. + 7. * i as f32, 9. - h, 4., h), c);
        }
    }
}

pub(super) fn overlay(d: &mut DrawList, game: &GameView, a: &Arena, l: Layout) {
    let space = |p| Affine2::from_scale_angle_translation(Vec2::splat(l.hud), 0., p);
    d.push_transform(space(l.top));
    scoreboard(d, game, a, l);
    d.pop_transform();
    d.push_transform(space(l.bottom));
    let spread = l.spread();
    let offset = if l.portrait { 196. } else { 465. };
    match game.mode {
        Mode::Menu => {
            let labels = ["PRACTICE", "LOCAL VS", "JOIN ROOM"];
            for (i, label) in labels.into_iter().enumerate() {
                let p = Vec2::X * (i as f32 - 1.) * spread;
                let key = if game.touch {
                    None
                } else {
                    Some(["1", "2", "J"][i])
                };
                button(d, p, spread - 16., label, game.hover.unwrap_or(0) == i, key);
            }
        }
        Mode::Address => {
            button(d, vec2(-spread, 0.), spread - 16., "BACK", false, None);
            button(d, vec2(spread, 0.), spread - 16., "CONNECT", true, None);
        }
        Mode::Local => {
            let compact = game.touch || l.portrait;
            button(
                d,
                Vec2::ZERO,
                spread - 26.,
                "MENU",
                false,
                (!compact).then_some("ESC"),
            );
            for (i, label) in (if compact {
                ["P1 DASH", "P2 DASH"]
            } else {
                ["WASD + SPACE", "ARROWS + ENTER"]
            })
            .into_iter()
            .enumerate()
            {
                let pos = vec2(-sign(i) * spread, 0.);
                let c = TEAM[i];
                d.rounded_rect(box_at(pos, spread - 16., 56.), 10., fade(c, 0.16));
                text(
                    d,
                    label,
                    pos,
                    1.95,
                    if a.players[i].cooldown == 0 { c } else { DIM },
                );
            }
        }
        _ => {
            button(
                d,
                vec2(-offset, 0.),
                if l.portrait { 151. } else { 163. },
                "MENU",
                false,
                (!game.touch).then_some("ESC"),
            );
            {
                let id = game.client.as_ref().and_then(Client::seat).unwrap_or(0);
                let ready = a.players[id].cooldown == 0;
                if l.portrait {
                    text(d, "DRAG TO MOVE", Vec2::ZERO, 1.5, DIM);
                } else if game.touch {
                    text(
                        d,
                        "DRAG TO MOVE  /  TAP DASH TO STRIKE",
                        Vec2::ZERO,
                        1.8,
                        DIM,
                    );
                } else {
                    text(
                        d,
                        "WASD  /  ARROWS     MOVE         SPACE     DASH",
                        Vec2::ZERO,
                        1.7,
                        DIM,
                    );
                }
                button(
                    d,
                    vec2(if l.portrait { 188. } else { 452. }, 0.),
                    160.,
                    if ready { "DASH" } else { "CHARGING" },
                    ready,
                    None,
                );
            }
        }
    }
    d.pop_transform();

    let mid = l.field.transform_point2(Vec2::ZERO);
    d.push_transform(space(mid));
    if game.mode == Mode::Address {
        d.rounded_rect(box_at(Vec2::ZERO, 534., 176.), 16., INK);
        text(d, "ROOM ADDRESS", vec2(0., -54.), 2.35, WHITE);
        let border = if game.replace_text { TEAL } else { LINE };
        d.rounded_rect(box_at(vec2(0., -2.), 498., 54.), 7., border);
        d.rounded_rect(box_at(vec2(0., -2.), 495., 51.), 6., DARK);
        let address = &game.endpoint[game.endpoint.len().saturating_sub(38)..];
        text(d, address, vec2(0., -1.), 2., WHITE);
        text(
            d,
            game.error.unwrap_or("TYPE TO REPLACE  /  ENTER TO JOIN"),
            vec2(0., 54.),
            1.55,
            DIM,
        );
        d.pop_transform();
        return;
    }
    let status = if let Some(message) = game.error {
        Some((message.to_ascii_uppercase(), FLAME))
    } else if game.mode == Mode::Menu {
        None
    } else if game.paused {
        Some(("PAUSED".into(), WHITE))
    } else if game.client.as_ref().is_some_and(|c| c.seat().is_none()) {
        Some(("CONNECTING".into(), WHITE))
    } else if a.phase == Phase::Goal {
        Some((
            if a.last == 0 {
                "AZURE SCORES"
            } else {
                "EMBER SCORES"
            }
            .into(),
            TEAM[a.last as usize],
        ))
    } else if a.phase == Phase::Finished {
        Some(match a.winner() {
            Some(i) => (
                (if i == 0 { "AZURE WINS" } else { "EMBER WINS" }).into(),
                TEAM[i],
            ),
            None => ("DRAW".into(), WHITE),
        })
    } else if a.phase == Phase::Ready {
        Some(("GET READY".into(), WHITE))
    } else {
        None
    };
    if let Some((label, color)) = status {
        let pos = vec2(0., -95.);
        let width = measure_text(&label, 3.).x + 58.;
        d.rounded_rect(box_at(pos, width, 58.), 8., fade(INK, 0.93));
        d.line(
            pos + vec2(-width * 0.36, 28.),
            pos + vec2(width * 0.36, 28.),
            3.,
            color,
        );
        text(d, &label, pos, 3., color);
    }
    d.pop_transform();
}
