//! Fixed colliders in the movement plane. AI, radar and the live character
//! reference the same active obstacle list, including channel-controlled doors.
use crate::{Blocker, Board, Error, Result, require};
use glam::Vec2;
use kestrel_ecs::Entity;
use kestrel_physics2d::{Body, BodyId, QueryFilter, Shape, World};

#[derive(Clone, Copy, Debug)]
pub struct Obstacle {
    pub center: Vec2,
    pub half_extents: Vec2,
    pub radius: f32,
}
impl Obstacle {
    pub fn is_box(self) -> bool {
        self.half_extents != Vec2::ZERO
    }
    pub fn extent(self) -> Vec2 {
        self.half_extents + Vec2::splat(self.radius)
    }
    pub fn overlaps(self, p: Vec2, padding: f32) -> bool {
        let d = ((p - self.center).abs() - self.half_extents).max(Vec2::ZERO);
        d.length_squared() < (self.radius + padding).powi(2)
    }
}

pub(crate) struct Obstacles {
    pub active: Vec<Obstacle>,
    all: Vec<(Entity, BodyId, Obstacle)>,
    world: World,
}

impl Obstacles {
    pub fn new() -> Self {
        Self {
            active: Vec::new(),
            all: Vec::new(),
            world: World::new(Vec2::ZERO),
        }
    }
    pub fn empty(&self) -> bool {
        self.all.is_empty()
    }
    pub fn insert(
        &mut self,
        e: Entity,
        node: crate::NodeId,
        at: Vec2,
        config: Blocker,
        visible: bool,
    ) -> Result<()> {
        let h = config.half_extents;
        let (shape, r) = if h == Vec2::ZERO {
            (Shape::circle(config.radius), config.radius)
        } else {
            require(
                h.is_finite() && h.min_element() >= 0.0001 && h.max_element() <= 1e4,
                "box blockers need two positive half_extents, or both zero for a circle",
            )?;
            (Shape::rectangle(h.x * 2., h.y * 2.), 0.)
        };
        let mut body = Body::fixed(shape, at);
        body.user_data = node.into();
        body.sensor = !visible;
        let id = self.world.insert(body).map_err(|e| Error(e.to_string()))?;
        let obstacle = Obstacle {
            center: at,
            half_extents: h,
            radius: r,
        };
        self.all.push((e, id, obstacle));
        if visible {
            self.active.push(obstacle);
        }
        Ok(())
    }
    // Sweep against the union of both kinds of obstacle in mixed levels.
    // Pure tile maps keep their spatially local tile controller.
    pub fn add_tiles(&mut self, board: &Board) -> Result<()> {
        if self.empty() {
            return Ok(());
        }
        for (i, r) in board.rectangles().enumerate() {
            require(
                i < 2048,
                "mixed obstacle map exceeds 2048 merged tile colliders",
            )?;
            let size = r.max - r.min;
            let mut body = Body::fixed(Shape::rectangle(size.x, size.y), (r.min + r.max) * 0.5);
            body.user_data = board.id.into();
            self.world.insert(body).map_err(|e| Error(e.to_string()))?;
        }
        Ok(())
    }
    pub fn refresh(&mut self, mut visible: impl FnMut(Entity) -> bool) {
        self.active.clear();
        for &(e, id, shape) in &self.all {
            let enabled = visible(e);
            self.world.body_mut(id).unwrap().sensor = !enabled;
            if enabled {
                self.active.push(shape);
            }
        }
    }
    pub fn slide(&self, p: Vec2, delta: Vec2, radius: f32) -> Vec2 {
        // A malformed external control should never make the avatar bypass a wall.
        self.world
            .slide_circle(p, delta, radius, QueryFilter::default())
            .unwrap_or(p)
    }
    pub(crate) fn world(&self) -> &World {
        &self.world
    }
}
