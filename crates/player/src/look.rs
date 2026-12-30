//! Explicit mouse capture, drag fallback, gamepad and touch camera controls.
//! Lock state is separate from simulation state. Only angles go on a replay.
use super::*;
use kestrel::input::{Axis, Button, GamepadButton};
use serde_json::json;

#[derive(Default)]
pub struct Look {
    available: bool,
    pub locked: bool,
}

impl Look {
    pub fn browser_lock(&mut self, locked: bool) {
        if cfg!(target_arch = "wasm32") {
            self.locked = locked && self.available;
        }
    }
    pub fn enable(&mut self, available: bool) {
        if self.available == available {
            return;
        }
        self.available = available;
        if !available {
            self.release();
        }
        if cfg!(target_arch = "wasm32") {
            bridge::send(json!({"type":"mouse_look","enabled":available}));
        }
    }
    pub fn release(&mut self) {
        if !self.locked {
            return;
        }
        self.locked = false;
        if cfg!(target_arch = "wasm32") {
            bridge::send(json!({"type":"release_cursor"}));
        } else {
            kestrel::platform::window::set_cursor_grab(false);
            kestrel::platform::window::show_mouse(true);
        }
    }
    pub fn update(&mut self, e: &Engine) {
        let i = &e.input;
        if !i.focused() {
            self.release();
        } else if !cfg!(target_arch = "wasm32")
            && self.available
            && !self.locked
            && i.pressed(MouseButton::Left)
        {
            self.locked = true;
            kestrel::platform::window::set_cursor_grab(true);
            kestrel::platform::window::show_mouse(false);
        }
    }
    pub fn controls(&self, e: &Engine, pad: Option<touch::Pad>) -> (Vec2, bool) {
        let i = &e.fixed_input;
        let axis = |pos, neg| (i8::from(i.down(pos)) - i8::from(i.down(neg))) as f32;
        let mut angles = vec2(axis(Key::L, Key::J), axis(Key::K, Key::I)) * 1.75;
        let stick = vec2(i.axis(0, Axis::RightX), i.axis(0, Axis::RightY));
        angles += stick.normalize_or_zero() * ((stick.length() - 0.15) / 0.85).clamp(0., 1.) * 2.8;
        if self.locked {
            angles += i.raw_mouse_delta() * 0.135;
        } else if i.down(MouseButton::Right) || i.down(MouseButton::Left) {
            angles += i.mouse_delta() * 0.18;
        }
        if let Some(pad) = pad {
            angles += pad.look(i) * (136. / e.size.x.max(270.));
        }
        let south = Button::Gamepad(0, GamepadButton::South);
        let jump = i.down(Key::Space)
            || i.pressed(Key::Space)
            || i.down(south)
            || i.pressed(south)
            || pad.is_some_and(|p| p.jump(i));
        (angles.clamp(Vec2::splat(-179.), Vec2::splat(179.)), jump)
    }
}
