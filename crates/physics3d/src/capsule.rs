//! Continuous capsule query. The distance to a convex target gives a separating
//! plane. Its crossing time is a lower bound on first impact. Re-evaluating
//! the closest witnesses there handles edges without discretizing the shaft.
use crate::{
    BodyId, QueryFilter, World,
    collision::{Bounds, Geometry, segment_box, segments},
};
use glam::Vec3;

pub(crate) const EPS: f32 = 1.0e-5;

/// A line segment from `center - arm` to `center + arm` expanded by `radius`.
/// Set `arm` to zero for a sphere. The shaft may point in any direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Capsule {
    pub center: Vec3,
    pub arm: Vec3,
    pub radius: f32,
}

/// Distance and witnesses on a linearly swept capsule. Normals point away
/// from the target body. An initial overlap has zero travel and positive depth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CapsuleHit {
    pub body: BodyId,
    pub distance: f32,
    pub center: Vec3,
    /// A point on the moving capsule.
    pub point: Vec3,
    pub normal: Vec3,
    pub depth: f32,
}

impl Capsule {
    pub(crate) fn bounds(self, delta: Vec3) -> Bounds {
        let r = self.arm.abs() + Vec3::splat(self.radius + EPS);
        let to = self.center + delta;
        Bounds {
            min: self.center.min(to) - r,
            max: self.center.max(to) + r,
        }
    }

    // Signed gap, normal and point on the shaft.
    fn gap(self, other: Geometry) -> (f32, Vec3, Vec3) {
        let Self {
            center: c,
            arm: u,
            radius: r,
        } = self;
        let (p, offset, reach) = match other {
            Geometry::Plane { point, normal } => {
                let p = c - u * normal.dot(u).signum();
                return (normal.dot(p - point) - r, normal, p);
            }
            Geometry::Round {
                center,
                arm,
                radius,
            } => {
                let (p, q) = segments(c, u, center, arm);
                (p, p - q, r + radius)
            }
            Geometry::Box(b) => {
                let p = b.axes.transpose() * (c - b.center);
                let d = b.axes.transpose() * u;
                let (lo, hi) = segment_box(p, d, b.half);
                let t = (lo + hi) * 0.5;
                let pt = p + t * d;
                (c + t * u, b.axes * (pt - pt.clamp(-b.half, b.half)), r)
            }
        };
        let length = offset.length();
        if length > 1e-6 {
            return (length - reach, offset / length, p);
        }
        // The shaft itself is embedded. Use the manifold's minimum translation
        // and reconstruct a witness, which is stable even for coincident centers.
        let m = other.collide(Geometry::Round {
            center: c,
            arm: u,
            radius: r,
        });
        if let Some(p) = m.points().iter().max_by(|a, b| a.depth.total_cmp(&b.depth)) {
            return (
                -p.depth,
                m.normal,
                p.position + m.normal * (r - p.depth * 0.5),
            );
        }
        (-reach, Vec3::Y, p)
    }

    pub(crate) fn against(
        self,
        body: BodyId,
        target: Geometry,
        dir: Vec3,
        limit: f32,
        approach: bool,
    ) -> Option<CapsuleHit> {
        let mut distance = 0.0;
        let mut probe = self;
        for _ in 0..24 {
            probe.center = self.center + dir * distance;
            let (gap, normal, p) = probe.gap(target);
            let closing = -dir.dot(normal);
            if gap <= EPS {
                if approach && closing <= 1.0e-5 {
                    return None;
                }
                let point = p - normal * self.radius;
                return (point.is_finite() && normal.is_finite() && gap.is_finite()).then_some(
                    CapsuleHit {
                        body,
                        distance,
                        center: probe.center,
                        point,
                        normal,
                        depth: (-gap).max(0.0),
                    },
                );
            }
            if closing <= 1.0e-7 {
                return None;
            }
            let next = distance + gap / closing;
            if !next.is_finite() || next > limit + EPS || next <= distance {
                return None;
            }
            distance = next.min(limit);
        }
        None
    }
}

impl World {
    /// Sweep without rotating, in world units. Targets stay at their current pose.
    /// Starting contacts, including tangencies, are included at distance zero.
    /// Invalid queries return `None`.
    pub fn sweep_capsule(
        &self,
        capsule: Capsule,
        direction: Vec3,
        max_distance: f32,
        filter: QueryFilter,
    ) -> Option<CapsuleHit> {
        self.cast_capsule(capsule, direction, max_distance, filter, false)
    }
    /// As [`World::sweep_capsule`], in distance order with stable body tie breaks.
    pub fn sweep_capsule_all(
        &self,
        capsule: Capsule,
        direction: Vec3,
        max_distance: f32,
        filter: QueryFilter,
    ) -> Vec<CapsuleHit> {
        let mut hits: Vec<_> = self
            .capsule_hits(capsule, direction, max_distance, filter, false)
            .collect();
        hits.sort_unstable_by(order);
        hits
    }
    pub(crate) fn cast_capsule(
        &self,
        capsule: Capsule,
        direction: Vec3,
        limit: f32,
        filter: QueryFilter,
        approach: bool,
    ) -> Option<CapsuleHit> {
        self.capsule_hits(capsule, direction, limit, filter, approach)
            .min_by(order)
    }
    pub(crate) fn capsule_hits(
        &self,
        capsule: Capsule,
        direction: Vec3,
        limit: f32,
        filter: QueryFilter,
        approach: bool,
    ) -> impl Iterator<Item = CapsuleHit> + '_ {
        let dir = direction.try_normalize().filter(|v| {
            v.is_finite()
                && capsule.center.is_finite()
                && capsule.arm.is_finite()
                && capsule.radius.is_finite()
                && capsule.radius > 0.0
                && limit >= 0.
        });
        let bounds = dir
            .filter(|_| limit.is_finite())
            .map(|v| capsule.bounds(v * limit));
        self.selected(filter).filter_map(move |(body, target)| {
            let dir = dir?;
            if let Some(bounds) = bounds
                && let Some(other) = target.bounds()
                && !bounds.overlaps(other)
            {
                return None;
            }
            capsule.against(body, target, dir, limit, approach)
        })
    }
}

fn order(a: &CapsuleHit, b: &CapsuleHit) -> std::cmp::Ordering {
    a.distance.total_cmp(&b.distance).then(a.body.cmp(&b.body))
}
