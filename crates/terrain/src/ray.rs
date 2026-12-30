use crate::{Axis, HeightField};
use glam::{DVec3, IVec3, UVec2, UVec3, Vec3};

/// Nearest intersection with a full-resolution terrain triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainHit {
    pub cell: UVec2,
    pub distance: f32,
    pub position: Vec3,
    /// Upward geometric face normal, including when approached from below.
    pub normal: Vec3,
}

#[derive(Clone, Copy)]
pub(crate) struct Ray {
    origin: DVec3,
    direction: DVec3,
    limit: f64,
}

impl Ray {
    pub(crate) fn new(origin: Vec3, direction: Vec3, max_distance: f32) -> Option<Self> {
        if !origin.is_finite()
            || !direction.is_finite()
            || !max_distance.is_finite()
            || max_distance < 0.0
        {
            return None;
        }
        Some(Self {
            origin: origin.as_dvec3(),
            direction: direction.as_dvec3().try_normalize()?,
            limit: max_distance as f64,
        })
    }

    pub(crate) fn at(self, t: f64) -> DVec3 {
        self.origin + t * self.direction
    }
}

pub(crate) struct Visit {
    pub cell: UVec3,
    pub enter: f64,
    pub exit: f64,
    pub normal: IVec3,
}

/// DDA shared by terrain (unbounded Y, closed edges) and voxels (half-open).
pub(crate) struct Walk {
    ray: Ray,
    axes: [Option<Axis>; 3],
    cell: UVec3,
    enter: f64,
    normal: IVec3,
    next: DVec3,
    done: bool,
}

// Normalizing a ray can put mathematically simultaneous crossings a few
// representable values apart. Scale the tolerance by time, never by cell size.
fn simultaneous(a: f64, b: f64) -> bool {
    (a - b).abs() <= 4.0 * f64::EPSILON * a.abs().min(b.abs())
}

impl Walk {
    pub(crate) fn new(ray: Ray, axes: [Option<Axis>; 3]) -> Option<Self> {
        let mut enter = 0.0f64;
        let mut exit = f64::INFINITY;
        let mut normal = IVec3::ZERO;
        let voxels = axes[1].is_some();
        for (i, &axis) in axes.iter().enumerate() {
            let Some(axis) = axis else {
                continue;
            };
            let lo = axis.at(0) as f64;
            let hi = axis.at(axis.cells) as f64;
            let o = ray.origin[i];
            let d = ray.direction[i];
            if d == 0.0 {
                if o < lo || o > hi || (voxels && o == hi) {
                    return None;
                }
                continue;
            }
            let t0 = (lo - o) / d;
            let t1 = (hi - o) / d;
            let near = t0.min(t1);
            if near >= enter {
                if normal == IVec3::ZERO || !simultaneous(near, enter) {
                    normal = IVec3::ZERO;
                    normal[i] = if d > 0.0 { -1 } else { 1 };
                }
                enter = near;
            }
            exit = exit.min(t0.max(t1));
            if enter > ray.limit || enter > exit || (voxels && simultaneous(enter, exit)) {
                return None;
            }
        }

        let mut walk = Self {
            ray,
            axes,
            cell: UVec3::ZERO,
            enter,
            normal,
            next: DVec3::splat(f64::INFINITY),
            done: false,
        };
        let entry = ray.at(enter);
        for (i, &axis) in axes.iter().enumerate() {
            let Some(axis) = axis else {
                continue;
            };
            walk.cell[i] = axis.locate(entry[i]);
            walk.update_plane(i, axis);
            // A projected entry can round into the cell just behind the ray.
            // Skip that cell without changing the volume's entry normal.
            if simultaneous(walk.next[i], enter) {
                walk.advance(i, axis);
            }
        }
        Some(walk)
    }

    // Recompute from exact grid planes instead of accumulating tDelta over long rays.
    fn update_plane(&mut self, i: usize, axis: Axis) {
        let d = self.ray.direction[i];
        if d != 0.0 {
            let plane = self.cell[i] + u32::from(d > 0.0);
            self.next[i] = ((axis.at(plane) as f64 - self.ray.origin[i]) / d).max(self.enter);
        }
    }

    fn advance(&mut self, i: usize, axis: Axis) -> bool {
        let step = if self.ray.direction[i] > 0.0 { 1 } else { -1 };
        let index = self.cell[i] as i32 + step;
        if index < 0 || index >= axis.cells as i32 {
            return false;
        }
        self.cell[i] = index as u32;
        self.update_plane(i, axis);
        true
    }
}

impl Iterator for Walk {
    type Item = Visit;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let crossing = self.next.min_element();
        let visit = Visit {
            cell: self.cell,
            enter: self.enter,
            exit: crossing.min(self.ray.limit),
            normal: self.normal,
        };
        if crossing > self.ray.limit {
            self.done = true;
            return Some(visit);
        }
        self.enter = crossing;
        self.normal = IVec3::ZERO;
        // Cross tied planes together. A corner graze must not visit side voxels.
        for i in 0..3 {
            if !simultaneous(self.next[i], crossing) {
                continue;
            }
            let Some(axis) = self.axes[i] else {
                continue;
            };
            if self.normal == IVec3::ZERO {
                self.normal[i] = if self.ray.direction[i] > 0.0 { -1 } else { 1 };
            }
            if !self.advance(i, axis) {
                self.done = true;
                break;
            }
        }
        Some(visit)
    }
}

impl HeightField {
    /// Two-sided raycast in world metres. Direction is normalized internally.
    /// Includes both endpoints and contacts along the surface. Ignores skirts and LOD.
    pub fn raycast(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<TerrainHit> {
        let ray = Ray::new(origin, direction, max_distance)?;
        let walk = Walk::new(ray, [Some(self.axes[0]), None, Some(self.axes[1])])?;
        for visit in walk {
            let cell = UVec2::new(visit.cell.x, visit.cell.z);
            let a = self.xz(cell).as_dvec2();
            let size = self.xz(cell + UVec2::ONE).as_dvec2() - a;
            let heights = [cell, cell + UVec2::X, cell + UVec2::Y, cell + UVec2::ONE]
                .map(|p| self.raw(p) as f64);
            let [h00, h10, h01, h11] = heights;
            let local = |t| {
                let p = ray.at(t);
                DVec3::new((p.x - a.x) / size.x, p.y, (p.z - a.y) / size.y)
            };
            let diagonal = |p: DVec3| p.x + p.z - 1.0;
            let start = diagonal(local(visit.enter));
            let end = diagonal(local(visit.exit));
            // The height difference is affine on each side of the diagonal.
            let split = if start * end < 0.0 {
                visit.enter + (visit.exit - visit.enter) * (start / (start - end))
            } else {
                visit.exit
            };
            let intervals = [(visit.enter, split), (split, visit.exit)];
            for (index, (lo, hi)) in intervals.into_iter().enumerate() {
                if index == 1 && lo == hi {
                    continue;
                }
                let upper = diagonal(local((lo + hi) * 0.5)) > 0.0;
                let (h, dx, dz, offset) = if upper {
                    (h11, h11 - h01, h11 - h10, 1.0)
                } else {
                    (h00, h10 - h00, h01 - h00, 0.0)
                };
                let gap = |p: DVec3| p.y - h - dx * (p.x - offset) - dz * (p.z - offset);
                let left = gap(local(lo));
                let right = gap(local(hi));
                if left * right > 0.0 {
                    continue;
                }
                let t = if left == 0.0 {
                    lo
                } else {
                    lo + (hi - lo) * (left / (left - right))
                };
                let normal = DVec3::new(-dx / size.x, 1.0, -dz / size.y)
                    .normalize()
                    .as_vec3();
                return Some(TerrainHit {
                    cell,
                    distance: t as f32,
                    position: ray.at(t).as_vec3(),
                    normal,
                });
            }
        }
        None
    }
}
