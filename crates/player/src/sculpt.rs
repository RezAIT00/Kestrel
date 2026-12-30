//! Interactive terrain edits stay in a temporary field until pointer-up.
use super::*;
use kestrel::{
    math::Vec3Swizzles,
    project::{Edit, Sculpt, SculptTool, TerrainLayer},
};
use serde_json::{Value, json};
use std::sync::Arc;

pub struct Sculptor {
    pub draft: Option<TerrainLayer>,
    stamp: Sculpt,
    hover: Option<Vec2>,
    last: Option<Vec2>,
}

impl Sculptor {
    pub fn state(&self) -> Value {
        json!({"tool":self.stamp.tool,"radius":self.stamp.radius,"strength":self.stamp.strength})
    }
    fn cancel(&mut self) {
        self.last = None;
        self.draft = None;
    }
    pub fn overlay(&self, draw: &mut DrawList, view: View, layer: Option<&TerrainLayer>) {
        let (Some(at), Some(t)) = (self.hover, layer) else {
            return;
        };
        let color = if self.draft.is_some() {
            vec4(1., 0.61, 0.18, 1.)
        } else {
            vec4(0.98, 0.99, 1., 0.95)
        };
        for k in [0.32, 1.] {
            let mut previous = None;
            for i in 0..=72 {
                let p = at
                    + Vec2::from_angle(i as f32 * std::f32::consts::TAU / 72.)
                        * self.stamp.radius
                        * k;
                let pixel = t
                    .field
                    .height_at(p)
                    .and_then(|h| view.screen(t.translation + vec3(p.x, h + 0.03, p.y)));
                if let (Some(a), Some(b)) = (previous, pixel) {
                    if k == 1. {
                        draw.line(a, b, 4., vec4(0.08, 0.08, 0.1, 0.45));
                    }
                    draw.line(a, b, k * 1.9 + 0.3, color);
                }
                previous = pixel;
            }
        }
    }
    fn apply(&mut self, point: Vec2) -> Result<(), String> {
        let t = self.draft.as_mut().unwrap();
        let stride = (self.stamp.radius * 0.28).max(t.field.spacing() * 0.24);
        if self.last.is_some_and(|from| from.distance(point) < stride) {
            return Ok(());
        }
        let from = self.last.unwrap_or(point);
        let n = (from.distance(point) / stride).ceil().clamp(1., 48.) as u32;
        for i in 1..=n {
            if t.config.edits.len() >= 2048 {
                return Err("Terrain has reached 2048 brush stamps".into());
            }
            let stamp = Sculpt {
                at: from.lerp(point, i as f32 / n as f32),
                ..self.stamp
            };
            if stamp
                .apply(Arc::make_mut(&mut t.field))
                .map_err(|e| e.to_string())?
                > 0
            {
                t.config.edits.push(stamp);
            }
        }
        self.last = Some(point);
        Ok(())
    }
}
impl App {
    pub fn set_sculpt(&mut self, name: &str, v: &Value) -> Result<(), String> {
        if name == "off" {
            self.sculpt = None;
            self.state();
            return Ok(());
        }
        if self.mode != Mode::Edit {
            return Err("Stop gameplay first".into());
        }
        let Some(t) = self
            .project
            .simulation
            .terrain
            .as_ref()
            .filter(|t| t.visible)
        else {
            return Err("Show a terrain node first".into());
        };
        let stamp: Sculpt = serde_json::from_value(
            json!({"tool":name,"strength":v["strength"],"radius":v["radius"],"at":[0.,0.]}),
        )
        .map_err(|e| e.to_string())?;
        if !(0.0..=1.).contains(&stamp.strength) || !(0.01..=500.).contains(&stamp.radius) {
            return Err("Choose a radius of 0.01–500 and strength of 0–1".into());
        }
        self.selection = Some(t.id);
        self.drag = None;
        self.brush = None;
        self.view.tool = view::Tool::Select;
        self.sculpt = Some(Sculptor {
            draft: None,
            stamp,
            hover: None,
            last: None,
        });
        self.state();
        Ok(())
    }

    pub fn sculpt_input(&mut self, e: &Engine) -> Result<(), String> {
        let (Some(s), Some(t)) = (&mut self.sculpt, &self.project.simulation.terrain) else {
            return Ok(());
        };
        let input = &e.input;
        let touch = View::touch(e);
        let mouse = touch.unwrap_or_else(|| input.mouse_position());
        let layer = s.draft.as_ref().unwrap_or(t);
        let hit = self
            .view
            .camera3d()
            .screen_ray(mouse, self.view.size)
            .and_then(|r| {
                layer
                    .field
                    .raycast(r.origin - layer.translation, r.direction, 10000.)
            });
        s.hover = hit.map(|p| p.position.xz());
        if !input.focused()
            || input.down(MouseButton::Right)
            || input.down(Key::LeftAlt)
            || input.down(MouseButton::Middle)
        {
            s.cancel();
            return Ok(());
        }
        let left = MouseButton::Left;
        if (input.pressed(left) || touch.is_some())
            && let Some(hit) = hit
        {
            s.cancel();
            if s.stamp.tool == SculptTool::Flatten {
                s.stamp.level = hit.position.y;
            }
            s.draft = Some(t.clone());
        }
        if s.draft.is_some() {
            if let Some(p) = s.hover {
                if let Err(e) = s.apply(p) {
                    s.cancel();
                    return Err(e);
                }
            } else {
                s.last = None;
            }
        }
        if (input.released(left) || touch.is_some())
            && let Some(draft) = s.draft.take()
        {
            s.last = None;
            if draft.config.edits.len() != t.config.edits.len() {
                let id = t.id;
                let mut value =
                    self.project.scene().node(id).unwrap().components["terrain"].clone();
                value["edits"] = json!(draft.config.edits);
                self.change(
                    vec![Edit::SetComponent {
                        id,
                        key: "terrain".into(),
                        value,
                    }],
                    Some(id),
                )?;
            }
        }
        Ok(())
    }
}
