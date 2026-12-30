use super::{Mesh, Vertex};
use glam::{Vec2, Vec3, Vec4};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

fn extent(n: f32) -> f32 {
    if n.is_finite() {
        n.abs().clamp(1e-5, 1e12)
    } else {
        1.
    }
}

// A ring around +Y. Normal is radial * nx + upwards * ny.
#[derive(Clone, Copy)]
struct Ring {
    r: f32,
    y: f32,
    nx: f32,
    ny: f32,
    v: f32,
}

impl Mesh {
    fn face(&mut self, c: Vec3, dx: Vec3, dy: Vec3, n: Vec3) {
        let base = self.vertices.len() as u32;
        for (p, uv) in [
            (c - dx - dy, Vec2::ZERO),
            (c + dx - dy, Vec2::X),
            (c + dx + dy, Vec2::ONE),
            (c - dx + dy, Vec2::Y),
        ] {
            let mut v = Vertex::new(p, n, uv);
            v.tangent = dx.normalize().extend(1.);
            self.vertices.push(v);
        }
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// A horizontal XZ quad with the +Y normal.
    pub fn plane(size: Vec2) -> Self {
        let mut mesh = Self::default();
        mesh.face(
            Vec3::ZERO,
            Vec3::X * extent(size.x) * 0.5,
            -Vec3::Z * extent(size.y) * 0.5,
            Vec3::Y,
        );
        mesh
    }

    /// A vertical XY quad facing +Z.
    pub fn quad(size: Vec2) -> Self {
        let mut mesh = Self::default();
        mesh.face(
            Vec3::ZERO,
            Vec3::X * extent(size.x) * 0.5,
            Vec3::Y * extent(size.y) * 0.5,
            Vec3::Z,
        );
        mesh
    }

    pub fn cube(size: f32) -> Self {
        Self::cuboid(Vec3::splat(size))
    }

    pub fn cuboid(size: Vec3) -> Self {
        let mut mesh = Self::default();
        let h = Vec3::from_array(size.to_array().map(extent)) * 0.5;
        for (n, dx, dy) in [
            (Vec3::Z, Vec3::X, Vec3::Y),
            (-Vec3::Z, -Vec3::X, Vec3::Y),
            (Vec3::X, -Vec3::Z, Vec3::Y),
            (-Vec3::X, Vec3::Z, Vec3::Y),
            (Vec3::Y, Vec3::X, -Vec3::Z),
            (-Vec3::Y, Vec3::X, Vec3::Z),
        ] {
            mesh.face(n * h, dx * h, dy * h, n);
        }
        mesh
    }
    fn revolved(rings: impl IntoIterator<Item = Ring>, segments: u32) -> Self {
        let mut mesh = Mesh::default();
        let mut previous_radius = 0.;
        for (j, ring) in rings.into_iter().enumerate() {
            let base = mesh.vertices.len() as u32;
            for i in 0..=segments {
                let u = i as f32 / segments as f32;
                let (s, c) = if i == segments {
                    (0., 1.)
                } else {
                    (u * TAU).sin_cos()
                };
                let mut vertex = Vertex::new(
                    Vec3::new(c * ring.r, ring.y, s * ring.r),
                    Vec3::new(c * ring.nx, ring.ny, s * ring.nx),
                    Vec2::new(u, ring.v),
                );
                vertex.tangent = Vec4::new(-s, 0., c, 1.);
                mesh.vertices.push(vertex);
                if j != 0 && i < segments {
                    let b = base + i;
                    let a = b - segments - 1;
                    if previous_radius > 0. {
                        mesh.indices.extend([a, a + 1, b]);
                    }
                    if ring.r > 0. {
                        mesh.indices.extend([b, a + 1, b + 1]);
                    }
                }
            }
            previous_radius = ring.r;
        }
        mesh
    }

    /// UV sphere with an explicit seam for texture wrapping. A zero-radius
    /// cylinder between the hemispheres is omitted.
    pub fn uv_sphere(radius: f32, segments: u32, stacks: u32) -> Self {
        let r = extent(radius);
        let stacks = stacks.clamp(2, 512);
        let rings = (0..=stacks).map(|j| {
            let v = j as f32 / stacks as f32;
            let (ny, nx) = (FRAC_PI_2 - v * PI).sin_cos();
            let nx = if j == 0 || j == stacks { 0. } else { nx };
            Ring {
                r: r * nx,
                y: r * ny,
                nx,
                ny,
                v,
            }
        });
        Self::revolved(rings, segments.clamp(3, 1024))
    }

    pub fn capsule(radius: f32, straight_height: f32, segments: u32, cap_stacks: u32) -> Self {
        let r = extent(radius);
        if straight_height == 0. {
            return Self::uv_sphere(r, segments, cap_stacks.saturating_mul(2));
        }
        let h = extent(straight_height) * 0.5;
        let n = cap_stacks.clamp(1, 256);
        let rings = (0..=n * 2 + 1).map(|j| {
            let bottom = j > n;
            let f = (if bottom { j - 1 } else { j }) as f32 / n as f32;
            let (ny, nx) = ((1. - f) * FRAC_PI_2).sin_cos();
            let nx = if j == 0 || j == 2 * n + 1 { 0. } else { nx };
            let y = r * ny + if bottom { -h } else { h };
            Ring {
                r: r * nx,
                y,
                nx,
                ny,
                v: (h + r - y) / (2. * (h + r)),
            }
        });
        Self::revolved(rings, segments.clamp(3, 1024))
    }

    pub fn torus(major: f32, minor: f32, segments: u32, sides: u32) -> Self {
        let a = extent(major);
        let b = extent(minor).min(a * 0.999);
        let sides = sides.clamp(3, 512);
        let rings = (0..=sides).map(|j| {
            let v = j as f32 / sides as f32;
            let (ny, nx) = if j == sides {
                (0., 1.)
            } else {
                (-v * TAU).sin_cos()
            };
            Ring {
                r: a + b * nx,
                y: b * ny,
                nx,
                ny,
                v,
            }
        });
        Self::revolved(rings, segments.clamp(3, 1024))
    }

    pub fn cone(radius: f32, height: f32, segments: u32) -> Self {
        Self::frustum(0., radius, height, segments)
    }
    pub fn cylinder(radius: f32, height: f32, segments: u32) -> Self {
        Self::frustum(radius, radius, height, segments)
    }

    pub fn frustum(top: f32, bottom: f32, height: f32, segments: u32) -> Self {
        let h = extent(height);
        let a = if top == 0. { 0. } else { extent(top) };
        let b = if bottom == 0. && a != 0. {
            0.
        } else {
            extent(bottom)
        };
        let n = Vec2::new(h, b - a).normalize();
        let segments = segments.clamp(3, 1024);
        let mut mesh = Self::revolved(
            [
                Ring {
                    r: a,
                    y: h * 0.5,
                    nx: n.x,
                    ny: n.y,
                    v: 0.,
                },
                Ring {
                    r: b,
                    y: -h * 0.5,
                    nx: n.x,
                    ny: n.y,
                    v: 1.,
                },
            ],
            segments,
        );
        for (r, sign) in [(a, 1.), (b, -1.)] {
            if r == 0. {
                continue;
            }
            let c = mesh.vertices.len() as u32;
            let y = h * 0.5 * sign;
            let normal = Vec3::Y * sign;
            mesh.vertices
                .push(Vertex::new(Vec3::Y * y, normal, Vec2::splat(0.5)));
            for i in 0..segments {
                let (z, x) = (TAU * (i as f32 / segments as f32)).sin_cos();
                let uv = Vec2::new(x, -z * sign) * 0.5 + Vec2::splat(0.5);
                mesh.vertices
                    .push(Vertex::new(Vec3::new(x * r, y, z * r), normal, uv));
                let p = c + 1 + i;
                let q = c + 1 + (i + 1) % segments;
                mesh.indices
                    .extend(if sign > 0. { [c, q, p] } else { [c, p, q] });
            }
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_primitive_has_consistent_winding() {
        for mesh in [
            Mesh::cube(2.),
            Mesh::quad(Vec2::ONE),
            Mesh::plane(Vec2::ONE),
            Mesh::uv_sphere(2., 24, 15),
            Mesh::capsule(1., 2., 16, 6),
            Mesh::torus(2., 0.5, 32, 16),
            Mesh::frustum(1., 0., 1., 8),
            Mesh::cone(1., 2., 8),
            Mesh::cylinder(1., 1., 8),
        ] {
            mesh.validate().unwrap();
            for tri in mesh.indices.chunks_exact(3) {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| mesh.vertices[i as usize]);
                let n = (b.position - a.position).cross(c.position - a.position);
                assert!(
                    n.dot(a.normal + b.normal + c.normal) > 0.,
                    "bad winding {a:?} {b:?} {c:?}"
                );
                assert!(a.tangent.truncate().dot(a.normal).abs() < 1e-5);
            }
        }
    }
    #[test]
    fn sphere_indices_skip_collapsed_poles() {
        let mesh = Mesh::uv_sphere(1., 24, 12);
        assert_eq!(mesh.triangles(), 24 * 11 * 2);
        let flat = mesh.flat_shaded().unwrap();
        assert_eq!(flat.vertices.len(), flat.indices.len());
        flat.validate().unwrap();
    }
}
