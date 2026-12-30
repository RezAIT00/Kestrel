use crate::{
    Aabb, BodyId, Error, Layers, Pose, Shape, World,
    collision::{Collider, collide},
};
use glam::Vec2;

/// Queries see current body edits immediately, even between ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryFilter {
    pub layers: Layers,
    pub exclude: Option<BodyId>,
    pub include_sensors: bool,
}

impl Default for QueryFilter {
    fn default() -> Self {
        Self {
            layers: Layers::ALL,
            exclude: None,
            include_sensors: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub body: BodyId,
    /// Distance travelled by the ray origin or moving circle center.
    pub distance: f32,
    /// Point on the target. A ray starting inside reports its origin.
    pub point: Vec2,
    /// Outward unit normal on the target.
    pub normal: Vec2,
    /// Minimum separation distance for a cast starting inside geometry.
    pub penetration: f32,
}

/// Configuration for the circular sweep-and-slide controller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Character {
    pub radius: f32,
    pub up: Vec2,
    /// Clearance left at obstacles.
    pub skin: f32,
    pub max_slope_angle: f32,
    /// Downward probe length used when the character is not rising.
    pub snap_distance: f32,
    pub max_iterations: u32,
}

impl Default for Character {
    fn default() -> Self {
        Self {
            radius: 0.4,
            up: Vec2::NEG_Y,
            skin: 0.001,
            max_slope_angle: std::f32::consts::FRAC_PI_4,
            snap_distance: 0.05,
            max_iterations: 6,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Movement {
    pub position: Vec2,
    pub ground: Option<RayHit>,
    pub hit_wall: bool,
    pub hit_ceiling: bool,
    /// Motion left after exhausting the slide iteration budget.
    pub remaining: Vec2,
}

impl Movement {
    pub fn grounded(&self) -> bool {
        self.ground.is_some()
    }
}

impl World {
    fn visit(
        &self,
        bounds: Aabb,
        filter: QueryFilter,
        mut f: impl FnMut(BodyId, Collider<'_>),
    ) -> Result<(), Error> {
        if !bounds.is_valid() {
            return Err(Error::InvalidQuery);
        }
        let mut faces = Vec::new();
        for (id, b) in self.bodies() {
            if filter.exclude == Some(id)
                || (b.sensor && !filter.include_sensors)
                || !filter.layers.interacts(b.layers)
            {
                continue;
            }
            b.validate()?;
            let rot = Vec2::from_angle(b.angle);
            if !bounds.intersects(b.shape.bounds(b.position, rot)) {
                continue;
            }
            faces.clear();
            b.shape.append_faces(b.position, rot, &mut faces);
            f(
                id,
                Collider {
                    center: b.position,
                    radius: b.shape.radius(),
                    faces: &faces,
                },
            );
        }
        Ok(())
    }

    /// Broadphase only. Includes shapes whose bounding boxes overlap the box.
    pub fn query_aabb(&self, bounds: Aabb, filter: QueryFilter) -> Result<Vec<BodyId>, Error> {
        let mut hits = Vec::new();
        self.visit(bounds, filter, |id, _| hits.push(id))?;
        Ok(hits)
    }

    /// Exact, including boundaries.
    pub fn query_point(&self, point: Vec2, filter: QueryFilter) -> Result<Vec<BodyId>, Error> {
        let mut hits = Vec::new();
        self.visit(Aabb::new(point, point), filter, |id, c| {
            if c.contains(point) {
                hits.push(id);
            }
        })?;
        Ok(hits)
    }

    /// Exact overlap with a temporary collider. No body or event is created.
    pub fn overlap_shape(
        &self,
        shape: &Shape,
        pose: Pose,
        filter: QueryFilter,
    ) -> Result<Vec<BodyId>, Error> {
        shape.validate()?;
        if !pose.angle.is_finite() || !pose.position.is_finite() {
            return Err(Error::InvalidQuery);
        }
        let rot = Vec2::from_angle(pose.angle);
        let mut faces = Vec::new();
        shape.append_faces(pose.position, rot, &mut faces);
        let probe = Collider {
            center: pose.position,
            radius: shape.radius(),
            faces: &faces,
        };
        let mut hits = Vec::new();
        self.visit(shape.bounds(pose.position, rot), filter, |id, c| {
            if collide(probe, c, 0.0).is_some() {
                hits.push(id);
            }
        })?;
        Ok(hits)
    }

    /// Closest solid hit. Direction need not be normalized.
    pub fn raycast(
        &self,
        origin: Vec2,
        direction: Vec2,
        max_distance: f32,
        filter: QueryFilter,
    ) -> Result<Option<RayHit>, Error> {
        self.cast_circle(origin, 0.0, direction, max_distance, filter)
    }

    /// Continuous translation against stationary copies of the current colliders.
    /// Includes rounded polygon corners. Zero radius is a ray.
    pub fn cast_circle(
        &self,
        origin: Vec2,
        radius: f32,
        direction: Vec2,
        max_distance: f32,
        filter: QueryFilter,
    ) -> Result<Option<RayHit>, Error> {
        let dir = direction.try_normalize().ok_or(Error::InvalidQuery)?;
        if !origin.is_finite()
            || !radius.is_finite()
            || radius < 0.0
            || !max_distance.is_finite()
            || max_distance < 0.0
        {
            return Err(Error::InvalidQuery);
        }
        self.cast(
            Sweep {
                origin,
                dir,
                radius,
                length: max_distance,
            },
            filter,
            false,
        )
    }

    fn cast(
        &self,
        ray: Sweep,
        filter: QueryFilter,
        approaching_only: bool,
    ) -> Result<Option<RayHit>, Error> {
        let end = ray.origin + ray.dir * ray.length;
        let half = Vec2::splat(ray.radius);
        let bounds = Aabb::new(ray.origin.min(end) - half, ray.origin.max(end) + half);
        let mut best: Option<RayHit> = None;
        self.visit(bounds, filter, |id, target| {
            let Some(hit) = ray.hit(id, target) else {
                return;
            };
            if approaching_only && hit.normal.dot(ray.dir) >= -1.0e-6 {
                return;
            }
            if best.is_none_or(|b| {
                hit.distance < b.distance
                    || (hit.distance == b.distance && hit.penetration > b.penetration)
            }) {
                best = Some(hit);
            }
        })?;
        Ok(best)
    }

    /// Resolve overlap, sweep, slide, and optionally snap to walkable ground.
    /// Does not change the world. Exclude the avatar's own body via the filter.
    pub fn move_character(
        &self,
        start: Vec2,
        displacement: Vec2,
        character: Character,
        filter: QueryFilter,
    ) -> Result<Movement, Error> {
        self.move_controller(start, displacement, character, filter, false)
    }

    /// Continuous, gravity-free circle sweep and slide for top-down movement.
    /// This treats every normal alike, resolves initial overlap and ignores
    /// sensors. The input radius is the full clearance, with no extra skin.
    pub fn slide_circle(
        &self,
        start: Vec2,
        displacement: Vec2,
        radius: f32,
        filter: QueryFilter,
    ) -> Result<Vec2, Error> {
        let c = Character {
            radius,
            skin: 0.,
            snap_distance: 0.,
            ..Character::default()
        };
        self.move_controller(start, displacement, c, filter, true)
            .map(|m| m.position)
    }

    fn move_controller(
        &self,
        start: Vec2,
        displacement: Vec2,
        character: Character,
        mut filter: QueryFilter,
        planar: bool,
    ) -> Result<Movement, Error> {
        let c = character;
        let up = c.up.try_normalize().ok_or(Error::InvalidQuery)?;
        if !start.is_finite()
            || !displacement.is_finite()
            || !c.radius.is_finite()
            || c.radius <= 0.0
            || !c.skin.is_finite()
            || c.skin < 0.0
            || !c.snap_distance.is_finite()
            || c.snap_distance < 0.0
            || c.max_iterations == 0
            || !(0.0..std::f32::consts::FRAC_PI_2).contains(&c.max_slope_angle)
        {
            return Err(Error::InvalidQuery);
        }
        filter.include_sensors = false;
        let slope_cos = c.max_slope_angle.cos();
        let mut movement = Movement {
            position: start,
            ground: None,
            hit_wall: false,
            hit_ceiling: false,
            remaining: displacement,
        };
        let mut sweep = Sweep {
            origin: start,
            dir: -up,
            // Offset all features (including corners) by the same clearance,
            // including at rest and when resolving initial overlaps.
            radius: c.radius + c.skin,
            length: 0.0,
        };
        // Resolve initial overlap, deepest first. Ignore contacts at rest.
        for _ in 0..c.max_iterations {
            let Some(hit) = self.cast(sweep, filter, false)? else {
                break;
            };
            if hit.penetration <= 0.0 {
                break;
            }
            sweep.origin += hit.normal * hit.penetration;
        }
        for _ in 0..c.max_iterations {
            let Some(dir) = movement.remaining.try_normalize() else {
                break;
            };
            sweep.dir = dir;
            sweep.length = movement.remaining.length();
            let Some(hit) = self.cast(sweep, filter, true)? else {
                sweep.origin += movement.remaining;
                movement.remaining = Vec2::ZERO;
                break;
            };
            sweep.origin += dir * hit.distance + hit.normal * hit.penetration;
            let left = dir * (sweep.length - hit.distance);
            let alignment = hit.normal.dot(up);
            movement.remaining = left - hit.normal * left.dot(hit.normal);
            if planar {
                continue;
            }
            if alignment <= -slope_cos {
                movement.hit_ceiling = true;
            } else if alignment < slope_cos {
                movement.hit_wall = true;
                // Horizontal intent alone may not climb a steep slope.
                if alignment > 0.0 && movement.remaining.dot(up) > left.dot(up).max(0.0) {
                    movement.remaining = Vec2::ZERO;
                }
            }
        }
        if !planar && displacement.dot(up) <= 0.0 {
            sweep.dir = -up;
            sweep.length = c.snap_distance + 1.0e-6;
            if let Some(hit) = self.cast(sweep, filter, true)? {
                let alignment = hit.normal.dot(up);
                if alignment >= slope_cos {
                    sweep.origin -= up * hit.distance;
                    movement.ground = Some(hit);
                }
            }
        }
        movement.position = sweep.origin;
        Ok(movement)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Sweep {
    pub origin: Vec2,
    pub dir: Vec2,
    pub length: f32,
    pub radius: f32,
}

impl Sweep {
    pub fn hit(self, id: BodyId, target: Collider<'_>) -> Option<RayHit> {
        let probe = Collider {
            center: self.origin,
            radius: self.radius,
            faces: &[],
        };
        if let Some(m) = collide(probe, target, 0.0) {
            let normal = -m.normal;
            let penetration = m.points[0].penetration;
            let point = if self.radius == 0.0 {
                self.origin
            } else {
                self.origin + normal * (penetration - self.radius)
            };
            return Some(RayHit {
                body: id,
                point,
                distance: 0.0,
                normal,
                penetration,
            });
        }

        if target.faces.is_empty() {
            return self.disk(id, target.center, self.radius + target.radius);
        }
        let mut best: Option<RayHit> = None;
        for (i, f) in target.faces.iter().enumerate() {
            // Sweep against the parallel offset of each segment. The vertex
            // disks below cover precisely the gaps between offset segments.
            let rate = self.dir.dot(f.normal);
            if rate < 0.0 {
                let t = (self.radius - (self.origin - f.vertex).dot(f.normal)) / rate;
                if (0.0..=self.length).contains(&t) && best.is_none_or(|b| t < b.distance) {
                    let point = self.origin + self.dir * t - f.normal * self.radius;
                    let edge = target.faces[(i + 1) % target.faces.len()].vertex - f.vertex;
                    let along = (point - f.vertex).dot(edge);
                    if (0.0..=edge.length_squared()).contains(&along) {
                        best = Some(RayHit {
                            body: id,
                            point,
                            distance: t,
                            normal: f.normal,
                            penetration: 0.0,
                        });
                    }
                }
            }
            if self.radius > 0.0
                && let Some(hit) = self.disk(id, f.vertex, self.radius)
                && best.is_none_or(|b| hit.distance < b.distance)
            {
                best = Some(hit);
            }
        }
        best
    }

    fn disk(self, id: BodyId, center: Vec2, radius: f32) -> Option<RayHit> {
        // Use the perpendicular distance to the line to avoid subtracting two
        // very large squared lengths on long, near-tangent casts.
        let d = center - self.origin;
        let perpendicular = d.perp_dot(self.dir);
        let discriminant = radius * radius - perpendicular * perpendicular;
        if discriminant < 0.0 {
            return None;
        }
        let t = d.dot(self.dir) - discriminant.sqrt();
        if !(0.0..=self.length).contains(&t) {
            return None;
        }
        let normal = (self.dir * t - d).try_normalize().unwrap_or(-self.dir);
        let point = center + normal * (radius - self.radius);
        Some(RayHit {
            body: id,
            point,
            distance: t,
            normal,
            penetration: 0.0,
        })
    }
}
