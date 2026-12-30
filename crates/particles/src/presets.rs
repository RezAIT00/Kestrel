//! Starting points for soft round particle textures. 3D presets use meters
//! and +Y up. Functions ending in `_2d` use pixels and +Y down. Each returns
//! mutable authoring data, so capacities, emission, and materials can be tuned.

use crate::{
    BlendMode, Burst, Curve, Direction, EmitterConfig, Force, Gradient, Plane, Range, Response,
    Shape, Space, TrailConfig,
};
use glam::{Vec2, Vec3, Vec4};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

fn gradient<const N: usize>(keys: [(f32, [f32; 4]); N]) -> Gradient {
    Gradient::new(keys.map(|(t, rgba)| (t, Vec4::from_array(rgba)))).expect("valid preset colors")
}

fn curve<const N: usize>(keys: [(f32, f32); N]) -> Curve {
    Curve::new(keys).expect("valid preset sizes")
}

/// A narrow gold core widening into vermilion, with an ember-colored tip.
/// Layer with [`smoke`] at the same origin.
pub fn fire() -> EmitterConfig {
    EmitterConfig {
        capacity: 96,
        rate: 110.0,
        shape: Shape::Sphere {
            radius: 0.095,
            surface: false,
        },
        direction: Direction::Cone {
            axis: Vec3::Y,
            half_angle: 0.31,
        },
        speed: Range::new(0.55, 1.28),
        lifetime: Range::new(0.38, 0.75),
        size: Range::new(0.18, 0.33),
        aspect: Vec2::new(0.82, 1.32),
        size_over_life: curve([(0., 0.38), (0.18, 1.08), (0.59, 0.85), (1., 0.04)]),
        color: gradient([
            (0., [1., 0.92, 0.58, 0.06]),
            (0.12, [1., 0.82, 0.32, 0.78]),
            (0.48, [1., 0.32, 0.055, 0.62]),
            (0.78, [0.86, 0.085, 0.018, 0.27]),
            (1., [0.34, 0.015, 0.005, 0.]),
        ]),
        rotation: Range::new(-0.3, 0.3),
        spin: Range::new(-1.1, 1.1),
        acceleration: Vec3::Y * 1.8,
        drag: 0.65,
        blend: BlendMode::Additive,
        ..EmitterConfig::default()
    }
}

/// Slow cool smoke expanding above a warm source and drifting toward +X.
pub fn smoke() -> EmitterConfig {
    EmitterConfig {
        capacity: 72,
        rate: 21.0,
        shape: Shape::Sphere {
            radius: 0.14,
            surface: false,
        },
        direction: Direction::Cone {
            axis: Vec3::Y,
            half_angle: 0.39,
        },
        velocity: Vec3::Y * 0.35,
        speed: Range::new(0.35, 0.72),
        lifetime: Range::new(1.75, 3.05),
        size: Range::new(0.34, 0.54),
        size_over_life: curve([(0., 0.25), (0.29, 1.1), (1., 2.75)]),
        color: gradient([
            (0., [0.45, 0.35, 0.28, 0.]),
            (0.22, [0.33, 0.31, 0.32, 0.19]),
            (0.56, [0.41, 0.43, 0.49, 0.13]),
            (1., [0.62, 0.68, 0.74, 0.]),
        ]),
        rotation: Range::new(-PI, PI),
        spin: Range::new(-0.72, 0.72),
        acceleration: Vec3::new(0.36, 0.23, 0.04),
        drag: 0.42,
        ..EmitterConfig::default()
    }
}

/// A water jet with ballistic droplets, short translucent tails and a
/// world-space catch plane at Y=0. Place the nozzle on or above the plane.
pub fn fountain() -> EmitterConfig {
    EmitterConfig {
        capacity: 320,
        rate: 180.0,
        shape: Shape::Line {
            start: -0.04 * Vec3::X,
            end: 0.04 * Vec3::X,
        },
        direction: Direction::Cone {
            axis: Vec3::Y,
            half_angle: 0.24,
        },
        speed: Range::new(4.4, 5.9),
        lifetime: Range::new(1.38, 1.65),
        acceleration: Vec3::NEG_Y * 9.81,
        drag: 0.09,
        planes: vec![Plane {
            normal: Vec3::Y,
            offset: 0.0,
            response: Response::Bounce {
                restitution: 0.26,
                friction: 0.32,
            },
        }],
        size: Range::new(0.016, 0.043),
        size_over_life: curve([(0., 0.63), (0.42, 1.), (0.89, 0.82), (1., 0.)]),
        color: gradient([
            (0., [0.27, 0.7, 1., 0.36]),
            (0.46, [0.88, 0.98, 1., 0.81]),
            (0.88, [0.42, 0.81, 1., 0.49]),
            (1., [0.76, 0.97, 1., 0.]),
        ]),
        trail: Some(TrailConfig {
            points: 5,
            min_distance: 0.018,
            width: 0.018,
        }),
        ..EmitterConfig::default()
    }
}

/// Local, looping blue-violet motes swirling around a moving object.
pub fn aura() -> EmitterConfig {
    EmitterConfig {
        capacity: 100,
        rate: 54.0,
        space: Space::Local,
        shape: Shape::Sphere {
            radius: 0.46,
            surface: true,
        },
        direction: Direction::Radial,
        speed: Range::new(0.02, 0.14),
        velocity: Vec3::Y * 0.23,
        lifetime: Range::new(0.95, 1.68),
        size: Range::new(0.026, 0.075),
        size_over_life: curve([(0., 0.), (0.19, 1.), (0.84, 0.6), (1., 0.)]),
        color: gradient([
            (0., [0.21, 0.35, 1., 0.]),
            (0.23, [0.36, 0.91, 1., 0.88]),
            (0.64, [0.53, 0.35, 1., 0.57]),
            (1., [0.97, 0.42, 1., 0.]),
        ]),
        forces: vec![
            Force::Vortex {
                origin: Vec3::ZERO,
                axis: Vec3::Y,
                strength: 1.45,
            },
            Force::Attractor {
                center: Vec3::Y * 0.28,
                strength: 0.56,
                softening: 0.32,
            },
        ],
        drag: 0.54,
        trail: Some(TrailConfig {
            points: 12,
            min_distance: 0.012,
            width: 0.014,
        }),
        blend: BlendMode::Additive,
        ..EmitterConfig::default()
    }
}

/// A single expanding shower of stars followed by a smaller delayed crackle.
pub fn firework() -> EmitterConfig {
    EmitterConfig {
        capacity: 160,
        rate: 0.0,
        bursts: vec![Burst::new(0., 118), Burst::new(0.105, 34)],
        direction: Direction::Sphere,
        speed: Range::new(2.8, 6.15),
        lifetime: Range::new(0.64, 1.54),
        size: Range::new(0.048, 0.103),
        size_over_life: curve([(0., 1.5), (0.09, 0.88), (0.68, 0.67), (1., 0.1)]),
        color: gradient([
            (0., [1., 0.99, 0.86, 1.]),
            (0.19, [1., 0.68, 0.25, 0.96]),
            (0.51, [1., 0.25, 0.18, 0.83]),
            (0.83, [0.94, 0.11, 0.28, 0.37]),
            (1., [0.76, 0.08, 0.33, 0.]),
        ]),
        acceleration: Vec3::NEG_Y * 3.15,
        drag: 1.12,
        trail: Some(TrailConfig {
            points: 11,
            min_distance: 0.014,
            width: 0.033,
        }),
        blend: BlendMode::Additive,
        ..EmitterConfig::default()
    }
}

/// Short, velocity-aligned shards with a smaller secondary burst, in pixels.
pub fn sparks_2d() -> EmitterConfig {
    EmitterConfig {
        capacity: 48,
        rate: 0.0,
        bursts: vec![Burst::new(0., 32), Burst::new(0.043, 8)],
        shape: Shape::Disk {
            inner_radius: 0.,
            radius: 3.,
        },
        direction: Direction::Arc {
            angle: -FRAC_PI_2,
            spread: 4.65,
        },
        speed: Range::new(88., 365.),
        lifetime: Range::new(0.19, 0.57),
        size: Range::new(1.35, 3.2),
        aspect: Vec2::new(3.2, 0.84),
        size_over_life: curve([(0., 1.15), (0.64, 0.65), (1., 0.05)]),
        color: gradient([
            (0., [1., 1., 0.91, 1.]),
            (0.18, [1., 0.82, 0.36, 1.]),
            (0.68, [1., 0.34, 0.05, 0.77]),
            (1., [0.83, 0.085, 0.012, 0.]),
        ]),
        acceleration: Vec3::Y * 510.,
        drag: 1.34,
        align_to_velocity: true,
        blend: BlendMode::Additive,
        trail: Some(TrailConfig {
            points: 5,
            min_distance: 1.4,
            width: 1.35,
        }),
        ..EmitterConfig::default()
    }
}

/// Floating snow across a 1280-pixel strip. Center it just above the viewport.
pub fn snow_2d() -> EmitterConfig {
    EmitterConfig {
        capacity: 740,
        rate: 67.,
        shape: Shape::Rect {
            half_extents: Vec2::new(640., 16.),
        },
        direction: Direction::Arc {
            angle: FRAC_PI_2,
            spread: 0.37,
        },
        speed: Range::new(80., 115.),
        velocity: Vec3::X * 9.,
        lifetime: Range::new(8.3, 10.8),
        size: Range::new(1.8, 6.1),
        rotation: Range::new(0., TAU),
        spin: Range::new(-1.5, 1.5),
        color: gradient([
            (0., [0.78, 0.9, 1., 0.]),
            (0.04, [0.89, 0.95, 1., 0.87]),
            (0.86, [0.89, 0.95, 1., 0.82]),
            (1., [0.83, 0.93, 1., 0.]),
        ]),
        ..EmitterConfig::default()
    }
}
