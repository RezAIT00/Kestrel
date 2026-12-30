//! A minimal 3D game with a 2D overlay. Run with cargo run --example orbit.
use kestrel::prelude::*;

#[derive(Default)]
struct Orbit {
    mesh: Option<MeshId>,
}

impl Game for Orbit {
    fn update(&mut self, e: &mut Engine, _: Frame) {
        if e.input.pressed(Key::Escape) {
            e.quit();
        }
        if e.input.pressed(Key::Space) {
            e.clock.pause(!e.clock.paused());
        }
    }
    fn draw(&mut self, e: &mut Engine, g: &mut Graphics) {
        let id = *self
            .mesh
            .get_or_insert_with(|| g.upload_mesh(&Mesh::torus(1., 0.34, 64, 16)).unwrap());
        let t = e.clock.elapsed() as f32;
        let model = Mat4::from_rotation_x(0.6) * Mat4::from_rotation_z(t);
        g.scene
            .draw(id, model, Material::color(vec4(0.35, 0.94, 0.74, 1.)));
        g.canvas
            .text("SPACE  PAUSE    ESC  QUIT", vec2(24., 24.), 2., Vec4::ONE);
    }
}
fn main() {
    run(Config::new("Kestrel | Orbit", 960, 540), Orbit::default());
}
