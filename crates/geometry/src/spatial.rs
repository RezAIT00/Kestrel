use super::{GeometryError, Mesh};
use glam::{Mat4, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub fn from_points(points: impl IntoIterator<Item = Vec3>) -> Option<Self> {
        let mut it = points.into_iter();
        let first = it.next()?;
        if !first.is_finite() {
            return None;
        }
        let mut bounds = Self {
            min: first,
            max: first,
        };
        for p in it {
            if !p.is_finite() {
                return None;
            }
            bounds.min = bounds.min.min(p);
            bounds.max = bounds.max.max(p);
        }
        Some(bounds)
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    pub fn center(self) -> Vec3 {
        self.min * 0.5 + self.max * 0.5
    }
    pub fn size(self) -> Vec3 {
        self.max - self.min
    }
    pub fn contains(self, p: Vec3) -> bool {
        p.cmpge(self.min).all() && p.cmple(self.max).all()
    }
    pub fn intersects(self, rhs: Self) -> bool {
        self.min.cmple(rhs.max).all() && rhs.min.cmple(self.max).all()
    }

    pub fn transformed(self, model: Mat4) -> Self {
        let c = model.transform_point3(self.center());
        let e = self.size() * 0.5;
        let h = model.x_axis.truncate().abs() * e.x
            + model.y_axis.truncate().abs() * e.y
            + model.z_axis.truncate().abs() * e.z;
        Self {
            min: c - h,
            max: c + h,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

impl Ray {
    /// A normalized ray. Rejects directions that cannot be normalized.
    pub fn new(origin: Vec3, direction: Vec3) -> Option<Self> {
        if !origin.is_finite() {
            return None;
        }
        Some(Self {
            origin,
            direction: direction.try_normalize()?,
        })
    }
    pub fn at(self, t: f32) -> Vec3 {
        self.origin + self.direction * t
    }
    /// Preserves the ray parameter. This lets a ray transformed with the
    /// inverse model matrix report distances in the original world space.
    pub fn transformed(self, matrix: Mat4) -> Self {
        Self {
            origin: matrix.transform_point3(self.origin),
            direction: matrix.transform_vector3(self.direction),
        }
    }
    /// Inclusive slab intersection, including rays parallel to a box face.
    pub fn hit_box(self, b: Aabb, max_distance: f32) -> Option<(f32, f32)> {
        if !self.origin.is_finite()
            || !self.direction.is_finite()
            || self.direction == Vec3::ZERO
            || max_distance < 0.
            || max_distance.is_nan()
            || !b.min.cmple(b.max).all()
        {
            return None;
        }
        let mut near = 0f32;
        let mut far = max_distance;
        for i in 0..3 {
            let d = self.direction[i];
            let p = self.origin[i];
            if d == 0. {
                if p < b.min[i] || p > b.max[i] {
                    return None;
                }
            } else {
                let a = (b.min[i] - p) / d;
                let c = (b.max[i] - p) / d;
                near = near.max(a.min(c));
                far = far.min(a.max(c));
                if near > far {
                    return None;
                }
            }
        }
        Some((near, far))
    }
    /// Two-sided triangle intersection with barycentric weights in ABC order.
    pub fn hit_triangle(self, [a, b, c]: [Vec3; 3]) -> Option<(f32, Vec3)> {
        let e1 = b - a;
        let e2 = c - a;
        let p = self.direction.cross(e2);
        let det = e1.dot(p);
        if det == 0. || !det.is_finite() {
            return None;
        }
        let s = self.origin - a;
        let u = s.dot(p) / det;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = s.cross(e1);
        let v = self.direction.dot(q) / det;
        if v < 0. || u + v > 1. || !v.is_finite() {
            return None;
        }
        let t = e2.dot(q) / det;
        (t >= 0. && t.is_finite()).then_some((t, Vec3::new(1. - u - v, u, v)))
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub distance: f32,
    pub triangle: u32,
    pub barycentric: Vec3,
}

#[derive(Clone, Copy, Debug)]
struct Triangle {
    p: [Vec3; 3],
    index: u32,
}
impl Triangle {
    fn center(self) -> Vec3 {
        self.p[0] / 3. + self.p[1] / 3. + self.p[2] / 3.
    }
    fn bounds(self) -> Aabb {
        Aabb {
            min: self.p[0].min(self.p[1]).min(self.p[2]),
            max: self.p[0].max(self.p[1]).max(self.p[2]),
        }
    }
}
#[derive(Clone, Copy, Debug)]
enum Kind {
    Leaf(usize, usize),
    Branch(usize, usize),
}
#[derive(Clone, Copy, Debug)]
struct Node {
    bounds: Aabb,
    kind: Kind,
}
/// Median-split bounding volume hierarchy over an immutable copy of mesh
/// positions. Original triangle numbers survive sorting. Traversal allocates
/// nothing, and tree depth is logarithmic even with identical centroids.
#[derive(Clone, Debug, Default)]
pub struct Bvh {
    nodes: Vec<Node>,
    triangles: Vec<Triangle>,
}

impl Bvh {
    pub fn build(mesh: &Mesh) -> Result<Self, GeometryError> {
        mesh.validate()?;
        if mesh.triangles() > u32::MAX as usize {
            return Err(GeometryError::TooManyVertices);
        }
        let triangles = mesh
            .indices
            .chunks_exact(3)
            .enumerate()
            .map(|(i, t)| Triangle {
                p: [t[0], t[1], t[2]].map(|v| mesh.vertices[v as usize].position),
                index: i as u32,
            })
            .collect::<Vec<_>>();
        let mut bvh = Self {
            nodes: Vec::with_capacity(triangles.len() / 2 + 1),
            triangles,
        };
        if !bvh.triangles.is_empty() {
            bvh.split(0, bvh.triangles.len());
        }
        Ok(bvh)
    }
    fn split(&mut self, start: usize, end: usize) -> usize {
        let triangles = &mut self.triangles[start..end];
        let bounds = triangles
            .iter()
            .map(|t| t.bounds())
            .reduce(Aabb::union)
            .unwrap();
        let node = self.nodes.len();
        self.nodes.push(Node {
            bounds,
            kind: Kind::Leaf(start, end),
        });
        if triangles.len() > 6 {
            let s = bounds.size();
            let axis = if s.x >= s.y && s.x >= s.z {
                0
            } else if s.y >= s.z {
                1
            } else {
                2
            };
            let mid = triangles.len() / 2;
            triangles.select_nth_unstable_by(mid, |a, b| {
                a.center()[axis]
                    .total_cmp(&b.center()[axis])
                    .then(a.index.cmp(&b.index))
            });
            let left = self.split(start, start + mid);
            let right = self.split(start + mid, end);
            self.nodes[node].kind = Kind::Branch(left, right);
        }
        node
    }
    pub fn bounds(&self) -> Option<Aabb> {
        self.nodes.first().map(|n| n.bounds)
    }
    pub fn cast(&self, ray: Ray, max_distance: f32) -> Option<Hit> {
        ray.hit_box(self.bounds()?, max_distance)?;
        let mut best = None;
        self.visit(0, ray, &mut best, max_distance);
        best
    }
    fn visit(&self, node: usize, ray: Ray, best: &mut Option<Hit>, limit: f32) {
        let mut max = best.map_or(limit, |h| h.distance);
        match self.nodes[node].kind {
            Kind::Leaf(start, end) => {
                for tri in &self.triangles[start..end] {
                    if let Some((distance, barycentric)) = ray.hit_triangle(tri.p)
                        && distance <= max
                        && (distance < max || best.is_none_or(|h| tri.index < h.triangle))
                    {
                        *best = Some(Hit {
                            distance,
                            barycentric,
                            triangle: tri.index,
                        });
                        max = distance;
                    }
                }
            }
            Kind::Branch(a, b) => {
                let near = |i: usize| ray.hit_box(self.nodes[i].bounds, max).map(|t| t.0);
                match (near(a), near(b)) {
                    (Some(x), Some(y)) => {
                        let (first, other, d) = if x < y { (a, b, y) } else { (b, a, x) };
                        self.visit(first, ray, best, max);
                        if best.is_none_or(|h| h.distance >= d) {
                            self.visit(other, ray, best, max);
                        }
                    }
                    (Some(_), None) => self.visit(a, ray, best, max),
                    (None, Some(_)) => self.visit(b, ray, best, max),
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ray_parallel_to_face_and_inside() {
        let b = Aabb {
            min: -Vec3::ONE,
            max: Vec3::ONE,
        };
        assert_eq!(
            Ray::new(Vec3::X, Vec3::Y).unwrap().hit_box(b, 10.),
            Some((0., 1.))
        );
        assert!(
            Ray::new(Vec3::X * 1.1, Vec3::Y)
                .unwrap()
                .hit_box(b, 10.)
                .is_none()
        );
        assert!(Ray::new(Vec3::X, Vec3::ZERO).is_none());
        assert!(
            Bvh::default()
                .cast(Ray::new(Vec3::ZERO, Vec3::Z).unwrap(), 10.)
                .is_none()
        );
    }
    #[test]
    fn non_uniform_scale_preserves_pick_distance() {
        let bvh = Bvh::build(&Mesh::cube(2.)).unwrap();
        let model = Mat4::from_scale(Vec3::new(2., 1., 3.));
        let ray = Ray::new(Vec3::Z * 5., -Vec3::Z)
            .unwrap()
            .transformed(model.inverse());
        let h = bvh.cast(ray, 2.01).unwrap();
        assert!((h.distance - 2.).abs() < 1e-5);
        assert!((h.barycentric.element_sum() - 1.).abs() < 1e-5);
        assert!(bvh.cast(ray, 1.99).is_none());
    }
    #[test]
    fn nearest_matches_brute_force() {
        let mesh = Mesh::torus(2., 0.6, 28, 14);
        let bvh = Bvh::build(&mesh).unwrap();
        for i in 0..120 {
            let angle = i as f32 * 0.4;
            let origin = Vec3::new(3. * angle.cos(), 4., 3. * angle.sin());
            let ray = Ray::new(origin, Vec3::new(i as f32 * 0.05 - 3., 0., 0.) - origin).unwrap();
            let answer = bvh
                .triangles
                .iter()
                .filter_map(|t| ray.hit_triangle(t.p).map(|h| h.0))
                .min_by(f32::total_cmp);
            assert_eq!(bvh.cast(ray, 100.).map(|h| h.distance), answer);
        }
    }
}
