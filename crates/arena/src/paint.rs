//! Every line, glyph, goal and light in Arc Rally is a Kestrel draw command.
use super::*;
use kestrel::{draw2d::measure_text, math::Affine2};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

mod field;
mod hud;
const LINE: Vec4 = vec4(0.21, 0.30, 0.407, 1.);
const TEAL: Vec4 = vec4(0.12, 0.91, 0.93, 1.);
const FLAME: Vec4 = vec4(1., 0.35, 0.26, 1.);
const TEAM: [Vec4; 2] = [TEAL, FLAME];
const GOLD: Vec4 = vec4(1., 0.76, 0.21, 1.);
const WHITE: Vec4 = vec4(0.93, 0.97, 1., 1.);
const DIM: Vec4 = vec4(0.54, 0.65, 0.77, 1.);
const DARK: Vec4 = vec4(0.03, 0.058, 0.10, 1.);
const INK: Vec4 = vec4(0.024, 0.043, 0.077, 1.);

fn fade(mut c: Vec4, a: f32) -> Vec4 {
    c.w = a;
    c
}
fn box_at(p: Vec2, w: f32, h: f32) -> Rect {
    Rect::new(p.x - w * 0.5, p.y - h * 0.5, w, h)
}
fn poly(d: &mut DrawList, points: &[Vec2], c: Vec4) {
    let _ = d.polygon(points, c);
}
fn text(d: &mut DrawList, s: &str, pos: Vec2, scale: f32, c: Vec4) {
    d.text(s, (pos - measure_text(s, scale) * 0.5).round(), scale, c);
}
fn halo(d: &mut DrawList, p: Vec2, rad: f32, c: Vec4, strength: f32) {
    for i in (1..=10).rev() {
        d.circle(
            p,
            rad * (0.13 + 0.087 * i as f32),
            fade(c, strength * (12 - i) as f32 / 75.),
        );
    }
}
fn arc(d: &mut DrawList, p: Vec2, r: f32, start: f32, end: f32, width: f32, c: Vec4) {
    let steps = (((end - start).abs() * r / 9.) as usize).clamp(5, 96);
    let mut points = [Vec2::ZERO; 97];
    for (i, pt) in points[..=steps].iter_mut().enumerate() {
        *pt = p + Vec2::from_angle(start + (end - start) * i as f32 / steps as f32) * r;
    }
    d.polyline(&points[..=steps], false, width, c);
}

pub fn render(game: &GameView, e: &Engine, d: &mut DrawList) {
    let l = Layout::new(e.size);
    let mut a = game
        .client
        .as_ref()
        .and_then(|client| client.view(e.frame.alpha))
        .unwrap_or(game.arena);
    if game.mode == Mode::Menu || game.mode == Mode::Address {
        let t = game.time * 0.6;
        a.players[0].motion.pos = vec2(-277. + (t * 1.4).sin() * 9., 24. + t.sin() * 30.);
        a.players[1].motion.pos = vec2(277. - (t * 1.4).sin() * 9., -24. - t.sin() * 30.);
        for player in &mut a.players {
            player.aim = (-player.motion.pos).normalize();
        }
    }
    let canvas = Rect::new(0., 0., l.size.x, l.size.y);
    d.gradient_rect(
        canvas,
        vec4(0.042, 0.071, 0.125, 1.),
        vec4(0.02, 0.032, 0.065, 1.),
    );
    let edge = l.field.transform_point2(Vec2::ZERO);
    for (i, color) in TEAM.into_iter().enumerate() {
        let p = l.field.transform_point2(vec2(-sign(i) * 466., 0.));
        halo(d, p, (edge - p).length() * 1.15, color, 0.098);
    }
    d.push_transform(l.field);
    field::rink(d, game.time);
    field::actors(d, game, &a);
    d.pop_transform();
    hud::overlay(d, game, &a, l);
}
