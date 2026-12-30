//! Narrow phase. Normals always point from the first body toward the second.
use crate::Shape;
use glam::{Mat3, Quat, Vec3};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    fn new(center: Vec3, radius: Vec3) -> Self {
        Self {
            min: center - radius,
            max: center + radius,
        }
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.min.cmple(other.max).all() && other.min.cmple(self.max).all()
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Obb {
    pub center: Vec3,
    pub axes: Mat3,
    pub half: Vec3,
}

impl Obb {
    fn radius(self, n: Vec3) -> f32 {
        (self.axes.transpose() * n).abs().dot(self.half)
    }

    // Center and half vector of the supporting edge parallel to axis i.
    fn edge(self, i: usize, toward: Vec3) -> (Vec3, Vec3) {
        let mut offset = (self.axes.transpose() * toward).signum() * self.half;
        offset[i] = 0.0;
        (
            self.center + self.axes * offset,
            self.axes.col(i) * self.half[i],
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Geometry {
    Plane {
        point: Vec3,
        normal: Vec3,
    },
    Round {
        center: Vec3,
        arm: Vec3,
        radius: f32,
    },
    Box(Obb),
}

impl Geometry {
    pub fn new(shape: Shape, center: Vec3, q: Quat) -> Self {
        match shape {
            Shape::Sphere { radius } => Self::Round {
                center,
                arm: Vec3::ZERO,
                radius,
            },
            Shape::Capsule {
                half_height,
                radius,
            } => Self::Round {
                center,
                arm: q * Vec3::Y * half_height,
                radius,
            },
            Shape::Plane { normal } => Self::Plane {
                point: center,
                normal: q * normal.normalize(),
            },
            Shape::Cuboid { half_extents: half } => Self::Box(Obb {
                center,
                axes: Mat3::from_quat(q),
                half,
            }),
        }
    }

    pub fn bounds(self) -> Option<Bounds> {
        match self {
            Self::Plane { .. } => None,
            Self::Round {
                center,
                arm,
                radius,
            } => Some(Bounds::new(center, arm.abs() + Vec3::splat(radius))),
            Self::Box(b) => Some(Bounds::new(b.center, b.axes.abs() * b.half)),
        }
    }

    pub fn collide(self, other: Self) -> Patch {
        use Geometry::*;
        match (self, other) {
            (Plane { .. }, Plane { .. }) => Patch::default(),
            (Plane { point, normal }, shape) => plane(point, normal, shape),
            (shape, Plane { point, normal }) => plane(point, normal, shape).flipped(),
            (
                Round {
                    center: a,
                    arm: u,
                    radius: r,
                },
                Round {
                    center: b,
                    arm: v,
                    radius: s,
                },
            ) => round_round(a, u, r, b, v, s),
            (
                Box(b),
                Round {
                    center,
                    arm,
                    radius,
                },
            ) => box_round(b, center, arm, radius),
            (
                Round {
                    center,
                    arm,
                    radius,
                },
                Box(b),
            ) => box_round(b, center, arm, radius).flipped(),
            (Box(a), Box(b)) => box_box(a, b),
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Point {
    pub position: Vec3,
    pub depth: f32,
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Patch {
    pub normal: Vec3,
    points: [Point; 4],
    len: usize,
}

impl Patch {
    fn new(normal: Vec3) -> Self {
        Self {
            normal,
            ..Self::default()
        }
    }

    pub fn points(&self) -> &[Point] {
        &self.points[..self.len]
    }

    fn flipped(mut self) -> Self {
        self.normal = -self.normal;
        self
    }

    fn add(&mut self, position: Vec3, depth: f32) {
        if depth >= -1e-6 && self.len < 4 {
            self.points[self.len] = Point {
                position,
                depth: depth.max(0.0),
            };
            self.len += 1;
        }
    }

    // Preserve the deepest witness, then expand coverage of the contact polygon.
    fn polygon(&mut self, vertices: &[Vec3], origin: Vec3, n: Vec3) {
        let mut candidates = [Point::default(); 8];
        let mut count = 0;
        for &p in vertices {
            let depth = n.dot(origin - p);
            if depth >= -1e-6 {
                candidates[count] = Point {
                    position: p + n * (0.5 * depth),
                    depth: depth.max(0.0),
                };
                count += 1;
            }
        }
        while self.len < 4 && count > 0 {
            let mut best = 0;
            let mut score = -1.0;
            for (i, p) in candidates[..count].iter().enumerate() {
                let s = if self.len == 0 {
                    p.depth
                } else {
                    self.points()
                        .iter()
                        .map(|q| (p.position - q.position).cross(n).length_squared())
                        .fold(f32::INFINITY, f32::min)
                };
                if s > score {
                    best = i;
                    score = s;
                }
            }
            if self.len > 0 && score <= 1e-12 {
                break;
            }
            let p = candidates[best];
            self.add(p.position, p.depth);
            count -= 1;
            candidates[best] = candidates[count];
        }
    }
}

fn plane(origin: Vec3, normal: Vec3, shape: Geometry) -> Patch {
    let mut out = Patch::new(normal);
    match shape {
        Geometry::Round {
            center,
            arm,
            radius,
        } => {
            let mut sample = |p: Vec3| {
                let depth = radius - normal.dot(p - origin);
                out.add(p - normal * (radius - depth * 0.5), depth);
            };
            sample(center - arm);
            if arm != Vec3::ZERO {
                sample(center + arm);
            }
        }
        Geometry::Box(b) => {
            let mut vertices = [b.center; 8];
            for (i, v) in vertices.iter_mut().enumerate() {
                for j in 0..3 {
                    let sign = if i & (1 << j) == 0 { -1.0 } else { 1.0 };
                    *v += b.axes.col(j) * (b.half[j] * sign);
                }
            }
            out.polygon(&vertices, origin, normal);
        }
        Geometry::Plane { .. } => {}
    }
    out
}

// Closest witnesses on a + [-1,1]u and b + [-1,1]v. Zero arms represent points.
pub(crate) fn segments(a: Vec3, u: Vec3, b: Vec3, v: Vec3) -> (Vec3, Vec3) {
    let delta = b - a;
    let uu = u.length_squared();
    let vv = v.length_squared();
    let uv = u.dot(v);
    let du = delta.dot(u);
    let dv = delta.dot(v);
    // Cross products preserve precision for nearly parallel shafts.
    let cross = u.cross(v);
    let det = cross.length_squared();
    let mut s = if det > 1e-12 * uu * vv {
        (delta.cross(v).dot(cross) / det).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let t = if vv > 0.0 {
        ((s * uv - dv) / vv).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    if uu > 0.0 {
        s = ((du + t * uv) / uu).clamp(-1.0, 1.0);
    }
    (a + u * s, b + v * t)
}

fn round_round(a: Vec3, u: Vec3, r: f32, b: Vec3, v: Vec3, s: f32) -> Patch {
    let (p, q) = segments(a, u, b, v);
    let d = (q - p).length();
    if d > r + s {
        return Patch::default();
    }
    let n = if d > 1e-7 {
        (q - p) / d
    } else {
        u.cross(v)
            .try_normalize()
            .or_else(|| {
                u.try_normalize()
                    .or_else(|| v.try_normalize())
                    .map(|axis| axis.any_orthonormal_vector())
            })
            .unwrap_or(Vec3::X)
    };
    let mut out = Patch::new(n);
    let offset = n * (0.5 * (r - s));
    // A pair of parallel shafts can support a distributed load.
    if u.length_squared() > 0.0
        && v.length_squared() > 0.0
        && u.cross(v).length_squared() <= 1e-12 * u.length_squared() * v.length_squared()
    {
        let dir = u.normalize();
        let x = (b - a).dot(dir);
        let lo = (-u.length()).max(x - v.length());
        let hi = u.length().min(x + v.length());
        if hi - lo > 1e-5 {
            for t in [lo, hi] {
                out.add((a + b) * 0.5 + dir * (t - 0.5 * x) + offset, r + s - d);
            }
            return out;
        }
    }
    out.add((p + q) * 0.5 + offset, r + s - d);
    out
}

// The squared distance to an AABB is quadratic between consecutive slab
// crossings. Return the entire minimizing interval for parallel face contacts.
pub(crate) fn segment_box(c: Vec3, u: Vec3, h: Vec3) -> (f32, f32) {
    if u == Vec3::ZERO {
        return (0.0, 0.0);
    }
    let mut cuts = [-1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let mut len = 2;
    for i in 0..3 {
        if u[i] == 0.0 {
            continue;
        }
        for x in [-h[i], h[i]] {
            let t = (x - c[i]) / u[i];
            if t > -1.0 && t < 1.0 {
                cuts[len] = t;
                len += 1;
            }
        }
    }
    cuts[..len].sort_unstable_by(f32::total_cmp);
    let mut best = f32::INFINITY;
    let mut interval = (0.0, 0.0);
    for w in cuts[..len].windows(2) {
        let (l, r) = (w[0], w[1]);
        let p = c + u * ((l + r) * 0.5);
        let slope = Vec3::select(p.abs().cmpgt(h), u, Vec3::ZERO);
        let a = slope.length_squared();
        let (t, end) = if a > 0.0 {
            let t = (slope.dot(p.clamp(-h, h) - c) / a).clamp(l, r);
            (t, t)
        } else {
            (l, r)
        };
        let q = c + u * t;
        let d = q.distance_squared(q.clamp(-h, h));
        if d < best || (d == best && end - t > interval.1 - interval.0) {
            interval = (t, end);
            best = d;
        }
    }
    interval
}

fn box_round(b: Obb, center: Vec3, arm: Vec3, radius: f32) -> Patch {
    let c = b.axes.transpose() * (center - b.center);
    let u = b.axes.transpose() * arm;
    let h = b.half;
    let (mut lo, mut hi) = segment_box(c, u, h);
    let p = c + u * lo;
    let dist = p - p.clamp(-h, h);
    let length = dist.length();
    if length > radius {
        return Patch::default();
    }
    let (n, depth) = if length > 1e-6 {
        (dist / length, radius - length)
    } else {
        // Embedded shaft. The minimum translation is a face of the box
        // expanded by the segment, including the new edge-cross-axis faces.
        let mut min = f32::INFINITY;
        let mut dir = Vec3::X;
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            for n in [Some(axis), axis.cross(u).try_normalize()]
                .into_iter()
                .flatten()
            {
                let d = h.dot(n.abs()) + n.dot(u).abs() - n.dot(c).abs();
                if d < min {
                    min = d;
                    dir = if n.dot(c) < 0.0 { -n } else { n };
                }
            }
        }
        (lo, hi) = segment_box(c + dir * min, u, h);
        (dir, radius + min)
    };
    let mut out = Patch::new(b.axes * n);
    let mut push = |t| {
        let mid = c + u * t - n * (radius - 0.5 * depth);
        out.add(b.center + b.axes * mid, depth);
    };
    push(lo);
    if (hi - lo) * u.length() > 1e-5 {
        push(hi);
    }
    out
}

#[derive(Clone, Copy)]
enum Feature {
    FaceA(usize),
    FaceB(usize),
    Edges(usize, usize),
}

fn box_box(a: Obb, b: Obb) -> Patch {
    let delta = b.center - a.center;
    let mut depth = f32::INFINITY;
    let mut normal = Vec3::X;
    let mut feature = Feature::FaceA(0);
    let mut test = |axis: Vec3, f: Feature| {
        let d = a.radius(axis) + b.radius(axis) - axis.dot(delta).abs();
        if d < -1e-6 {
            return false;
        }
        // Prefer distributed face contacts over numerically tied edge contacts.
        let bias = if matches!(f, Feature::Edges(..)) {
            1e-4
        } else {
            0.0
        };
        if d + bias < depth {
            depth = d;
            normal = if axis.dot(delta) < 0.0 { -axis } else { axis };
            feature = f;
        }
        true
    };
    for i in 0..3 {
        if !test(a.axes.col(i), Feature::FaceA(i)) || !test(b.axes.col(i), Feature::FaceB(i)) {
            return Patch::default();
        }
    }
    for i in 0..3 {
        for j in 0..3 {
            let axis = a.axes.col(i).cross(b.axes.col(j));
            if axis.length_squared() > 1e-10 && !test(axis.normalize(), Feature::Edges(i, j)) {
                return Patch::default();
            }
        }
    }
    match feature {
        Feature::FaceA(i) => face_contacts(a, b, normal, i),
        Feature::FaceB(i) => face_contacts(b, a, -normal, i).flipped(),
        Feature::Edges(i, j) => {
            let (p, u) = a.edge(i, normal);
            let (q, v) = b.edge(j, -normal);
            let (pa, pb) = segments(p, u, q, v);
            let mut out = Patch::new(normal);
            out.add((pa + pb) * 0.5, depth);
            out
        }
    }
}

// Clip the most opposed incident face against the four reference side planes.
fn face_contacts(a: Obb, b: Obb, n: Vec3, i: usize) -> Patch {
    let local = b.axes.transpose() * n;
    let j = local.abs().max_position();
    let center = b.center - b.axes.col(j) * (local[j].signum() * b.half[j]);
    let u = b.axes.col((j + 1) % 3) * b.half[(j + 1) % 3];
    let v = b.axes.col((j + 2) % 3) * b.half[(j + 2) % 3];
    let mut polygon = [Vec3::ZERO; 8];
    polygon[..4].copy_from_slice(&[
        center - u - v,
        center + u - v,
        center + u + v,
        center - u + v,
    ]);
    let mut count = 4;
    for k in [(i + 1) % 3, (i + 2) % 3] {
        for axis in [a.axes.col(k), -a.axes.col(k)] {
            let input = polygon;
            let mut prev = input[count - 1];
            let mut da = axis.dot(prev - a.center) - a.half[k];
            let mut len = 0;
            for &curr in &input[..count] {
                let db = axis.dot(curr - a.center) - a.half[k];
                if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
                    polygon[len] = prev.lerp(curr, da / (da - db));
                    len += 1;
                }
                if db <= 0.0 {
                    polygon[len] = curr;
                    len += 1;
                }
                prev = curr;
                da = db;
            }
            count = len;
            if count == 0 {
                return Patch::default();
            }
        }
    }
    let mut out = Patch::new(n);
    out.polygon(&polygon[..count], a.center + n * a.half[i], n);
    out
}
