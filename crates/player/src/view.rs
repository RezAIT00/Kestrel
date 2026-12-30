use kestrel::{
    input::{Axis, Button, Event, GamepadButton, TouchPhase},
    math::{Affine2, Mat2},
    prelude::*,
    project::{Environment, Object},
};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Move,
    Rotate,
    Scale,
    Pan,
}
impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Move => "move",
            Self::Rotate => "rotate",
            Self::Scale => "scale",
            Self::Pan => "pan",
        }
    }
}

#[derive(Clone, Copy)]
pub struct View {
    pub size: Vec2,
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub span: f32,
    pub fit_aspect: f32,
    pub flat: bool,
    pub ortho: bool,
    pub grid: bool,
    pub shadows: bool,
    pub gizmos: bool,
    pub tool: Tool,
    pub snap: bool,
    pub walk: Option<kestrel::project::WalkCamera>,
    portrait: Option<(Vec2, f32)>,
}
impl View {
    pub fn new(env: Environment, size: Vec2) -> Self {
        Self {
            size,
            target: env.target,
            yaw: env.yaw.to_radians(),
            pitch: env.pitch.to_radians(),
            distance: env.distance,
            span: if env.span > 0. {
                env.span
            } else if env.is_2d() {
                12.5
            } else {
                env.distance * 0.75
            },
            flat: env.is_2d(),
            fit_aspect: if env.width > 0. {
                env.width / if env.span > 0. { env.span } else { 12.5 }
            } else {
                1.32
            },
            ortho: env.span > 0.,
            grid: env.grid,
            shadows: env.shadows,
            gizmos: true,
            tool: Tool::Move,
            snap: false,
            walk: None,
            portrait: None,
        }
    }
    pub fn follow(&mut self, env: Environment, position: Vec3, snap: bool) {
        let target = position + env.follow_offset;
        let k = if snap || env.damping == 0. {
            1.
        } else {
            1. - (-env.damping * kestrel::project::DT).exp()
        };
        self.target = self.target.lerp(target, k);
    }
    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(0.45, 1400.);
        self.span = (self.span * factor).clamp(0.25, 1400.);
    }
    pub fn orbit(&mut self, delta: Vec2) {
        self.yaw = (self.yaw - delta.x * 0.008).rem_euclid(TAU);
        self.pitch = (self.pitch + delta.y * 0.008).clamp(-1.539, 1.565);
    }
    pub fn pan(&mut self, delta: Vec2) {
        if self.flat {
            self.target -= delta.extend(0.) / self.camera2d().zoom;
        } else {
            let up = self.camera3d().view().row(1).truncate();
            let side = self.camera3d().view().row(0).truncate();
            self.target += (-side * delta.x + up * delta.y) * self.units_per_pixel();
        }
    }
    pub fn focus(&mut self, o: &Object) {
        self.target = o.center();
        let len = o.scale.abs().max_element().max(0.45);
        self.distance = (len * 5.5).clamp(5., 1400.);
        self.span = (len * 4.1).clamp(3., 1400.);
    }
    fn units_per_pixel(self) -> f32 {
        if self.flat {
            1. / self.camera2d().zoom
        } else {
            (if self.ortho {
                self.span
            } else {
                self.distance * 2. * (self.fov() / 2.).tan()
            }) / self.size.y
        }
    }
    fn fov(self) -> f32 {
        let min_aspect = (self.size.x / self.size.y).min(1.26);
        (2. * (0.358 * 1.26 / min_aspect).atan()).min(2.55)
    }
    pub fn camera3d(self) -> Camera3D {
        if let Some(w) = self.walk {
            let aspect = self.size.x / self.size.y;
            let angle = w.fov.to_radians();
            let fov = if aspect < 1. {
                (2. * ((angle * 0.5).tan() / aspect).atan()).min(2.2)
            } else {
                angle
            };
            return Camera3D::perspective(w.eye, w.eye + w.forward, fov, aspect, 0.025, 2000.);
        }
        let (s, c) = self.yaw.sin_cos();
        let (p, q) = self.pitch.sin_cos();
        let eye = self.target + vec3(s * q, p, c * q) * self.distance;
        let aspect = self.size.x / self.size.y;
        if self.ortho {
            Camera3D::orthographic(eye, self.target, self.span, aspect, 0.025, 4000.)
        } else {
            Camera3D::perspective(eye, self.target, self.fov(), aspect, 0.035, 4000.)
        }
    }
    /// Frame a 2D player without losing the editor camera on rotation.
    pub fn portrait(&mut self, env: Environment, player: Option<Vec3>) {
        self.portrait = None;
        if !self.flat || self.size.x >= self.size.y || env.portrait_width <= 0. {
            return;
        }
        let Some(player) = player else {
            return;
        };
        let height = if env.span > 0. { env.span } else { 12.5 };
        let full_width = if env.width > 0. {
            env.width
        } else {
            height * 1.32
        };
        let zoom = (self.size.x / env.portrait_width.min(full_width)).min(self.size.y / height);
        if !zoom.is_finite() || zoom <= 0. {
            return;
        }
        let travel = ((full_width - self.size.x / zoom) * 0.5).max(0.);
        let x =
            (player.x + env.follow_offset.x).clamp(env.target.x - travel, env.target.x + travel);
        let y = if env.follow {
            self.target.y
        } else {
            env.target.y
        };
        self.portrait = Some((vec2(x, y), zoom));
    }
    pub fn camera2d(self) -> Camera2D {
        if let Some((center, zoom)) = self.portrait {
            return Camera2D::new(center, zoom);
        }
        let zoom = self.size.y.min(self.size.x / self.fit_aspect) / self.span;
        Camera2D::new(self.target.truncate(), zoom)
    }
    pub fn affine(self, m: Mat4) -> Affine2 {
        let linear = Mat2::from_cols(
            m.x_axis.truncate().truncate(),
            m.y_axis.truncate().truncate(),
        );
        self.camera2d().transform(self.size)
            * Affine2::from_mat2_translation(linear, m.w_axis.truncate().truncate())
    }
    pub fn screen(self, p: Vec3) -> Option<Vec2> {
        if self.flat {
            Some(self.camera2d().world_to_screen(p.truncate(), self.size))
        } else {
            Some(self.camera3d().world_to_screen(p, self.size)?.truncate())
        }
    }
    pub fn plane(self, p: Vec2, height: f32) -> Option<Vec2> {
        if self.flat {
            return self.camera2d().screen_to_world(p, self.size);
        }
        let r = self.camera3d().screen_ray(p, self.size)?;
        if r.direction.y.abs() < 1e-5 {
            return None;
        }
        let d = (height - r.origin.y) / r.direction.y;
        let hit = r.at(d);
        (d > 0. && hit.is_finite()).then_some(vec2(hit.x, hit.z))
    }
    pub fn ground(self, pixel: Vec2, sim: &kestrel::project::Simulation) -> Option<Vec2> {
        if let Some(t) = sim.terrain.as_ref().filter(|t| t.visible) {
            let ray = self.camera3d().screen_ray(pixel, self.size)?;
            if let Some(h) = t
                .field
                .raycast(ray.origin - t.translation, ray.direction, 10000.)
            {
                let p = h.position + t.translation;
                return Some(vec2(p.x, p.z));
            }
        }
        self.plane(pixel, 0.)
    }
    pub fn screen_axis(self, origin: Vec3, axis: Vec3) -> Option<(Vec2, f32)> {
        let step = self.units_per_pixel() * 12.;
        let d = self.screen(origin + axis * step)? - self.screen(origin)?;
        if d.length() < 0.5 {
            return None;
        }
        Some((d.normalize(), step / d.length()))
    }
    pub fn movement(self, e: &Engine, pad: Option<crate::touch::Pad>) -> (Vec2, bool) {
        let k = &e.fixed_input;
        let held = |a, b| k.down(a) || k.down(b);
        let mut axis = vec2(
            (i8::from(held(Key::D, Key::Right)) - i8::from(held(Key::A, Key::Left))) as f32,
            (i8::from(held(Key::S, Key::Down)) - i8::from(held(Key::W, Key::Up))) as f32,
        );
        let (touch_axis, touch_action) = pad.map_or((Vec2::ZERO, false), |p| p.movement(k));
        axis += touch_axis;
        let pad = vec2(k.axis(0, Axis::LeftX), k.axis(0, Axis::LeftY));
        if pad.length() > 0.18 {
            axis += pad;
        }
        let boost = touch_action
            || held(Key::LeftShift, Key::RightShift)
            || k.down(Button::Gamepad(
                0,
                if self.walk.is_some() {
                    GamepadButton::East
                } else {
                    GamepadButton::South
                },
            ));
        (axis.clamp_length_max(1.), boost)
    }
    pub fn touch(e: &Engine) -> Option<Vec2> {
        e.input
            .frame()
            .events()
            .iter()
            .find_map(|event| match event {
                Event::Touch {
                    phase: TouchPhase::Started,
                    position,
                    ..
                } => Some(*position),
                _ => None,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portrait_follows_the_player_but_preserves_authored_edges() {
        let env = Environment {
            mode: kestrel::project::Dimension::Two,
            span: 12.,
            width: 22.,
            portrait_width: 9.,
            ..Default::default()
        };
        let mut v = View::new(env, vec2(390., 844.));
        v.portrait(env, Some(vec3(-10., -3., 0.)));
        assert!(v.screen(vec3(-11., 0., 0.)).unwrap().x.abs() < 1e-3);
        let p = vec3(-8., 1., 0.);
        assert!(
            v.plane(v.screen(p).unwrap(), 0.)
                .unwrap()
                .abs_diff_eq(p.truncate(), 1e-5)
        );
        v.size = vec2(844., 390.);
        v.portrait(env, Some(p));
        assert!(v.portrait.is_none());
        assert_eq!(v.target, env.target);
    }
    #[test]
    fn viewport_round_trip_both_projections() {
        for flat in [true, false] {
            for ortho in [true, false] {
                let mut v = View::new(Environment::default(), vec2(838., 622.));
                v.flat = flat;
                v.ortho = ortho;
                v.pan(vec2(5., 12.));
                v.zoom(0.83);
                let point = if flat {
                    vec3(1., 2., 0.)
                } else {
                    vec3(1., 0., 2.)
                };
                let cursor = v.screen(point).unwrap();
                let hit = v.plane(cursor, 0.).unwrap();
                assert!(hit.abs_diff_eq(vec2(1., 2.), 0.002), "{hit:?}");
            }
        }
    }
}
