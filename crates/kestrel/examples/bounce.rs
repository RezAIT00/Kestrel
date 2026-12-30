//! Tiny 2D template. No scene serialization, asset loader or 3D code required.
use kestrel::prelude::*;

struct Bounce {
    center: Vec2,
    velocity: Vec2,
}
impl Game for Bounce {
    fn fixed_update(&mut self, e: &mut Engine, step: Step) {
        self.center += step.dt * self.velocity;
        for i in 0..2 {
            let r = 22_f32.min(e.size[i] / 2.);
            if self.center[i] < r || self.center[i] > e.size[i] - r {
                self.center[i] = self.center[i].clamp(r, e.size[i] - r);
                self.velocity[i] = -self.velocity[i];
            }
        }
    }
    fn update(&mut self, e: &mut Engine, _: Frame) {
        if e.input.pressed(Key::Escape) {
            e.quit();
        }
        if e.input.pressed(MouseButton::Left) {
            self.center = e.input.mouse_position();
        }
    }
    fn draw(&mut self, e: &mut Engine, g: &mut Graphics) {
        g.canvas.gradient_rect(
            Rect::new(0., 0., e.size.x, e.size.y),
            vec4(0.06, 0.09, 0.15, 1.),
            vec4(0.1, 0.23, 0.27, 1.),
        );
        g.canvas.circle(self.center, 22., vec4(0.53, 1., 0.76, 1.));
        g.canvas
            .text("CLICK TO MOVE", vec2(24., 24.), 2., Vec4::ONE);
    }
}
fn main() {
    run(
        Config::new("Kestrel | Bounce", 960, 540),
        Bounce {
            center: vec2(180., 100.),
            velocity: vec2(305., 185.),
        },
    );
}
