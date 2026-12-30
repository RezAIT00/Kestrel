//! Two independent touch regions. The finger's *start* selects the region
//! until it is lifted, so sliding across the screen never swaps hands.
use super::*;
use kestrel::input::{Event, Input, TouchPhase};

#[derive(Clone, Copy, Debug)]
pub struct Pad {
    stick: Vec2,
    action: Vec2,
    radius: f32,
    platform: bool,
    switches: bool,
    walk: bool,
}

impl App {
    pub fn pad(&self) -> Option<Pad> {
        let sim = &self.project.simulation;
        if !self.touch_controls
            || self.mode != Mode::Play
            || sim.ended()
            || self.playback.is_some()
            || sim.player().is_none()
            || self.view.size.min_element() < 210.
        {
            return None;
        }
        Some(Pad::new(
            self.view.size,
            sim.platform.is_some(),
            sim.triggers().any(|(_, t)| t.action),
            sim.walk.is_some(),
        ))
    }
}

impl Pad {
    fn new(size: Vec2, platform: bool, switches: bool, walk: bool) -> Self {
        let r = (size.min_element() * 0.137).clamp(36., 63.);
        let x = r + 24.;
        let y = size.y - r - if size.y >= 460. { 66. } else { 24. };
        Self {
            stick: vec2(x, y),
            action: vec2(size.x - x, y),
            radius: r,
            platform,
            walk,
            switches,
        }
    }
    fn on_stick(self, p: Vec2) -> bool {
        p.distance(self.stick) <= self.radius * 1.18
    }
    fn on_action(self, p: Vec2) -> bool {
        p.distance(self.action) <= self.radius * 0.94
    }
    pub fn captures(self, p: Vec2) -> bool {
        self.on_stick(p) || self.on_action(p) || self.on_jump(p)
    }
    fn jump_center(self) -> Vec2 {
        self.action - Vec2::Y * (self.radius * 1.88)
    }
    fn on_jump(self, p: Vec2) -> bool {
        self.walk && p.distance(self.jump_center()) <= self.radius * 0.87
    }
    pub fn jump(self, input: &Input) -> bool {
        input.touches().any(|t|self.on_jump(t.start)) || input.frame().events().iter().any(|e|
            matches!(e,Event::Touch{phase:TouchPhase::Started,position,..} if self.on_jump(*position)))
    }
    pub fn look(self, input: &Input) -> Vec2 {
        input
            .touches()
            .find(|t| !self.captures(t.start))
            .map_or(Vec2::ZERO, |t| t.delta)
    }
    fn vector(self, p: Vec2) -> Vec2 {
        let mut delta = (p - self.stick) / self.radius;
        if self.platform {
            delta.y = 0.;
        }
        let m = delta.length();
        if m <= 0.12 {
            Vec2::ZERO
        } else {
            delta.normalize_or_zero() * ((m - 0.12) / 0.61).min(1.)
        }
    }
    pub fn movement(self, input: &Input) -> (Vec2, bool) {
        let mut axis = Vec2::ZERO;
        let mut action = false;
        for touch in input.touches() {
            if self.on_stick(touch.start) {
                axis = self.vector(touch.position);
            }
            if self.on_action(touch.start) {
                action = true;
            }
        }
        // A contact can start and end in a single low-FPS update.
        for event in input.frame().events() {
            if let Event::Touch {
                phase: TouchPhase::Started,
                position,
                ..
            } = event
            {
                if self.on_action(*position) {
                    action = true;
                }
                if self.on_stick(*position) && axis == Vec2::ZERO {
                    axis = self.vector(*position);
                }
            }
        }
        (axis, action)
    }
    pub fn draw(self, l: &mut DrawList, input: &Input) {
        let (axis, pressed) = self.movement(input);
        let r = self.radius;
        let base = vec4(0.035, 0.061, 0.097, 0.6);
        let edge = vec4(0.8, 0.91, 1., 0.44);
        let accent = vec4(0.51, 0.94, 0.89, 0.88);
        l.circle(self.stick, r, base);
        l.circle_outline(self.stick, r, 1.5, edge);
        for d in [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y] {
            if self.platform && d.y != 0. {
                continue;
            }
            let p = self.stick + d * r * 0.82;
            let a = p - d * r * 0.096;
            l.polyline(
                &[a - d.perp() * r * 0.092, p, a + d.perp() * r * 0.092],
                false,
                2.,
                edge,
            );
        }
        let knob = self.stick + axis * (r * 0.63);
        l.circle(
            knob,
            r * 0.354,
            if axis != Vec2::ZERO { accent } else { edge },
        );
        l.circle_outline(knob, r * 0.354, 1.4, vec4(0.92, 0.95, 1., 0.85));
        l.circle(self.action, r * 0.78, if pressed { accent } else { base });
        l.circle_outline(self.action, r * 0.78, 1.75, accent);
        if self.walk {
            let at = self.jump_center();
            let pressed = self.jump(input);
            l.circle(at, r * 0.71, if pressed { accent } else { base });
            l.circle_outline(at, r * 0.71, 1.75, accent);
            let scale = (r / 25.).min(2.);
            l.text(
                "JUMP",
                (at - kestrel::draw2d::measure_text("JUMP", scale) * 0.5).round(),
                scale,
                if pressed { base } else { Vec4::ONE },
            );
        }
        let title = if self.platform {
            "JUMP"
        } else if self.switches {
            "USE"
        } else {
            "BOOST"
        };
        let scale = (r / 25.).min(2.);
        let extent = kestrel::draw2d::measure_text(title, scale);
        l.text(
            title,
            (self.action - extent * 0.5).round(),
            scale,
            if pressed {
                vec4(0.03, 0.06, 0.08, 1.)
            } else {
                Vec4::ONE
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_deadzone_and_action_button_stay_separate() {
        for size in [vec2(390., 844.), vec2(812., 375.), vec2(240., 250.)] {
            let pad = Pad::new(size, false, false, false);
            assert!(pad.captures(pad.stick) && pad.captures(pad.action));
            assert!(!pad.captures(size * 0.5));
            assert_eq!(pad.vector(pad.stick + Vec2::splat(1.)), Vec2::ZERO);
            assert_eq!(pad.vector(pad.stick + Vec2::X * pad.radius), Vec2::X);
            assert!(!pad.on_action(pad.stick) && !pad.on_stick(pad.action));
        }
    }
}
