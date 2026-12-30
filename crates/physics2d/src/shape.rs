use crate::Error;
use glam::{DVec2, Vec2};
use std::sync::Arc;

/// Closed bounds. Touching counts as intersecting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec2,
    pub max: Vec2,
}

impl Aabb {
    pub fn new(min: Vec2, max: Vec2) -> Self {
        Self { min, max }
    }

    pub fn is_valid(self) -> bool {
        self.min.is_finite() && self.max.is_finite() && self.min.cmple(self.max).all()
    }

    pub fn intersects(self, other: Self) -> bool {
        self.min.cmple(other.max).all() && other.min.cmple(self.max).all()
    }

    pub fn contains(self, point: Vec2) -> bool {
        self.min.cmple(point).all() && point.cmple(self.max).all()
    }
}

/// One solid, uniform collider centered on its body's center of mass.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Circle { radius: f32 },
    Box { half_extents: Vec2 },
    Convex(Arc<Convex>),
}

/// Hull vertices are centered at their area centroid, in positive winding order.
#[derive(Clone, Debug, PartialEq)]
pub struct Convex {
    vertices: Vec<Vec2>,
    normals: Vec<Vec2>,
    area: f32,
    unit_inertia: f32,
}

impl Convex {
    pub fn vertices(&self) -> &[Vec2] {
        &self.vertices
    }
}

impl Shape {
    pub fn circle(radius: f32) -> Self {
        Self::Circle { radius }
    }

    /// Full width and height in local coordinates.
    pub fn rectangle(width: f32, height: f32) -> Self {
        Self::Box {
            half_extents: Vec2::new(width, height) * 0.5,
        }
    }

    /// Constructs the convex hull of a point cloud, removing duplicates,
    /// interior points and collinear edges. Translation of the input is discarded.
    pub fn convex(points: &[Vec2]) -> Result<Self, Error> {
        if points.len() < 3 || points.iter().any(|p| !p.is_finite()) {
            return Err(Error::InvalidShape);
        }
        let mut points: Vec<_> = points.iter().map(|p| p.as_dvec2()).collect();
        points.sort_unstable_by(|a, b| {
            a.x.partial_cmp(&b.x)
                .unwrap()
                .then_with(|| a.y.partial_cmp(&b.y).unwrap())
        });
        points.dedup();
        let mut hull = Vec::<DVec2>::new();
        // Monotone chain. Build the two open halves independently.
        for _ in 0..2 {
            let start = hull.len();
            for &p in &points {
                while hull.len() >= start + 2 {
                    let a = hull[hull.len() - 2];
                    let b = hull[hull.len() - 1];
                    if (b - a).perp_dot(p - b) > 0.0 {
                        break;
                    }
                    hull.pop();
                }
                hull.push(p);
            }
            hull.pop();
            points.reverse();
        }
        if hull.len() < 3 {
            return Err(Error::InvalidShape);
        }

        // Integrate triangles about a nearby origin to avoid cancellation
        // when the caller supplies world-space points.
        let origin = hull[0];
        let mut twice_area = 0.0;
        let mut centroid = DVec2::ZERO;
        for i in 1..hull.len() - 1 {
            let a = hull[i] - origin;
            let b = hull[i + 1] - origin;
            let cross = a.perp_dot(b);
            twice_area += cross;
            centroid += (a + b) * cross;
        }
        centroid /= 3.0 * twice_area;
        for p in &mut hull {
            *p = (*p - origin) - centroid;
        }
        let mut inertia = 0.0;
        let vertices: Vec<_> = hull.iter().map(|p| p.as_vec2()).collect();
        let mut normals = Vec::with_capacity(hull.len());
        for (i, &a) in hull.iter().enumerate() {
            let j = (i + 1) % hull.len();
            let b = hull[j];
            inertia += a.perp_dot(b) * (a.dot(a) + a.dot(b) + b.dot(b));
            let edge = vertices[j] - vertices[i];
            let normal = -edge.perp().try_normalize().ok_or(Error::InvalidShape)?;
            // An extremely thin hull might collapse after converting to f32.
            let next = vertices[(j + 1) % hull.len()] - vertices[j];
            if edge.perp_dot(next) <= 0.0 {
                return Err(Error::InvalidShape);
            }
            normals.push(normal);
        }
        let shape = Self::Convex(Arc::new(Convex {
            vertices,
            normals,
            area: (0.5 * twice_area) as f32,
            unit_inertia: (inertia / (6.0 * twice_area)) as f32,
        }));
        shape.validate()?;
        Ok(shape)
    }

    pub fn validate(&self) -> Result<(), Error> {
        let valid = match self {
            Self::Circle { radius } => *radius > 0.0,
            Self::Box { half_extents } => half_extents.cmpgt(Vec2::ZERO).all(),
            Self::Convex(_) => true,
        };
        let area = self.area();
        let inertia = self.inertia(1.0);
        if valid && area.is_finite() && area > 0.0 && inertia.is_finite() && inertia > 0.0 {
            Ok(())
        } else {
            Err(Error::InvalidShape)
        }
    }

    pub fn area(&self) -> f32 {
        match self {
            Self::Circle { radius } => std::f32::consts::PI * radius * radius,
            Self::Box { half_extents: h } => 4.0 * h.x * h.y,
            Self::Convex(h) => h.area,
        }
    }

    /// Moment of inertia about the center of mass.
    pub fn inertia(&self, mass: f32) -> f32 {
        mass * match self {
            Self::Circle { radius } => 0.5 * radius * radius,
            Self::Box { half_extents } => half_extents.length_squared() / 3.0,
            Self::Convex(h) => h.unit_inertia,
        }
    }

    pub(crate) fn bounds(&self, center: Vec2, rot: Vec2) -> Aabb {
        let half = match self {
            Self::Circle { radius } => Vec2::splat(*radius),
            Self::Box { half_extents: h } => rot.abs() * h.x + rot.perp().abs() * h.y,
            Self::Convex(h) => {
                let mut bounds = Aabb::new(center, center);
                for &p in &h.vertices {
                    let world = center + rot.rotate(p);
                    bounds.min = bounds.min.min(world);
                    bounds.max = bounds.max.max(world);
                }
                return bounds;
            }
        };
        Aabb::new(center - half, center + half)
    }

    /// Append world faces to a shared buffer. A circle has no faces.
    pub(crate) fn append_faces(&self, center: Vec2, rot: Vec2, out: &mut Vec<Face>) {
        match self {
            Self::Circle { .. } => (),
            Self::Box { half_extents: h } => {
                let x = rot * h.x;
                let y = rot.perp() * h.y;
                for (offset, normal) in [
                    (-x - y, -rot.perp()),
                    (x - y, rot),
                    (x + y, rot.perp()),
                    (-x + y, -rot),
                ] {
                    out.push(Face {
                        vertex: center + offset,
                        normal,
                    });
                }
            }
            Self::Convex(h) => {
                for (&p, &n) in h.vertices.iter().zip(&h.normals) {
                    out.push(Face {
                        vertex: center + rot.rotate(p),
                        normal: rot.rotate(n),
                    });
                }
            }
        }
    }

    pub(crate) fn radius(&self) -> f32 {
        match self {
            Self::Circle { radius } => *radius,
            _ => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Face {
    pub vertex: Vec2,
    pub normal: Vec2,
}
