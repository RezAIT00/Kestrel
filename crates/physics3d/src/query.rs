use crate::{Body, BodyId, PhysicsError, Shape, World, body::rotation, collision::Geometry};
use glam::{Quat, Vec3};

/// Query masks select body groups independently of pairwise collision masks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryFilter {
    pub mask: u32,
    pub include_sensors: bool,
    pub exclude: Option<BodyId>,
}

impl Default for QueryFilter {
    fn default() -> Self {
        Self {
            mask: u32::MAX,
            include_sensors: true,
            exclude: None,
        }
    }
}

impl QueryFilter {
    fn allows(self, id: BodyId, b: &Body) -> bool {
        self.exclude != Some(id)
            && (self.include_sensors || !b.is_sensor)
            && self.mask & b.group != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub body: BodyId,
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

impl World {
    /// Closest hit. Direction is normalized internally. A ray starting in a
    /// solid hits at zero with normal opposite the ray. Invalid rays miss.
    pub fn raycast(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
        filter: QueryFilter,
    ) -> Option<RayHit> {
        self.hits(origin, direction, max_distance, filter)
            .min_by(order)
    }

    /// One hit per intersected body, ordered by distance then handle.
    pub fn raycast_all(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
        filter: QueryFilter,
    ) -> Vec<RayHit> {
        let mut hits: Vec<_> = self.hits(origin, direction, max_distance, filter).collect();
        hits.sort_unstable_by(order);
        hits
    }

    fn hits(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
        filter: QueryFilter,
    ) -> impl Iterator<Item = RayHit> + '_ {
        let dir = direction
            .try_normalize()
            .filter(|_| origin.is_finite() && max_distance >= 0.0);
        self.selected(filter).filter_map(move |(body, shape)| {
            let dir = dir?;
            let (distance, normal) = cast(shape, origin, dir)?;
            if distance > max_distance || !distance.is_finite() || !normal.is_finite() {
                return None;
            }
            Some(RayHit {
                body,
                distance,
                point: origin + dir * distance,
                normal,
            })
        })
    }

    pub(crate) fn selected(
        &self,
        filter: QueryFilter,
    ) -> impl Iterator<Item = (BodyId, Geometry)> + '_ {
        self.bodies().filter_map(move |(id, b)| {
            if !filter.allows(id, b) || !b.position.is_finite() {
                return None;
            }
            b.shape.validate().ok()?;
            Some((
                id,
                Geometry::new(b.shape, b.position, rotation(b.rotation).ok()?),
            ))
        })
    }

    /// Exact overlap with a posed collider. Results are in handle order.
    /// Two infinite planes are never considered a contact pair.
    pub fn overlap_shape(
        &self,
        shape: Shape,
        position: Vec3,
        orientation: Quat,
        filter: QueryFilter,
    ) -> Result<Vec<BodyId>, PhysicsError> {
        shape.validate()?;
        if !position.is_finite() {
            return Err(PhysicsError::InvalidPose);
        }
        let query = Geometry::new(shape, position, rotation(orientation)?);
        let bounds = query.bounds();
        let mut matches = Vec::new();
        for (id, g) in self.selected(filter) {
            if let (Some(a), Some(b)) = (bounds, g.bounds())
                && !a.overlaps(b)
            {
                continue;
            }
            if !query.collide(g).points().is_empty() {
                matches.push(id);
            }
        }
        matches.sort_unstable();
        Ok(matches)
    }

    pub fn overlap_sphere(
        &self,
        center: Vec3,
        radius: f32,
        filter: QueryFilter,
    ) -> Result<Vec<BodyId>, PhysicsError> {
        self.overlap_shape(Shape::sphere(radius), center, Quat::IDENTITY, filter)
    }

    pub fn overlap_aabb(
        &self,
        min: Vec3,
        max: Vec3,
        filter: QueryFilter,
    ) -> Result<Vec<BodyId>, PhysicsError> {
        let half = (max - min) * 0.5;
        self.overlap_shape(Shape::cuboid(half), min + half, Quat::IDENTITY, filter)
    }
}

pub(crate) fn order(a: &RayHit, b: &RayHit) -> std::cmp::Ordering {
    a.distance.total_cmp(&b.distance).then(a.body.cmp(&b.body))
}

fn sphere(m: Vec3, d: Vec3, r: f32) -> Option<(f32, Vec3)> {
    let along = -m.dot(d);
    if along < 0.0 {
        return None;
    }
    let perpendicular = m + d * along;
    let discriminant = r * r - perpendicular.length_squared();
    if discriminant < 0.0 {
        return None;
    }
    let t = along - discriminant.sqrt();
    Some((
        t.max(0.0),
        (perpendicular - d * discriminant.sqrt()).try_normalize()?,
    ))
}

pub(crate) fn cast(shape: Geometry, origin: Vec3, dir: Vec3) -> Option<(f32, Vec3)> {
    let inside = Some((0.0, -dir));
    match shape {
        Geometry::Plane { point, normal } => {
            let s = normal.dot(origin - point);
            let d = normal.dot(dir);
            if s <= 0.0 {
                return inside;
            }
            if d >= 0.0 {
                return None;
            }
            Some((-s / d, normal))
        }
        Geometry::Box(b) => {
            let p = b.axes.transpose() * (origin - b.center);
            let d = b.axes.transpose() * dir;
            if p.abs().cmple(b.half).all() {
                return inside;
            }
            let mut near = 0.0;
            let mut far = f32::INFINITY;
            let mut normal = Vec3::ZERO;
            for i in 0..3 {
                if d[i] == 0.0 {
                    if p[i].abs() > b.half[i] {
                        return None;
                    }
                    continue;
                }
                let a = (-b.half[i] - p[i]) / d[i];
                let z = (b.half[i] - p[i]) / d[i];
                if a.min(z) > near {
                    near = a.min(z);
                    normal = -d[i].signum() * b.axes.col(i);
                }
                far = far.min(a.max(z));
                if near > far {
                    return None;
                }
            }
            Some((near, normal))
        }
        Geometry::Round {
            center,
            arm,
            radius: r,
        } => {
            let m = origin - center;
            let Some(axis) = arm.try_normalize() else {
                return if m.length_squared() <= r * r {
                    inside
                } else {
                    sphere(m, dir, r)
                };
            };
            let h = arm.length();
            let y = m.dot(axis);
            if (m - axis * y.clamp(-h, h)).length_squared() <= r * r {
                return inside;
            }
            let dy = dir.dot(axis);
            let lateral = dir - axis * dy;
            let offset = m - axis * y;
            let mut best = None;
            // Intersect the infinite cylinder in its radial plane, then
            // restrict the hit to the finite segment between the two caps.
            let speed = lateral.length();
            if speed > 0.0
                && let Some((s, n)) = sphere(offset, lateral / speed, r)
            {
                let t = s / speed;
                if (y + dy * t).abs() <= h && offset.length_squared() >= r * r {
                    best = Some((t, n));
                }
            }
            for p in [m - arm, m + arm] {
                if let Some(hit) = sphere(p, dir, r)
                    && best.is_none_or(|(t, _)| hit.0 < t)
                {
                    best = Some(hit);
                }
            }
            best
        }
    }
}
