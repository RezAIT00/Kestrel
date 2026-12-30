use crate::{BodyId, shape::Face};
use glam::Vec2;

/// Contact geometry at detection time, before position correction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ContactPoint {
    /// Midpoint between the two surface anchors, in world space.
    pub position: Vec2,
    pub penetration: f32,
    pub normal_impulse: f32,
    /// Signed impulse in the direction `normal.perp()`.
    pub tangent_impulse: f32,
}

/// A single pair of colliders, including sensors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub a: BodyId,
    pub b: BodyId,
    pub sensor: bool,
    /// Unit vector from A toward B. The impulse on B is along this normal.
    pub normal: Vec2,
    pub(crate) points: [ContactPoint; 2],
    pub(crate) count: usize,
}

impl Contact {
    pub fn points(&self) -> &[ContactPoint] {
        &self.points[..self.count]
    }
    pub(crate) fn pair(&self) -> (BodyId, BodyId) {
        (self.a, self.b)
    }

    pub(crate) fn new(a: BodyId, b: BodyId, sensor: bool, m: Manifold) -> Self {
        Self {
            a,
            b,
            sensor,
            normal: m.normal,
            points: m.points,
            count: m.count,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Collider<'a> {
    pub center: Vec2,
    pub radius: f32,
    pub faces: &'a [Face],
}

impl Collider<'_> {
    pub(crate) fn contains(self, p: Vec2) -> bool {
        if self.faces.is_empty() {
            self.center.distance_squared(p) <= self.radius * self.radius
        } else {
            self.faces.iter().all(|f| f.normal.dot(p - f.vertex) <= 0.0)
        }
    }
}

#[derive(Default)]
pub(crate) struct Manifold {
    pub normal: Vec2,
    pub points: [ContactPoint; 2],
    pub count: usize,
}

impl Manifold {
    fn single(normal: Vec2, position: Vec2, depth: f32) -> Self {
        let mut m = Self {
            normal,
            ..Self::default()
        };
        m.push(position, depth);
        m
    }

    fn push(&mut self, position: Vec2, depth: f32) {
        self.points[self.count] = ContactPoint {
            position,
            penetration: depth.max(0.0),
            ..Default::default()
        };
        self.count += 1;
    }
}

pub(crate) fn collide(a: Collider<'_>, b: Collider<'_>, margin: f32) -> Option<Manifold> {
    match (a.faces.is_empty(), b.faces.is_empty()) {
        (true, true) => {
            let d = b.center - a.center;
            let r = a.radius + b.radius;
            if d.length_squared() > (r + margin).powi(2) {
                return None;
            }
            let normal = d.try_normalize().unwrap_or(Vec2::X);
            let depth = r - d.length();
            Some(Manifold::single(
                normal,
                a.center + normal * (a.radius - 0.5 * depth),
                depth,
            ))
        }
        (true, false) => circle_polygon(a.center, a.radius, b.faces, margin),
        (false, true) => {
            let mut m = circle_polygon(b.center, b.radius, a.faces, margin)?;
            m.normal = -m.normal;
            Some(m)
        }
        (false, false) => polygons(a.faces, b.faces, margin),
    }
}

/// For an interior center the nearest face supplies the exit direction.
/// Outside, also check the Voronoi regions beyond both ends of that edge.
fn circle_polygon(center: Vec2, radius: f32, faces: &[Face], margin: f32) -> Option<Manifold> {
    let mut distance = f32::NEG_INFINITY;
    let mut index = 0;
    for (i, face) in faces.iter().enumerate() {
        let d = face.normal.dot(center - face.vertex);
        if d > radius + margin {
            return None;
        }
        if d > distance {
            index = i;
            distance = d;
        }
    }
    let face = faces[index];
    let mut normal = -face.normal;
    if distance > 0.0 {
        let edge = faces[(index + 1) % faces.len()].vertex - face.vertex;
        let along = (center - face.vertex).dot(edge);
        if along < 0.0 || along > edge.length_squared() {
            let corner = if along < 0.0 {
                face.vertex
            } else {
                face.vertex + edge
            };
            let delta = corner - center;
            if delta.length_squared() > (radius + margin).powi(2) {
                return None;
            }
            distance = delta.length();
            normal = delta.try_normalize().unwrap_or(normal);
        }
    }
    let depth = radius - distance;
    Some(Manifold::single(
        normal,
        center + normal * (radius - 0.5 * depth),
        depth,
    ))
}

/// Least penetration of the incident hull against reference face planes.
/// Using signed support distance (rather than interval intersection length)
/// handles complete containment.
fn reference_face(reference: &[Face], incident: &[Face], margin: f32) -> Option<(usize, f32)> {
    let mut best = (0, f32::NEG_INFINITY);
    for (i, face) in reference.iter().enumerate() {
        let separation = incident
            .iter()
            .map(|v| face.normal.dot(v.vertex - face.vertex))
            .fold(f32::INFINITY, f32::min);
        if separation > margin {
            return None;
        }
        if separation > best.1 {
            best = (i, separation);
        }
    }
    Some(best)
}

fn polygons(a: &[Face], b: &[Face], margin: f32) -> Option<Manifold> {
    let (ia, sa) = reference_face(a, b, margin)?;
    let (ib, sb) = reference_face(b, a, margin)?;
    // Prefer the same reference on nearly parallel, nearly equal axes.
    let flip = sb > sa + 1.0e-5;
    let (reference, incident, i) = if flip { (b, a, ib) } else { (a, b, ia) };
    let Face {
        vertex: start,
        normal,
    } = reference[i];
    let end = reference[(i + 1) % reference.len()].vertex;
    let tangent = normal.perp();
    let length = tangent.dot(end - start).max(0.0);
    let (j, _) = incident
        .iter()
        .enumerate()
        .min_by(|(_, x), (_, y)| normal.dot(x.normal).total_cmp(&normal.dot(y.normal)))?;
    let p = incident[j].vertex;
    let q = incident[(j + 1) % incident.len()].vertex;

    // Clip the incident segment to the slab between the two side planes.
    let t0 = tangent.dot(p - start);
    let t1 = tangent.dot(q - start);
    if t0.min(t1) > length + margin || t0.max(t1) < -margin {
        return None;
    }
    let clipped = if t1 != t0 {
        let at = |t: f32| p.lerp(q, ((t.clamp(0.0, length) - t0) / (t1 - t0)).clamp(0.0, 1.0));
        [at(t0), at(t1)]
    } else {
        [p, q]
    };

    let mut m = Manifold {
        normal: if flip { -normal } else { normal },
        ..Default::default()
    };
    for point in clipped {
        let depth = normal.dot(start - point);
        if depth >= -margin && (m.count == 0 || point.distance_squared(clipped[0]) > 1.0e-12) {
            m.push(point + normal * (0.5 * depth), depth);
        }
    }
    (m.count != 0).then_some(m)
}
