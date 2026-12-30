//! Render-independent geometry shared by the import, terrain and GPU crates.
//!
//! Coordinates are right-handed, Y up. Indices describe counterclockwise
//! triangles. RGBA8 images use top-left, row-major texel storage.
#![forbid(unsafe_code)]

mod primitives;
mod spatial;
pub use spatial::{Aabb, Bvh, Hit, Ray};

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};
use std::{error::Error, fmt};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
    pub color: Vec4,
    /// xyz gives the tangent, w the handedness of the bitangent.
    pub tangent: Vec4,
}

impl Vertex {
    pub const fn new(position: Vec3, normal: Vec3, uv: Vec2) -> Self {
        Self {
            position,
            normal,
            uv,
            color: Vec4::ONE,
            tangent: Vec4::new(1., 0., 0., 1.),
        }
    }

    pub fn is_finite(&self) -> bool {
        self.position.is_finite()
            && self.uv.is_finite()
            && self.color.is_finite()
            && self.normal.is_finite()
            && self.tangent.is_finite()
    }
}

impl Default for Vertex {
    fn default() -> Self {
        Self::new(Vec3::ZERO, Vec3::Y, Vec2::ZERO)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometryError {
    InvalidImageSize,
    IncompleteTriangle,
    NonFiniteVertex(usize),
    InvalidIndex(u32),
    TooManyVertices,
    InvalidTransform,
}

impl fmt::Display for GeometryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidImageSize => {
                f.write_str("expected nonempty RGBA8 image with four bytes per texel")
            }
            Self::IncompleteTriangle => {
                f.write_str("triangle index count must be divisible by three")
            }
            Self::NonFiniteVertex(v) => write!(f, "vertex {v} has non-finite attributes"),
            Self::InvalidIndex(i) => write!(f, "triangle references missing vertex {i}"),
            Self::TooManyVertices => f.write_str("mesh exceeds the 32-bit index space"),
            Self::InvalidTransform => f.write_str("expected a finite, invertible affine transform"),
        }
    }
}
impl Error for GeometryError {}

impl Mesh {
    pub fn new(vertices: Vec<Vertex>, indices: Vec<u32>) -> Self {
        Self { vertices, indices }
    }
    pub fn validate(&self) -> Result<(), GeometryError> {
        if !self.indices.len().is_multiple_of(3) {
            return Err(GeometryError::IncompleteTriangle);
        }
        if self.vertices.len() > u32::MAX as usize {
            return Err(GeometryError::TooManyVertices);
        }
        if let Some(i) = self.vertices.iter().position(|v| !v.is_finite()) {
            return Err(GeometryError::NonFiniteVertex(i));
        }
        if let Some(&i) = self
            .indices
            .iter()
            .find(|&&i| i as usize >= self.vertices.len())
        {
            return Err(GeometryError::InvalidIndex(i));
        }
        Ok(())
    }

    pub fn bounds(&self) -> Option<Aabb> {
        Aabb::from_points(self.vertices.iter().map(|v| v.position))
    }

    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    /// Append a transformed mesh, changing the winding for mirrored transforms.
    /// An error leaves the original allocations and contents untouched.
    pub fn append(&mut self, mesh: &Mesh, transform: Mat4) -> Result<(), GeometryError> {
        mesh.validate()?;
        let end = self
            .vertices
            .len()
            .checked_add(mesh.vertices.len())
            .ok_or(GeometryError::TooManyVertices)?;
        if end > u32::MAX as usize {
            return Err(GeometryError::TooManyVertices);
        }
        let linear = Mat3::from_mat4(transform);
        let det = linear.determinant();
        if !transform.is_finite() || det == 0. || !det.is_finite() || transform.row(3) != Vec4::W {
            return Err(GeometryError::InvalidTransform);
        }
        let normals = linear.inverse().transpose();
        if !normals.is_finite() {
            return Err(GeometryError::InvalidTransform);
        }
        let offset = self.vertices.len() as u32;
        let mut data = Vec::with_capacity(mesh.vertices.len());
        for v in &mesh.vertices {
            let position = transform.transform_point3(v.position);
            let normal = (normals * v.normal).normalize_or_zero();
            let tangent = (linear * v.tangent.truncate())
                .normalize_or_zero()
                .extend(v.tangent.w * det.signum());
            if !position.is_finite() {
                return Err(GeometryError::InvalidTransform);
            }
            data.push(Vertex {
                position,
                normal,
                tangent,
                ..*v
            });
        }
        self.vertices.extend(data);
        self.indices.reserve(mesh.indices.len());
        for tri in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [tri[0] + offset, tri[1] + offset, tri[2] + offset];
            self.indices
                .extend(if det < 0. { [a, c, b] } else { [a, b, c] });
        }
        Ok(())
    }

    pub fn transformed(&self, transform: Mat4) -> Result<Mesh, GeometryError> {
        let mut mesh = Self::default();
        mesh.append(self, transform)?;
        Ok(mesh)
    }

    /// Area-weighted normals. Split the vertices first to keep sharp edges.
    pub fn recalculate_normals(&mut self) -> Result<(), GeometryError> {
        self.validate()?;
        for v in &mut self.vertices {
            v.normal = Vec3::ZERO;
        }
        for t in self.indices.chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| self.vertices[i as usize].position);
            let normal = (b - a).cross(c - a);
            for &i in t {
                self.vertices[i as usize].normal += normal;
            }
        }
        for v in &mut self.vertices {
            v.normal = v.normal.normalize_or(Vec3::Y);
        }
        Ok(())
    }

    pub fn flat_shaded(&self) -> Result<Mesh, GeometryError> {
        self.validate()?;
        let len = u32::try_from(self.indices.len()).map_err(|_| GeometryError::TooManyVertices)?;
        let mut out = Mesh::new(
            self.indices
                .iter()
                .map(|&i| self.vertices[i as usize])
                .collect(),
            (0..len).collect(),
        );
        out.recalculate_normals()?;
        out.recalculate_tangents()?;
        Ok(out)
    }

    /// Accumulate tangents across shared vertices. Collapsed UV triangles
    /// contribute no tangent. A deterministic basis covers isolated vertices.
    pub fn recalculate_tangents(&mut self) -> Result<(), GeometryError> {
        self.validate()?;
        let mut basis = vec![(Vec3::ZERO, Vec3::ZERO); self.vertices.len()];
        for t in self.indices.chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| self.vertices[i as usize]);
            let (p, q) = (b.position - a.position, c.position - a.position);
            let (s, d) = (b.uv - a.uv, c.uv - a.uv);
            let det = s.perp_dot(d);
            if det.abs() < 1e-12 {
                continue;
            }
            let u = (p * d.y - q * s.y) / det;
            let v = (q * s.x - p * d.x) / det;
            for &i in t {
                let pair = &mut basis[i as usize];
                pair.0 += u;
                pair.1 += v;
            }
        }
        for (v, (u, b)) in self.vertices.iter_mut().zip(basis) {
            let n = v.normal.normalize_or(Vec3::Y);
            let t = (u - n * n.dot(u)).normalize_or(n.any_orthonormal_vector());
            v.tangent = t.extend(if n.cross(t).dot(b) < 0. { -1. } else { 1. });
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    fn byte_count(width: u32, height: u32) -> Option<usize> {
        let n = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        (n > 0 && n <= isize::MAX as usize).then_some(n)
    }
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, GeometryError> {
        let image = Self {
            width,
            height,
            rgba,
        };
        image.validate()?;
        Ok(image)
    }
    pub fn validate(&self) -> Result<(), GeometryError> {
        if Self::byte_count(self.width, self.height) != Some(self.rgba.len()) {
            Err(GeometryError::InvalidImageSize)
        } else {
            Ok(())
        }
    }
    pub fn from_fn(
        width: u32,
        height: u32,
        mut pixel: impl FnMut(u32, u32) -> [u8; 4],
    ) -> Result<Self, GeometryError> {
        let bytes = Self::byte_count(width, height).ok_or(GeometryError::InvalidImageSize)?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(bytes)
            .map_err(|_| GeometryError::InvalidImageSize)?;
        for y in 0..height {
            for x in 0..width {
                rgba.extend(pixel(x, y));
            }
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height || self.validate().is_err() {
            return None;
        }
        let i = (x as usize + y as usize * self.width as usize) * 4;
        self.rgba.get(i..i + 4)?.try_into().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn images_have_checked_addressing() {
        let image = Image::from_fn(3, 5, |x, y| [x as u8, y as u8, 0, 255]).unwrap();
        assert_eq!(image.pixel(2, 4), Some([2, 4, 0, 255]));
        assert_eq!(image.pixel(3, 0), None);
        assert!(Image::new(u32::MAX, u32::MAX, vec![]).is_err());
        assert!(Image::new(0, 1, vec![]).is_err());
    }
    #[test]
    fn transform_and_combine() {
        let mut a = Mesh::cube(1.);
        let b = a.clone();
        let x = Mat4::from_scale(Vec3::new(-1., 2., 3.));
        a.append(&b, x).unwrap();
        assert_eq!(a.triangles(), 24);
        assert_eq!(a.bounds().unwrap().max, Vec3::new(0.5, 1., 1.5));
        for t in a.indices.chunks_exact(3) {
            let [u, v, w] = [t[0], t[1], t[2]].map(|i| a.vertices[i as usize]);
            assert!(
                (v.position - u.position)
                    .cross(w.position - u.position)
                    .dot(u.normal)
                    > 0.
            );
        }
        let copy = a.clone();
        assert!(a.append(&b, Mat4::ZERO).is_err());
        assert_eq!(copy, a);
    }
    #[test]
    fn bad_indices_are_errors() {
        let mut mesh = Mesh::new(vec![], vec![3, 2, 1]);
        assert_eq!(
            mesh.recalculate_tangents(),
            Err(GeometryError::InvalidIndex(3))
        );
        mesh.indices.pop();
        assert_eq!(mesh.validate(), Err(GeometryError::IncompleteTriangle));
    }
}
