use super::*;
use kestrel::{
    input::{Axis, Event, GamepadButton, Input, TouchPhase},
    math::Affine2,
};

/// The rink rotates into portrait, leaving the score and controls upright.
#[derive(Clone, Copy)]
pub struct Layout {
    pub size: Vec2,
    pub portrait: bool,
    pub field: Affine2,
    pub hud: f32,
    pub top: Vec2,
    pub bottom: Vec2,
}
impl Layout {
    pub fn new(size: Vec2) -> Self {
        let size = size.max(Vec2::ONE);
        let portrait = size.x < size.y * 1.04;
        let hud = if portrait {
            (size.x / 640.).min(size.y / 900.)
        } else {
            (size.x / 1190.).min(size.y / 682.)
        };
        let s = if portrait {
            (size.x / 560.).min((size.y - 232. * hud) / 1150.)
        } else {
            (size.x / 1180.).min((size.y - 198. * hud) / 532.)
        };
        let center = size * 0.5 + Vec2::Y * (if portrait { -8. } else { 6. }) * hud;
        let field = Affine2::from_scale_angle_translation(
            Vec2::splat(s),
            if portrait {
                -std::f32::consts::FRAC_PI_2
            } else {
                0.
            },
            center,
        );
        let half = if portrait { s * 575. } else { s * 266. };
        let top = vec2(size.x * 0.5, center.y - half - 52. * hud);
        let bottom = vec2(size.x * 0.5, center.y + half + 40. * hud);
        Self {
            size,
            portrait,
            field,
            hud,
            top,
            bottom,
        }
    }
    pub fn local(self, pos: Vec2) -> Vec2 {
        self.field.inverse().transform_point2(pos)
    }
    pub fn footer(self, pos: Vec2) -> Vec2 {
        (pos - self.bottom) / self.hud
    }
    pub fn spread(self) -> f32 {
        if self.portrait { 202. } else { 258. }
    }
    pub fn choice(self, pos: Vec2) -> Option<usize> {
        let p = self.footer(pos);
        (0..3).find(|&i| {
            (p.x - (i as f32 - 1.) * self.spread()).abs() <= self.spread() * 0.46
                && p.y.abs() <= 33.
        })
    }
    pub fn dash(self, pos: Vec2) -> bool {
        let p = self.footer(pos);
        (p.x - if self.portrait { 188. } else { 452. }).abs() < 100. && p.y.abs() < 40.
    }
}
pub fn tap(input: &Input) -> Option<Vec2> {
    if input.pressed(MouseButton::Left) {
        return Some(input.mouse_position());
    }
    input.frame().events().iter().find_map(|e| match e {
        Event::Touch {
            phase: TouchPhase::Started,
            position,
            ..
        } => Some(*position),
        _ => None,
    })
}
pub fn drive(input: &Input, l: Layout, p: Pawn, local: bool, id: u8) -> Drive {
    let d = |key| if input.down(key) { 1. } else { 0. };
    let left = vec2(d(Key::D) - d(Key::A), d(Key::S) - d(Key::W));
    let right = vec2(d(Key::Right) - d(Key::Left), d(Key::Down) - d(Key::Up));
    let mut axis = if !local {
        left + right
    } else if id == 0 {
        left
    } else {
        right
    };
    let stick = vec2(input.axis(id, Axis::LeftX), input.axis(id, Axis::LeftY));
    if stick.length_squared() > 0.04 {
        axis += stick;
    }
    if l.portrait {
        axis = vec2(-axis.y, axis.x);
    }
    let mut dash = input.pressed((id, GamepadButton::South))
        || if id == 0 {
            input.pressed(Key::Space)
        } else {
            input.pressed(Key::Enter) || input.pressed(Key::RightShift)
        };
    let owns =
        |pos: Vec2| l.footer(pos).y < -35. && (!local || (l.local(pos).x >= 0.) == (id == 1));
    let button = |pos: Vec2| {
        if local {
            l.choice(pos) == Some(usize::from(id) * 2)
        } else {
            l.dash(pos)
        }
    };
    let mut pointer = None;
    if input.down(MouseButton::Left) && owns(input.mouse_position()) {
        pointer = Some(input.mouse_position());
    }
    for touch in input.touches() {
        // Ownership follows the initial contact, even across the center line.
        if owns(touch.start) {
            pointer = Some(touch.position);
        }
    }
    if let Some(pos) = pointer {
        axis = (l.local(pos) - p.motion.pos) / 68.;
    }
    dash |= input.pressed(MouseButton::Left) && button(input.mouse_position());
    dash|=input.frame().events().iter().any(|event|
        matches!(event,Event::Touch{phase:TouchPhase::Started,position,..} if button(*position)));
    Drive {
        axis: axis.clamp_length_max(1.),
        dash,
    }
}
