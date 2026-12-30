use glam::{Mat3, Quat, Vec3};
use std::fmt;

/// Opaque, world-local handle. Removed handles are never recycled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BodyId(pub(crate) u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JointId(pub(crate) u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicsError {
    InvalidShape,
    InvalidPose,
    InvalidMass,
    InvalidMaterial,
    InvalidMotion,
    DynamicPlane,
    InvalidTime,
    InvalidSettings,
    InvalidJoint,
    MissingBody(BodyId),
    NumericalOverflow,
}

impl fmt::Display for PhysicsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidShape => "expected finite positive dimensions, nonnegative segment half-height and nonzero plane normal",
            Self::InvalidPose => "expected finite position and a normalizable rotation",
            Self::InvalidMass => "dynamic body requires a positive mass and finite inverse inertia",
            Self::InvalidMaterial => "friction must be nonnegative and restitution in [0, 1]",
            Self::InvalidMotion => "expected finite motion, loads and gravity scale and nonnegative damping",
            Self::DynamicPlane => "an infinite plane must be static or kinematic",
            Self::InvalidTime => "expected finite time and a positive tick duration",
            Self::InvalidSettings => "invalid gravity, solver or fixed-step settings",
            Self::InvalidJoint => "expected two distinct bodies, finite anchors and a valid joint length",
            Self::MissingBody(id) => return write!(f, "missing body {id:?}"),
            Self::NumericalOverflow => "simulation overflowed, check scene scale and timestep",
        })
    }
}

impl std::error::Error for PhysicsError {}

/// All colliders are centered at the body's origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Sphere {
        radius: f32,
    },
    /// Solid half-space opposite the local outward normal.
    Plane {
        normal: Vec3,
    },
    Cuboid {
        half_extents: Vec3,
    },
    /// Local Y segment from -half_height to +half_height, swept by a sphere.
    Capsule {
        half_height: f32,
        radius: f32,
    },
}

impl Shape {
    pub const fn sphere(radius: f32) -> Self {
        Self::Sphere { radius }
    }
    pub const fn plane(normal: Vec3) -> Self {
        Self::Plane { normal }
    }
    pub const fn cuboid(half_extents: Vec3) -> Self {
        Self::Cuboid { half_extents }
    }
    pub const fn capsule(half_height: f32, radius: f32) -> Self {
        Self::Capsule {
            half_height,
            radius,
        }
    }

    pub fn validate(self) -> Result<(), PhysicsError> {
        let positive = |x: f32| x.is_finite() && x > 0.0;
        let valid = match self {
            Self::Sphere { radius } => positive(radius),
            Self::Plane { normal } => normal.try_normalize().is_some(),
            Self::Cuboid { half_extents } => {
                half_extents.is_finite() && half_extents.min_element() > 0.0
            }
            Self::Capsule {
                half_height,
                radius,
            } => positive(radius) && half_height.is_finite() && half_height >= 0.0,
        };
        if valid {
            Ok(())
        } else {
            Err(PhysicsError::InvalidShape)
        }
    }

    // Principal moments per unit mass. The end caps are solid hemispheres.
    fn inertia(self) -> Vec3 {
        match self {
            Self::Sphere { radius } => Vec3::splat(0.4 * radius * radius),
            Self::Plane { .. } => Vec3::ZERO,
            Self::Cuboid { half_extents: h } => {
                let s = h * h;
                Vec3::new(s.y + s.z, s.x + s.z, s.x + s.y) / 3.0
            }
            Self::Capsule {
                half_height: h,
                radius: r,
            } => {
                let caps = 2.0 * r / (3.0 * h + 2.0 * r);
                let cylinder = 1.0 - caps;
                let side = cylinder * (r * r / 4.0 + h * h / 3.0)
                    + caps * (0.4 * r * r + h * h + 0.75 * h * r);
                Vec3::new(side, (0.5 * cylinder + 0.4 * caps) * r * r, side)
            }
        }
    }
}

pub(crate) fn rotation(q: Quat) -> Result<Quat, PhysicsError> {
    let l = q.length_squared();
    if l.is_finite() && l > 1e-16 {
        Ok(q.normalize())
    } else {
        Err(PhysicsError::InvalidPose)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    Static,
    /// Moves at the supplied linear and angular velocities, with infinite mass.
    Kinematic,
    Dynamic,
}

/// World-space pose and velocities. Fields are checked on insertion and before each tick.
#[derive(Clone, Debug)]
pub struct Body {
    pub kind: BodyKind,
    pub shape: Shape,
    pub position: Vec3,
    pub rotation: Quat,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    pub mass: f32,
    pub gravity_scale: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub friction: f32,
    pub restitution: f32,
    pub is_sensor: bool,
    /// Sweep fast dynamic spheres against fixed non-sensor bodies. Other
    /// shapes and translating or rotating targets use discrete contacts.
    pub continuous: bool,
    /// Membership bits. A pair must pass both group/mask tests.
    pub group: u32,
    pub mask: u32,
    force: Vec3,
    torque: Vec3,
}

impl Body {
    pub fn dynamic(shape: Shape, position: Vec3, mass: f32) -> Self {
        Self {
            kind: BodyKind::Dynamic,
            shape,
            position,
            rotation: Quat::IDENTITY,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            mass,
            gravity_scale: 1.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            friction: 0.6,
            restitution: 0.0,
            is_sensor: false,
            continuous: false,
            group: 1,
            mask: u32::MAX,
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
        }
    }

    pub fn fixed(shape: Shape, position: Vec3) -> Self {
        Self {
            kind: BodyKind::Static,
            ..Self::dynamic(shape, position, 0.0)
        }
    }

    pub fn kinematic(shape: Shape, position: Vec3) -> Self {
        Self {
            kind: BodyKind::Kinematic,
            ..Self::fixed(shape, position)
        }
    }

    pub fn with_rotation(mut self, rotation: Quat) -> Self {
        self.rotation = rotation;
        self
    }

    pub fn with_velocity(mut self, velocity: Vec3) -> Self {
        self.linear_velocity = velocity;
        self
    }

    pub fn with_material(mut self, friction: f32, restitution: f32) -> Self {
        self.friction = friction;
        self.restitution = restitution;
        self
    }

    pub fn with_filter(mut self, group: u32, mask: u32) -> Self {
        self.group = group;
        self.mask = mask;
        self
    }

    pub fn with_continuous(mut self, continuous: bool) -> Self {
        self.continuous = continuous;
        self
    }

    pub fn sensor(mut self) -> Self {
        self.is_sensor = true;
        self
    }

    pub fn validate(&self) -> Result<(), PhysicsError> {
        self.shape.validate()?;
        rotation(self.rotation)?;
        if !self.position.is_finite() {
            return Err(PhysicsError::InvalidPose);
        }
        if self.kind == BodyKind::Dynamic {
            if matches!(self.shape, Shape::Plane { .. }) {
                return Err(PhysicsError::DynamicPlane);
            }
            let principal = self.shape.inertia() * self.mass;
            if !self.mass.is_finite()
                || self.mass <= 0.0
                || !self.mass.recip().is_finite()
                || !principal.is_finite()
                || !principal.recip().is_finite()
            {
                return Err(PhysicsError::InvalidMass);
            }
        }
        if !self.friction.is_finite()
            || self.friction < 0.0
            || !(0.0..=1.0).contains(&self.restitution)
        {
            return Err(PhysicsError::InvalidMaterial);
        }
        if !self.linear_velocity.is_finite()
            || !self.angular_velocity.is_finite()
            || !self.force.is_finite()
            || !self.torque.is_finite()
            || !self.gravity_scale.is_finite()
            || !self.linear_damping.is_finite()
            || self.linear_damping < 0.0
            || !self.angular_damping.is_finite()
            || self.angular_damping < 0.0
        {
            return Err(PhysicsError::InvalidMotion);
        }
        Ok(())
    }

    pub(crate) fn inv_inertia(&self, q: Quat) -> Mat3 {
        if self.kind != BodyKind::Dynamic {
            return Mat3::ZERO;
        }
        let basis = Mat3::from_quat(q);
        let inv = (self.shape.inertia() * self.mass).recip();
        basis * Mat3::from_diagonal(inv) * basis.transpose()
    }

    /// Accumulate force through the next tick or batch of fixed ticks in advance().
    pub fn add_force(&mut self, force: Vec3) {
        if self.kind == BodyKind::Dynamic {
            self.force += force;
        }
    }

    pub fn add_torque(&mut self, torque: Vec3) {
        if self.kind == BodyKind::Dynamic {
            self.torque += torque;
        }
    }

    pub fn add_force_at_point(&mut self, force: Vec3, point: Vec3) {
        self.add_force(force);
        self.add_torque((point - self.position).cross(force));
    }

    pub fn clear_forces(&mut self) {
        self.force = Vec3::ZERO;
        self.torque = Vec3::ZERO;
    }

    pub(crate) fn loads(&self) -> (Vec3, Vec3) {
        (self.force, self.torque)
    }

    pub fn apply_impulse(&mut self, impulse: Vec3) -> Result<(), PhysicsError> {
        self.apply_impulse_at_point(impulse, self.position)
    }

    /// Apply an instantaneous impulse at a world-space point.
    pub fn apply_impulse_at_point(
        &mut self,
        impulse: Vec3,
        point: Vec3,
    ) -> Result<(), PhysicsError> {
        self.validate()?;
        if !impulse.is_finite() || !point.is_finite() {
            return Err(PhysicsError::InvalidMotion);
        }
        if self.kind == BodyKind::Dynamic {
            let v = self.linear_velocity + impulse / self.mass;
            let w = self.angular_velocity
                + self.inv_inertia(rotation(self.rotation)?)
                    * (point - self.position).cross(impulse);
            if !v.is_finite() || !w.is_finite() {
                return Err(PhysicsError::NumericalOverflow);
            }
            self.linear_velocity = v;
            self.angular_velocity = w;
        }
        Ok(())
    }

    pub fn velocity_at_point(&self, point: Vec3) -> Vec3 {
        if self.kind == BodyKind::Static {
            return Vec3::ZERO;
        }
        self.linear_velocity + self.angular_velocity.cross(point - self.position)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JointKind {
    /// Enforce a positive separation.
    Distance(f32),
    /// Only limit extension. A slack rope can fold freely.
    Rope(f32),
    /// Coincident anchor points, unrestricted relative rotation.
    Ball,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Joint {
    pub a: BodyId,
    pub b: BodyId,
    pub anchor_a: Vec3,
    pub anchor_b: Vec3,
    pub kind: JointKind,
    pub collide_connected: bool,
}

impl Joint {
    pub fn new(a: BodyId, b: BodyId, kind: JointKind) -> Self {
        Self {
            a,
            b,
            anchor_a: Vec3::ZERO,
            anchor_b: Vec3::ZERO,
            kind,
            collide_connected: false,
        }
    }

    /// Anchor offsets in the respective body's local frame.
    pub fn with_anchors(mut self, a: Vec3, b: Vec3) -> Self {
        self.anchor_a = a;
        self.anchor_b = b;
        self
    }

    pub(crate) fn validate(&self) -> Result<(), PhysicsError> {
        let valid_length = match self.kind {
            JointKind::Distance(x) | JointKind::Rope(x) => x.is_finite() && x > 0.0,
            JointKind::Ball => true,
        };
        if self.a == self.b
            || !self.anchor_a.is_finite()
            || !self.anchor_b.is_finite()
            || !valid_length
        {
            return Err(PhysicsError::InvalidJoint);
        }
        Ok(())
    }
}
