use crate::{Direction, Range, Shape};
use glam::{Vec2, Vec3};
use std::f32::consts::TAU;

// SplitMix64, including the all-zero seed. Take the upper 24 bits for exact
// f32 fractions in [0, 1). Never use system randomness or a global stream.
pub(crate) struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 32) as u32
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 * (1.0 / 16777216.0)
    }

    pub fn sample(&mut self, range: Range) -> f32 {
        if range.min == range.max {
            range.min
        } else {
            range.min + self.unit() * (range.max - range.min)
        }
    }

    fn signed(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }

    fn latitude(&mut self, z: f32) -> Vec3 {
        let xy = Vec2::from_angle(self.unit() * TAU) * (1.0 - z * z).max(0.0).sqrt();
        xy.extend(z)
    }

    fn sphere(&mut self) -> Vec3 {
        let z = self.signed();
        self.latitude(z)
    }

    pub fn position(&mut self, shape: Shape) -> Vec3 {
        match shape {
            Shape::Point => Vec3::ZERO,
            Shape::Line { start, end } => start.lerp(end, self.unit()),
            Shape::Rect { half_extents } => {
                (Vec2::new(self.signed(), self.signed()) * half_extents).extend(0.0)
            }
            Shape::Box { half_extents } => {
                Vec3::new(self.signed(), self.signed(), self.signed()) * half_extents
            }
            Shape::Disk {
                inner_radius,
                radius,
            } => {
                let r = if inner_radius == radius {
                    radius
                } else {
                    let fraction = (inner_radius / radius).powi(2);
                    radius * (fraction + (1.0 - fraction) * self.unit()).sqrt()
                };
                (Vec2::from_angle(self.unit() * TAU) * r).extend(0.0)
            }
            Shape::Sphere { radius, surface } => {
                let r = if surface {
                    radius
                } else {
                    radius * self.unit().cbrt()
                };
                self.sphere() * r
            }
        }
    }

    pub fn direction(&mut self, direction: Direction, offset: Vec3) -> Vec3 {
        match direction {
            Direction::Fixed(dir) => dir,
            Direction::Radial => offset.try_normalize().unwrap_or(Vec3::Y),
            Direction::Sphere => self.sphere(),
            Direction::Arc { angle, spread } => {
                Vec2::from_angle(angle + self.signed() * spread * 0.5).extend(0.0)
            }
            Direction::Cone { axis, half_angle } => {
                let z = 1.0 - self.unit() * (1.0 - half_angle.cos());
                let v = self.latitude(z);
                let (right, up) = axis.any_orthonormal_pair();
                right * v.x + up * v.y + axis * v.z
            }
        }
    }
}
