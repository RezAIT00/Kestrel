//! Moving sphere against the Minkowski sum of each supported shape.
use crate::{
    Body, BodyId, BodyKind, QueryFilter, Shape, World,
    collision::{Geometry, Obb},
    query::cast,
    solver::State,
};
use glam::Vec3;
use std::collections::HashSet;

/// A swept sphere at the first time it touches a collider. `normal` points
/// away from the target. Initial overlap follows raycast's zero-hit convention.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SweepHit {
    pub body: BodyId,
    pub distance: f32,
    pub center: Vec3,
    /// The witness on the moving sphere, center - normal * radius.
    pub point: Vec3,
    pub normal: Vec3,
}

impl World {
    /// Cast a sphere along a ray, returning the closest impact. The direction
    /// is normalized internally. All targets use their current poses.
    pub fn sweep_sphere(
        &self,
        origin: Vec3,
        radius: f32,
        direction: Vec3,
        max_distance: f32,
        filter: QueryFilter,
    ) -> Option<SweepHit> {
        self.sweeps(origin, radius, direction, max_distance, filter)
            .min_by(order)
    }
    /// All sphere cast impacts, sorted by distance and then handle.
    pub fn sweep_sphere_all(
        &self,
        origin: Vec3,
        radius: f32,
        direction: Vec3,
        max_distance: f32,
        filter: QueryFilter,
    ) -> Vec<SweepHit> {
        let mut hits: Vec<_> = self
            .sweeps(origin, radius, direction, max_distance, filter)
            .collect();
        hits.sort_unstable_by(order);
        hits
    }
    fn sweeps(
        &self,
        origin: Vec3,
        radius: f32,
        direction: Vec3,
        max_distance: f32,
        filter: QueryFilter,
    ) -> impl Iterator<Item = SweepHit> + '_ {
        let dir = direction.try_normalize().filter(|_| {
            origin.is_finite() && radius.is_finite() && radius > 0. && max_distance >= 0.
        });
        self.selected(filter).filter_map(move |(body, g)| {
            let dir = dir?;
            let (distance, normal) = sweep(g, origin, dir, radius)?;
            let center = origin + dir * distance;
            let point = center - normal * radius;
            (distance <= max_distance && point.is_finite() && center.is_finite()).then_some(
                SweepHit {
                    body,
                    distance,
                    center,
                    point,
                    normal,
                },
            )
        })
    }
}

fn order(a: &SweepHit, b: &SweepHit) -> std::cmp::Ordering {
    a.distance.total_cmp(&b.distance).then(a.body.cmp(&b.body))
}

fn sweep(shape: Geometry, origin: Vec3, dir: Vec3, radius: f32) -> Option<(f32, Vec3)> {
    match shape {
        Geometry::Plane { point, normal } => cast(
            Geometry::Plane {
                point: point + normal * radius,
                normal,
            },
            origin,
            dir,
        ),
        Geometry::Round {
            center,
            arm,
            radius: r,
        } => cast(
            Geometry::Round {
                center,
                arm,
                radius: r + radius,
            },
            origin,
            dir,
        ),
        Geometry::Box(b) => rounded_box(b, origin, dir, radius),
    }
}

fn rounded_box(b: Obb, origin: Vec3, dir: Vec3, radius: f32) -> Option<(f32, Vec3)> {
    let p = b.axes.transpose() * (origin - b.center);
    let d = b.axes.transpose() * dir;
    let delta = p - p.clamp(-b.half, b.half);
    if delta.length_squared() <= radius * radius {
        return Some((0., -dir));
    }
    // A face hit on the expanded slab is exact only within the original
    // rectangle. The 12 edge capsules cover the rounded edges and corners.
    let expanded = Obb {
        half: b.half + Vec3::splat(radius),
        ..b
    };
    let (near, normal) = cast(Geometry::Box(expanded), origin, dir)?;
    let local = p + d * near;
    let mut best = None;
    for i in 0..3 {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        if near > 0. && local[j].abs() <= b.half[j] && local[k].abs() <= b.half[k] {
            return Some((near, normal));
        }
        let mut arm = Vec3::ZERO;
        arm[i] = b.half[i];
        for u in [-b.half[j], b.half[j]] {
            for v in [-b.half[k], b.half[k]] {
                let mut center = Vec3::ZERO;
                center[j] = u;
                center[k] = v;
                if let Some((t, n)) = cast(
                    Geometry::Round {
                        center,
                        arm,
                        radius,
                    },
                    p,
                    d,
                ) && best.is_none_or(|(old, _)| t < old)
                {
                    best = Some((t, b.axes * n));
                }
            }
        }
    }
    best
}

/// Clamp the predicted center to the first fixed solid on a fast flight.
/// Position integration for the unused fraction is deferred to the next
/// tick. The ordinary contact solver handles friction and restitution.
pub(crate) fn clamp_to_hit(
    i: usize,
    bodies: &[(BodyId, Body)],
    geometry: &[Geometry],
    state: &mut State,
    excluded: &HashSet<(BodyId, BodyId)>,
) {
    let (id, b) = &bodies[i];
    let Shape::Sphere { radius } = b.shape else {
        return;
    };
    if b.kind != BodyKind::Dynamic || b.is_sensor {
        return;
    }
    let travel = state.position - b.position;
    let length = travel.length();
    if length <= radius || !length.is_finite() {
        return;
    }
    let dir = travel / length;
    let min = state.position.min(b.position) - Vec3::splat(radius);
    let max = state.position.max(b.position) + Vec3::splat(radius);
    let mut first = None;
    for ((other, target), &g) in bodies.iter().zip(geometry) {
        if target.kind != BodyKind::Static
            || target.is_sensor
            || b.mask & target.group == 0
            || target.mask & b.group == 0
            || excluded.contains(&((*id).min(*other), (*id).max(*other)))
        {
            continue;
        }
        if let Some(bounds) = g.bounds()
            && (min.cmpgt(bounds.max).any() || max.cmplt(bounds.min).any())
        {
            continue;
        }
        if let Some((distance, mut normal)) = sweep(g, b.position, dir, radius)
            && distance <= length
            && first
                .is_none_or(|(old, _, body)| distance < old || (distance == old && *other < body))
        {
            if distance == 0. {
                let ball = Geometry::Round {
                    center: b.position,
                    arm: Vec3::ZERO,
                    radius,
                };
                let patch = ball.collide(g);
                // An outgoing or near-tangent load on a resting sphere should
                // not block a shot at another object further along the path.
                if patch.points().is_empty() || travel.dot(patch.normal) <= radius * 0.5 {
                    continue;
                }
                normal = -patch.normal;
            }
            if normal.is_finite() {
                first = Some((distance, normal, *other));
            }
        }
    }
    if let Some((distance, normal, _)) = first {
        let center = b.position + dir * distance;
        let inset =
            (4. * f32::EPSILON * (1. + length + center.abs().max_element())).min(radius * 0.001);
        state.position = center - normal * inset;
    }
}
