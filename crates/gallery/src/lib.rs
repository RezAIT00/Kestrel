//! Original, procedurally modelled sample assets. Static meshes are intended
//! for one-time upload, shared by every instance of the same shape.
#![forbid(unsafe_code)]
mod buildings;
mod coast;
mod mountains;
mod props;
mod sprites;
mod tiles;
mod vault;
use kestrel::math::{Quat as Q, vec3 as v};
use kestrel::prelude::*;
use kestrel::project::{Color, Shape};
pub use mountains::mountains;
pub use sprites::{backdrop, sprite};
use std::f32::consts::{FRAC_PI_2 as HALF_PI, PI, TAU};
pub use tiles::tile_atlas;

const I: Q = Q::IDENTITY;
const Y: Vec3 = Vec3::Y;
const X: Vec3 = Vec3::X;
const Z: Vec3 = Vec3::Z;
const WHITE: u32 = 0xfff3d8;
const INK: u32 = 0x223549;
const NAVY: u32 = 0x234662;
const RED: u32 = 0xd64030;
const GOLD: u32 = 0xffbc44;
const WOOD: u32 = 0x9d5432;

pub fn mesh(shape: Shape) -> Mesh {
    let mut b = Builder::default();
    match shape {
        Shape::Cube => return Mesh::cube(1.),
        Shape::Plane => return Mesh::plane(Vec2::ONE),
        Shape::Sphere => return Mesh::uv_sphere(0.5, 32, 16),
        Shape::Cylinder => return Mesh::cylinder(0.5, 1., 24),
        Shape::Cone => return Mesh::cone(0.5, 1., 24),
        Shape::Torus => return Mesh::torus(0.36, 0.14, 40, 12),
        Shape::Capsule => return Mesh::capsule(0.5, 0.5, 24, 8),
        Shape::Lighthouse => buildings::beacon(&mut b),
        Shape::Cabin => buildings::cabin(&mut b),
        Shape::Windmill => buildings::mill(&mut b),
        Shape::Island => coast::island(&mut b),
        Shape::Sea => coast::sea(&mut b),
        Shape::Meadow | Shape::Archipelago => return coast::terrain(shape),
        Shape::Iris => vault::iris(&mut b),
        Shape::Halo => return Mesh::torus(1., 0.022, 64, 8),
        Shape::Pylon => vault::pylon(&mut b),
        Shape::Conduit => vault::conduit(&mut b),
        Shape::Cell => vault::cell(&mut b),
        Shape::Cradle => vault::cradle(&mut b),
        Shape::Chevrons => vault::chevrons(&mut b),
        other => props::prop(&mut b, other),
    }
    b.mesh
}

#[derive(Default)]
struct Builder {
    mesh: Mesh,
}
impl Builder {
    fn add(&mut self, source: Mesh, p: Vec3, q: Q, s: Vec3, color: u32) {
        let first = self.mesh.vertices.len();
        self.mesh
            .append(&source, Mat4::from_scale_rotation_translation(s, q, p))
            .unwrap();
        let tint = Color::rgb(color).rgba(1.);
        for vert in &mut self.mesh.vertices[first..] {
            vert.color *= tint;
        }
    }
    fn brick(&mut self, center: Vec3, size: Vec3, color: u32) {
        self.box_rot(center, size, I, color);
    }
    fn box_rot(&mut self, center: Vec3, size: Vec3, rot: Q, color: u32) {
        self.add(Mesh::cube(1.), center, rot, size, color);
    }
    fn beam(&mut self, a: Vec3, b: Vec3, r: f32, color: u32) {
        let d = b - a;
        self.box_rot(
            (a + b) * 0.5,
            v(r, d.length(), r),
            Q::from_rotation_arc(Y, d.normalize()),
            color,
        );
    }
    fn pole(&mut self, a: Vec3, b: Vec3, r: f32, color: u32) {
        let d = b - a;
        self.add(
            Mesh::cylinder(r, d.length(), 8),
            (a + b) * 0.5,
            Q::from_rotation_arc(Y, d.normalize()),
            Vec3::ONE,
            color,
        );
    }
    fn drum(&mut self, p: Vec3, r: f32, h: f32, color: u32) {
        self.add(Mesh::cylinder(r, h, 24), p, I, Vec3::ONE, color);
    }
    fn taper(&mut self, y: f32, h: f32, lower: f32, upper: f32, color: u32) {
        self.add(
            Mesh::frustum(upper, lower, h, 24),
            Y * (y + 0.5 * h),
            I,
            Vec3::ONE,
            color,
        );
    }
    fn ring(&mut self, p: Vec3, r: f32, width: f32, angle: Q, color: u32) {
        self.add(Mesh::torus(r, width, 24, 6), p, angle, Vec3::ONE, color);
    }
    fn pebble(&mut self, p: Vec3, radii: Vec3, rot: Q, color: u32) {
        self.add(
            Mesh::uv_sphere(1., 8, 5).flat_shaded().unwrap(),
            p,
            rot,
            radii,
            color,
        );
    }
    fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, color: u32) {
        let normal = (b - a).cross(c - a).normalize_or_zero();
        if normal == Vec3::ZERO {
            return;
        }
        let first = self.mesh.vertices.len() as u32;
        for (position, uv) in [(a, Vec2::ZERO), (b, Vec2::X), (c, Vec2::Y)] {
            let mut v = Vertex::new(position, normal, uv);
            v.color = Color::rgb(color).rgba(1.);
            self.mesh.vertices.push(v);
        }
        self.mesh.indices.extend([first, first + 1, first + 2]);
    }
    fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, color: u32) {
        self.tri(a, b, c, color);
        self.tri(a, c, d, color);
    }
    fn cloth(&mut self, a: Vec3, b: Vec3, c: Vec3, color: u32) {
        self.tri(a, b, c, color);
        self.tri(a, c, b, color);
    }
    fn flag(&mut self, p: Vec3, w: f32, color: u32) {
        let a = p + v(w * 0.54, -w * 0.03, w * 0.13);
        let h = Y * w * 0.44;
        self.cloth(p, p - h, a, color);
        self.cloth(p - h, a, a - h, color);
        self.cloth(a, a - h, p + v(w, -w * 0.28, -w * 0.09), color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_palette_item_builds_a_valid_mesh() {
        let shapes = kestrel::project::describe();
        for name in shapes["shapes"].as_array().unwrap() {
            let shape: Shape = serde_json::from_value(name.clone()).unwrap();
            let m = mesh(shape);
            m.validate().unwrap();
            assert!(!m.indices.is_empty(), "{name}");
            assert!(m.bounds().unwrap().size().length_squared() > 0.);
        }
    }
}
