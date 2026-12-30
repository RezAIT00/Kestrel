use crate::{Aabb, Error, Shape};
use glam::Vec2;

/// Stable within one world. Removed IDs are never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BodyId(pub(crate) u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyKind {
    /// Immovable, even if velocity fields are set.
    Fixed,
    /// Moves at the commanded velocities. Has infinite effective mass.
    Kinematic,
    Dynamic,
}

/// Both sides must accept at least one of the other's membership bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layers {
    pub membership: u32,
    pub mask: u32,
}

impl Layers {
    pub const ALL: Self = Self::new(u32::MAX, u32::MAX);

    pub const fn new(membership: u32, mask: u32) -> Self {
        Self { membership, mask }
    }

    pub fn interacts(self, other: Self) -> bool {
        self.membership & other.mask != 0 && other.membership & self.mask != 0
    }
}

impl Default for Layers {
    fn default() -> Self {
        Self::new(1, u32::MAX)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub position: Vec2,
    /// Unwrapped radians.
    pub angle: f32,
}

impl Pose {
    pub fn transform_point(self, local: Vec2) -> Vec2 {
        self.position + Vec2::from_angle(self.angle).rotate(local)
    }

    pub fn inverse_transform_point(self, world: Vec2) -> Vec2 {
        Vec2::from_angle(-self.angle).rotate(world - self.position)
    }
}

/// One collider per body. Public edits are checked on insertion and at each step.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub kind: BodyKind,
    pub shape: Shape,
    pub position: Vec2,
    pub angle: f32,
    pub velocity: Vec2,
    pub angular_velocity: f32,
    /// Kilograms. Inertia follows the shape and mass automatically.
    pub mass: f32,
    pub lock_rotation: bool,
    pub gravity_scale: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub friction: f32,
    pub restitution: f32,
    pub layers: Layers,
    /// Sensors generate contacts and events without applying impulses.
    pub sensor: bool,
    /// Sweep fast dynamic circles against fixed solids. Other shapes, sensors
    /// and moving targets use ordinary discrete contacts.
    pub continuous: bool,
    /// Accumulators consumed by the next successful tick.
    pub force: Vec2,
    pub torque: f32,
    /// Free for an application-specific entity key.
    pub user_data: u64,
}

impl Body {
    pub fn dynamic(shape: Shape, position: Vec2) -> Self {
        Self {
            kind: BodyKind::Dynamic,
            shape,
            position,
            angle: 0.0,
            velocity: Vec2::ZERO,
            angular_velocity: 0.0,
            mass: 1.0,
            lock_rotation: false,
            gravity_scale: 1.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            friction: 0.5,
            restitution: 0.0,
            layers: Layers::default(),
            sensor: false,
            continuous: false,
            force: Vec2::ZERO,
            torque: 0.0,
            user_data: 0,
        }
    }

    pub fn fixed(shape: Shape, position: Vec2) -> Self {
        Self {
            kind: BodyKind::Fixed,
            ..Self::dynamic(shape, position)
        }
    }

    pub fn kinematic(shape: Shape, position: Vec2) -> Self {
        Self {
            kind: BodyKind::Kinematic,
            ..Self::dynamic(shape, position)
        }
    }

    pub fn validate(&self) -> Result<(), Error> {
        self.shape.validate()?;
        let inertia = self.shape.inertia(self.mass);
        if !self.position.is_finite()
            || !self.angle.is_finite()
            || !self.velocity.is_finite()
            || !self.angular_velocity.is_finite()
            || !self.force.is_finite()
            || !self.torque.is_finite()
            || !self.gravity_scale.is_finite()
            || !(0.0..=1.0).contains(&self.restitution)
            || ![self.friction, self.linear_damping, self.angular_damping]
                .into_iter()
                .all(|x| x.is_finite() && x >= 0.0)
            || ![self.mass, inertia]
                .into_iter()
                .all(|x| x.is_finite() && x > 0.0 && x.recip().is_finite())
        {
            return Err(Error::InvalidBody);
        }
        Ok(())
    }

    pub fn pose(&self) -> Pose {
        Pose {
            position: self.position,
            angle: self.angle,
        }
    }

    pub fn aabb(&self) -> Aabb {
        self.shape
            .bounds(self.position, Vec2::from_angle(self.angle))
    }

    pub fn inverse_mass(&self) -> f32 {
        if self.kind == BodyKind::Dynamic {
            self.mass.recip()
        } else {
            0.0
        }
    }

    pub fn inverse_inertia(&self) -> f32 {
        if self.kind == BodyKind::Dynamic && !self.lock_rotation {
            self.shape.inertia(self.mass).recip()
        } else {
            0.0
        }
    }

    pub fn velocity_at(&self, world_point: Vec2) -> Vec2 {
        if self.kind == BodyKind::Fixed {
            return Vec2::ZERO;
        }
        if self.lock_rotation {
            return self.velocity;
        }
        self.velocity + (world_point - self.position).perp() * self.angular_velocity
    }

    pub fn apply_force_at(&mut self, force: Vec2, world_point: Vec2) {
        if self.kind == BodyKind::Dynamic {
            self.force += force;
            self.torque += (world_point - self.position).perp_dot(force);
        }
    }

    pub fn apply_impulse(&mut self, impulse: Vec2) {
        self.apply_impulse_at(impulse, self.position);
    }

    pub fn apply_impulse_at(&mut self, impulse: Vec2, world_point: Vec2) {
        if self.kind == BodyKind::Dynamic {
            self.velocity += impulse * self.inverse_mass();
            self.angular_velocity +=
                (world_point - self.position).perp_dot(impulse) * self.inverse_inertia();
        }
    }
}
