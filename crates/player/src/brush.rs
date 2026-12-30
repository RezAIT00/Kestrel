//! Transient brush state. A whole drag becomes a single scene transaction.
use super::*;
use kestrel::{
    math::IVec2,
    project::{Edit, TILE_CODES},
};
use serde_json::{Value, json};
use std::collections::HashSet;

pub struct Brush {
    mode: String,
    code: char,
    hover: Option<IVec2>,
    active: bool,
    previous: Option<IVec2>,
    cells: HashSet<IVec2>,
}
impl Brush {
    pub fn state(&self) -> Value {
        json!({"mode":self.mode,"tile":self.code})
    }
    fn reset(&mut self) {
        self.active = false;
        self.cells.clear();
        self.previous = None;
    }
    fn stroke(&mut self, c: IVec2) {
        if self.mode == "fill" && !self.cells.is_empty() {
            return;
        }
        if let Some(from) = self.previous {
            let steps = (from - c).abs().max_element();
            for i in 1..steps {
                let p = from.as_vec2().lerp(c.as_vec2(), i as f32 / steps as f32);
                self.cells.insert(p.round().as_ivec2());
            }
        }
        self.cells.insert(c);
        self.previous = Some(c);
    }
}
impl App {
    pub fn set_brush(&mut self, name: &str, v: &Value) -> Result<(), String> {
        if name == "off" {
            self.brush = None;
            self.state();
            return Ok(());
        }
        if self.mode != Mode::Edit {
            return Err("Stop play mode to paint".into());
        }
        let map = self
            .project
            .simulation
            .board
            .as_ref()
            .filter(|m| m.visible)
            .ok_or("Add or show a tile layer first")?;
        if !matches!(name, "paint" | "erase" | "fill") {
            return Err("Unknown brush mode".into());
        }
        let code = v["tile"]
            .as_str()
            .and_then(|s| s.chars().next())
            .filter(|c| TILE_CODES.contains(*c))
            .ok_or("Unknown tile")?;
        self.selection = Some(map.id);
        self.drag = None;
        self.view.tool = view::Tool::Select;
        self.brush = Some(Brush {
            mode: name.into(),
            code,
            hover: None,
            active: false,
            previous: None,
            cells: HashSet::new(),
        });
        self.state();
        Ok(())
    }

    pub fn brush_input(&mut self, e: &Engine) -> Result<(), String> {
        let Some(brush) = &mut self.brush else {
            return Ok(());
        };
        let Some(map) = &self.project.simulation.board else {
            return Ok(());
        };
        let input = &e.input;
        let touch = View::touch(e);
        let cell = self
            .view
            .plane(touch.unwrap_or_else(|| input.mouse_position()), 0.)
            .and_then(|p| map.cell(p));
        brush.hover = cell;
        if !input.focused() || input.down(MouseButton::Right) || input.down(Key::LeftAlt) {
            brush.reset();
            return Ok(());
        }
        let left = MouseButton::Left;
        if input.pressed(left) || touch.is_some() {
            brush.reset();
            brush.active = true;
        }
        if brush.active {
            if let Some(c) = cell {
                brush.stroke(c);
            } else {
                brush.previous = None;
            }
        }
        if brush.active && (input.released(left) || touch.is_some()) {
            let code = if brush.mode == "erase" {
                '.'
            } else {
                brush.code
            };
            let cells = brush.cells.iter().copied().collect::<Vec<_>>();
            brush.reset();
            if !cells.is_empty() {
                let layer = map
                    .paint(&cells, code, brush.mode == "fill")
                    .map_err(|e| e.to_string())?;
                self.change(
                    vec![Edit::SetComponent {
                        id: map.id,
                        key: "tiles".into(),
                        value: json!(layer),
                    }],
                    None,
                )?;
            }
        }
        Ok(())
    }

    pub fn brush_overlay(&self, list: &mut DrawList) {
        let (Some(brush), Some(board)) = (&self.brush, &self.project.simulation.board) else {
            return;
        };
        let cam = self.view.camera2d();
        let color = if brush.mode == "erase" {
            vec4(1., 0.31, 0.24, 1.)
        } else {
            vec4(1., 0.87, 0.41, 1.)
        };
        let project =
            |cell| cam.world_to_screen(board.map.grid.tile_to_world(cell), self.view.size);
        let size = Vec2::splat(board.size * cam.zoom);
        for cell in &brush.cells {
            list.rect(
                Rect::from_min_size(project(*cell), size),
                color.truncate().extend(0.35),
            );
        }
        if let Some(cell) = brush.hover {
            list.rect_outline(Rect::from_min_size(project(cell), size), 2., color);
        }
        let min = project(board.bounds.min);
        let extent = project(board.bounds.max + IVec2::ONE) - min;
        list.rect_outline(Rect::from_min_size(min, extent), 1., vec4(1., 1., 1., 0.48));
    }
}
