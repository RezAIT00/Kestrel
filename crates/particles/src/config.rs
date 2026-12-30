use crate::{Curve, Gradient, ParticleError, require};
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// Uniform sampling interval. A constant consumes no random numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f32,
    pub max: f32,
}

impl Range {
    pub const fn new(min: f32, max: f32) -> Self {
        Self { min, max }
    }

    pub const fn constant(value: f32) -> Self {
        Self::new(value, value)
    }

    fn valid(self) -> bool {
        self.min <= self.max && (self.max - self.min).is_finite()
    }
}

/// Rigid emitter pose. Rotation is normalized on assignment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
}

impl Transform {
    pub fn from_translation(translation: Vec3) -> Self {
        Self {
            translation,
            rotation: Quat::IDENTITY,
        }
    }

    /// Pixel coordinates. With Y down, positive angles turn clockwise.
    pub fn from_2d(position: Vec2, rotation: f32) -> Self {
        Self {
            translation: position.extend(0.0),
            rotation: Quat::from_rotation_z(rotation),
        }
    }

    pub(crate) fn normalized(self) -> Result<Self, ParticleError> {
        let len = self.rotation.length();
        require(
            self.translation.is_finite() && len.is_finite() && len.is_normal(),
            "pose requires a finite translation and nonzero rotation",
        )?;
        Ok(Self {
            rotation: self.rotation / len,
            ..self
        })
    }

    pub(crate) fn point(self, p: Vec3) -> Vec3 {
        self.translation + self.rotation * p
    }
}

/// Positions, velocities, forces, collision planes and trails use this frame.
/// Newborns are sampled in emitter coordinates in either mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    /// Transform once at birth.
    World,
    /// Follow the current pose, including particles already alive.
    Local,
}

/// Position distribution. Flat shapes lie in XY. Disks and spheres are
/// uniform by area/volume, with equal disk radii giving a ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Point,
    Line { start: Vec3, end: Vec3 },
    Rect { half_extents: Vec2 },
    Box { half_extents: Vec3 },
    Disk { inner_radius: f32, radius: f32 },
    Sphere { radius: f32, surface: bool },
}

/// Initial motion in emitter coordinates. All angles are radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Direction {
    Fixed(Vec3),
    /// Away from the emitter origin. Zero offsets fall back to +Y.
    Radial,
    /// In the XY plane, centered on angle from +X, with the full given spread.
    Arc {
        angle: f32,
        spread: f32,
    },
    /// Uniform solid angle around an axis.
    Cone {
        axis: Vec3,
        half_angle: f32,
    },
    Sphere,
}

/// A one-shot emission at a time measured from the start of playback.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Burst {
    pub time: f32,
    pub count: u32,
}

impl Burst {
    pub const fn new(time: f32, count: u32) -> Self {
        Self { time, count }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Force {
    /// Inverse square with softening near the center. Negative strength repels.
    Attractor {
        center: Vec3,
        strength: f32,
        softening: f32,
    },
    /// Constant tangential acceleration around an infinite axis.
    Vortex {
        origin: Vec3,
        axis: Vec3,
        strength: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Response {
    /// Restitution scales reflected normal speed. Friction removes a fraction
    /// of tangential speed. Both coefficients are in [0, 1].
    Bounce {
        restitution: f32,
        friction: f32,
    },
    Kill,
}

/// Point particles stay on the side where dot(normalize(normal), p) >= offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub normal: Vec3,
    pub offset: f32,
    pub response: Response,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendMode {
    Alpha,
    Additive,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Playback {
    /// Show each cell once over the particle lifetime.
    Lifetime,
    /// Stop on the last frame.
    Once {
        fps: f32,
    },
    Loop {
        fps: f32,
    },
}

/// A row-major atlas. Random start selects a deterministic phase for each
/// particle. In Once mode the remaining frames play without wrapping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteSheet {
    pub columns: u16,
    pub rows: u16,
    pub playback: Playback,
    pub random_start: bool,
}

impl Default for SpriteSheet {
    fn default() -> Self {
        Self {
            columns: 1,
            rows: 1,
            playback: Playback::Lifetime,
            random_start: false,
        }
    }
}

impl SpriteSheet {
    pub(crate) fn frames(self) -> u32 {
        self.columns as u32 * self.rows as u32
    }
}

/// History for each live particle. Width is the full ribbon width at the head
/// in simulation units. Distance controls when the moving tip leaves a sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrailConfig {
    pub points: u16,
    pub min_distance: f32,
    pub width: f32,
}

/// Authoring data. Construction validates and prepares a private copy once.
/// The default emits a steady upward stream in a Y-up world.
#[derive(Clone, Debug, PartialEq)]
pub struct EmitterConfig {
    pub capacity: usize,
    pub space: Space,
    /// Particles per second, independent of the burst schedule.
    pub rate: f32,
    /// Optional end of automatic emission, inclusive. Surviving particles age on.
    pub duration: Option<f32>,
    pub bursts: Vec<Burst>,
    pub shape: Shape,
    pub direction: Direction,
    pub speed: Range,
    /// Added to the sampled launch velocity before applying the pose.
    pub velocity: Vec3,
    pub lifetime: Range,
    /// Full size before applying aspect and the normalized-age curve.
    pub size: Range,
    pub aspect: Vec2,
    pub size_over_life: Curve,
    pub color: Gradient,
    pub rotation: Range,
    /// Radians per second.
    pub spin: Range,
    pub acceleration: Vec3,
    /// Linear damping coefficient in inverse seconds.
    pub drag: f32,
    pub forces: Vec<Force>,
    pub planes: Vec<Plane>,
    pub sheet: SpriteSheet,
    pub blend: BlendMode,
    /// Point the sprite's local +X along projected velocity before adding spin.
    pub align_to_velocity: bool,
    pub trail: Option<TrailConfig>,
    /// Bounded event queue. Zero disables event recording.
    pub event_capacity: usize,
}

impl Default for EmitterConfig {
    fn default() -> Self {
        Self {
            capacity: 256,
            space: Space::World,
            rate: 24.0,
            duration: None,
            bursts: Vec::new(),
            shape: Shape::Point,
            direction: Direction::Fixed(Vec3::Y),
            speed: Range::constant(1.0),
            velocity: Vec3::ZERO,
            lifetime: Range::constant(1.0),
            size: Range::constant(0.1),
            aspect: Vec2::ONE,
            size_over_life: Curve::default(),
            color: Gradient::default(),
            rotation: Range::constant(0.0),
            spin: Range::constant(0.0),
            acceleration: Vec3::ZERO,
            drag: 0.0,
            forces: Vec::new(),
            planes: Vec::new(),
            sheet: SpriteSheet::default(),
            blend: BlendMode::Alpha,
            align_to_velocity: false,
            trail: None,
            event_capacity: 0,
        }
    }
}

impl EmitterConfig {
    pub fn validate(&self) -> Result<(), ParticleError> {
        if self.capacity > u32::MAX as usize || self.event_capacity > u32::MAX as usize {
            return Err(ParticleError::CapacityOverflow);
        }
        require(self.capacity != 0, "particle capacity must be positive")?;
        let nonnegative = |x: f32| x.is_finite() && x >= 0.0;
        require(nonnegative(self.rate), "invalid emission rate")?;
        require(self.duration.is_none_or(nonnegative), "invalid duration")?;
        require(
            self.bursts.iter().all(|b| {
                nonnegative(b.time) && self.duration.is_none_or(|duration| b.time <= duration)
            }),
            "burst times must be finite and within playback",
        )?;
        require(
            match self.shape {
                Shape::Point => true,
                Shape::Line { start, end } => {
                    start.is_finite() && end.is_finite() && (end - start).is_finite()
                }
                Shape::Rect { half_extents } => {
                    half_extents.is_finite() && half_extents.min_element() >= 0.0
                }
                Shape::Box { half_extents } => {
                    half_extents.is_finite() && half_extents.min_element() >= 0.0
                }
                Shape::Disk {
                    inner_radius,
                    radius,
                } => nonnegative(radius) && (0.0..=radius).contains(&inner_radius),
                Shape::Sphere { radius, .. } => nonnegative(radius),
            },
            "invalid emission shape",
        )?;
        require(
            match self.direction {
                Direction::Fixed(d) => d.try_normalize().is_some(),
                Direction::Cone { axis, half_angle } => {
                    axis.try_normalize().is_some() && (0.0..=PI).contains(&half_angle)
                }
                Direction::Arc { angle, spread } => {
                    angle.is_finite() && (0.0..=TAU).contains(&spread)
                }
                Direction::Radial | Direction::Sphere => true,
            },
            "invalid emission direction",
        )?;
        require(
            self.speed.valid() && self.speed.min >= 0.0 && self.velocity.is_finite(),
            "invalid launch velocity",
        )?;
        require(
            self.lifetime.valid() && self.lifetime.min > 0.0,
            "lifetime must be finite and positive",
        )?;
        let max_scale = self
            .size_over_life
            .keys()
            .iter()
            .map(|(_, v)| *v)
            .fold(0.0, f32::max);
        require(
            self.size.valid()
                && self.size.min >= 0.0
                && self.aspect.min_element() >= 0.0
                && (self.aspect * (self.size.max * max_scale)).is_finite(),
            "invalid particle size or aspect",
        )?;
        require(
            self.rotation.valid() && self.spin.valid(),
            "invalid rotation or spin",
        )?;
        require(
            self.acceleration.is_finite() && nonnegative(self.drag),
            "invalid acceleration or drag",
        )?;
        for force in &self.forces {
            require(
                match *force {
                    Force::Attractor {
                        center,
                        strength,
                        softening,
                    } => {
                        center.is_finite()
                            && strength.is_finite()
                            && softening > 0.0
                            && (softening * softening).is_normal()
                    }
                    Force::Vortex {
                        origin,
                        axis,
                        strength,
                    } => {
                        origin.is_finite() && axis.try_normalize().is_some() && strength.is_finite()
                    }
                },
                "invalid force",
            )?;
        }
        for plane in &self.planes {
            require(
                plane.normal.try_normalize().is_some() && plane.offset.is_finite(),
                "invalid collision plane",
            )?;
            if let Response::Bounce {
                restitution,
                friction,
            } = plane.response
            {
                require(
                    (0.0..=1.0).contains(&restitution) && (0.0..=1.0).contains(&friction),
                    "bounce coefficients must lie in [0, 1]",
                )?;
            }
        }
        require(
            self.sheet.frames() > 0,
            "sprite sheet dimensions must be positive",
        )?;
        if let Playback::Once { fps } | Playback::Loop { fps } = self.sheet.playback {
            require(nonnegative(fps), "invalid sprite sheet speed")?;
        }
        if let Some(trail) = self.trail {
            require(
                trail.points >= 2
                    && nonnegative(trail.min_distance)
                    && trail.width.is_finite()
                    && trail.width > 0.0,
                "invalid trail settings",
            )?;
            // Two vertices per sample and six indices per segment.
            let count = self
                .capacity
                .checked_mul(trail.points as usize)
                .ok_or(ParticleError::CapacityOverflow)?;
            if count > (u32::MAX / 2) as usize || count > usize::MAX / 6 {
                return Err(ParticleError::CapacityOverflow);
            }
        }
        Ok(())
    }

    pub(crate) fn prepare(mut self) -> Result<Self, ParticleError> {
        self.validate()?;
        self.bursts
            .sort_unstable_by(|a, b| a.time.total_cmp(&b.time));
        match &mut self.direction {
            Direction::Fixed(axis) | Direction::Cone { axis, .. } => *axis = axis.normalize(),
            _ => {}
        }
        for force in &mut self.forces {
            if let Force::Vortex { axis, .. } = force {
                *axis = axis.normalize();
            }
        }
        for plane in &mut self.planes {
            plane.normal = plane.normal.normalize();
        }
        Ok(self)
    }
}
