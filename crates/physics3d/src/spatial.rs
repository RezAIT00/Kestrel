//! Stackless bounding volume hierarchy for repeated queries against a
//! snapshot. Infinite planes are always visited and never inflate tree nodes.
use crate::{
    BodyId, BodyKind, Capsule, CapsuleHit, QueryFilter, RayHit, World,
    collision::{Bounds, Geometry},
    query,
};
use glam::Vec3;

#[derive(Clone, Copy, Debug)]
struct Item {
    body: BodyId,
    shape: Geometry,
    bounds: Bounds,
}
#[derive(Clone, Copy, Debug)]
struct Branch {
    bounds: Bounds,
    first: usize,
    count: usize,
    skip: usize,
}

/// Immutable geometric snapshot. Querying never allocates or borrows the
/// source world. Rebuild after editing colliders. Bodies removed from the
/// source remain in this snapshot. Results use their original handles.
#[derive(Default, Debug, Clone)]
pub struct QueryIndex {
    planes: Vec<(BodyId, Geometry)>,
    items: Vec<Item>,
    tree: Vec<Branch>,
}

impl World {
    /// Include all matching colliders, frozen at their current poses.
    pub fn query_index(&self, filter: QueryFilter) -> QueryIndex {
        QueryIndex::build(self.selected(filter))
    }
    /// Include only fixed colliders, e.g. for a navigation bake.
    pub fn static_index(&self, filter: QueryFilter) -> QueryIndex {
        QueryIndex::build(
            self.selected(filter)
                .filter(|(id, _)| self.body(*id).is_some_and(|b| b.kind == BodyKind::Static)),
        )
    }
}

fn tree(items: &mut [Item], first: usize, out: &mut Vec<Branch>) {
    let mut bounds = items[0].bounds;
    for item in &items[1..] {
        bounds.min = bounds.min.min(item.bounds.min);
        bounds.max = bounds.max.max(item.bounds.max);
    }
    let node = out.len();
    out.push(Branch {
        bounds,
        first,
        count: items.len(),
        skip: node + 1,
    });
    if items.len() <= 4 {
        return;
    }
    let span = bounds.max - bounds.min;
    let axis = if span.x >= span.y.max(span.z) {
        0
    } else if span.y >= span.z {
        1
    } else {
        2
    };
    let mid = items.len() / 2;
    let key = |item: &Item| item.bounds.min[axis] + item.bounds.max[axis];
    items.select_nth_unstable_by(mid, |a, b| {
        key(a).total_cmp(&key(b)).then(a.body.cmp(&b.body))
    });
    let (left, right) = items.split_at_mut(mid);
    tree(left, first, out);
    tree(right, first + mid, out);
    out[node].skip = out.len();
    out[node].count = 0;
}

// Slabs parallel to the query ray include their boundary, without relying
// on the behaviour of NaN from zero times infinity.
fn intersects(bounds: Bounds, origin: Vec3, dir: Vec3, mut exit: f32) -> bool {
    let mut enter = 0_f32;
    let lo = bounds.min - Vec3::splat(1e-5);
    let hi = bounds.max + Vec3::splat(1e-5);
    for i in 0..3 {
        if dir[i] == 0. {
            if origin[i] < lo[i] || origin[i] > hi[i] {
                return false;
            }
        } else {
            let a = (lo[i] - origin[i]) / dir[i];
            let b = (hi[i] - origin[i]) / dir[i];
            enter = enter.max(a.min(b));
            exit = exit.min(a.max(b));
            if enter > exit {
                return false;
            }
        }
    }
    true
}
impl QueryIndex {
    fn build(source: impl Iterator<Item = (BodyId, Geometry)>) -> Self {
        let mut index = Self::default();
        for (body, shape) in source {
            if let Some(bounds) = shape.bounds() {
                index.items.push(Item {
                    body,
                    shape,
                    bounds,
                });
            } else {
                index.planes.push((body, shape));
            }
        }
        if !index.items.is_empty() {
            index.tree.reserve(index.items.len());
            tree(&mut index.items, 0, &mut index.tree);
        }
        index
    }
    pub fn len(&self) -> usize {
        self.planes.len() + self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn visit(
        &self,
        intersects: impl Fn(Bounds) -> bool,
        mut stop: impl FnMut(BodyId, Geometry) -> bool,
    ) -> bool {
        for &(id, g) in &self.planes {
            if stop(id, g) {
                return true;
            }
        }
        let mut i = 0;
        while let Some(node) = self.tree.get(i) {
            if !intersects(node.bounds) {
                i = node.skip;
                continue;
            }
            for item in &self.items[node.first..node.first + node.count] {
                if intersects(item.bounds) && stop(item.body, item.shape) {
                    return true;
                }
            }
            i += 1;
        }
        false
    }

    /// Closest hit with the same distance, normal and tie breaks as [`World::raycast`].
    pub fn raycast(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<RayHit> {
        let dir = direction.try_normalize()?;
        if !origin.is_finite() || max_distance.is_nan() || max_distance < 0. {
            return None;
        }
        let mut result = None;
        self.visit(
            |b| intersects(b, origin, dir, max_distance),
            |body, shape| {
                if let Some((distance, normal)) = query::cast(shape, origin, dir)
                    && distance <= max_distance
                    && distance.is_finite()
                    && normal.is_finite()
                {
                    let hit = RayHit {
                        body,
                        distance,
                        normal,
                        point: origin + dir * distance,
                    };
                    if result
                        .as_ref()
                        .is_none_or(|old| query::order(&hit, old).is_lt())
                    {
                        result = Some(hit);
                    }
                }
                false
            },
        );
        result
    }

    /// Stops at the first overlapping shape, including tangency.
    pub fn overlaps_capsule(&self, c: Capsule) -> bool {
        if !valid(c) {
            return false;
        }
        let bounds = c.bounds(Vec3::ZERO);
        let query = Geometry::Round {
            center: c.center,
            arm: c.arm,
            radius: c.radius,
        };
        self.visit(
            |b| bounds.overlaps(b),
            |_, g| !query.collide(g).points().is_empty(),
        )
    }

    /// Cast a capsule along a line without rotating the shaft.
    pub fn sweep_capsule(
        &self,
        c: Capsule,
        direction: Vec3,
        max_distance: f32,
    ) -> Option<CapsuleHit> {
        let dir = direction.try_normalize()?;
        if !valid(c) || max_distance.is_nan() || max_distance < 0. {
            return None;
        }
        let extent = c.arm.abs() + Vec3::splat(c.radius);
        let mut result: Option<CapsuleHit> = None;
        self.visit(
            |b| {
                intersects(
                    Bounds {
                        min: b.min - extent,
                        max: b.max + extent,
                    },
                    c.center,
                    dir,
                    max_distance,
                )
            },
            |body, g| {
                if let Some(hit) = c.against(body, g, dir, max_distance, false)
                    && result.is_none_or(|old| {
                        hit.distance
                            .total_cmp(&old.distance)
                            .then(hit.body.cmp(&old.body))
                            .is_lt()
                    })
                {
                    result = Some(hit);
                }
                false
            },
        );
        result
    }
}

fn valid(c: Capsule) -> bool {
    c.center.is_finite() && c.arm.is_finite() && c.radius > 0. && c.radius.is_finite()
}
