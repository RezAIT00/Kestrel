use crate::{
    BodyId, Error,
    solver::{Motion, pair},
};
use glam::{Mat2, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JointId(pub(crate) u64);

/// Drive B relative to A, subject to a torque limit in N·m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motor {
    pub speed: f32,
    pub max_torque: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JointKind {
    /// Keep the anchor points a fixed distance apart. Zero means a pin.
    Distance { length: f32 },
    /// Keep the anchors coincident while permitting relative rotation.
    Revolute { motor: Option<Motor> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    pub a: BodyId,
    pub b: BodyId,
    /// Local offsets from each body's center of mass.
    pub anchor_a: Vec2,
    pub anchor_b: Vec2,
    pub kind: JointKind,
    /// Defaults to false, including contacts with sensors.
    pub collide_connected: bool,
}

impl Joint {
    pub fn distance(a: BodyId, b: BodyId, length: f32) -> Self {
        Self {
            a,
            b,
            anchor_a: Vec2::ZERO,
            anchor_b: Vec2::ZERO,
            kind: JointKind::Distance { length },
            collide_connected: false,
        }
    }

    pub fn revolute(a: BodyId, b: BodyId, anchor_a: Vec2, anchor_b: Vec2) -> Self {
        Self {
            a,
            b,
            anchor_a,
            anchor_b,
            kind: JointKind::Revolute { motor: None },
            collide_connected: false,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), Error> {
        let valid = match self.kind {
            JointKind::Distance { length } => length.is_finite() && length >= 0.0,
            JointKind::Revolute { motor } => motor.is_none_or(|m| {
                m.speed.is_finite() && m.max_torque.is_finite() && m.max_torque >= 0.0
            }),
        };
        if !valid || !self.anchor_a.is_finite() || !self.anchor_b.is_finite() || self.a == self.b {
            return Err(Error::InvalidJoint);
        }
        Ok(())
    }
}

struct Jacobian {
    ra: Vec2,
    rb: Vec2,
    effective_mass: Mat2,
    error: Vec2,
}

impl Jacobian {
    fn new(a: &Motion, b: &Motion, j: &Joint) -> Self {
        let ra = a.rot.rotate(j.anchor_a);
        let rb = b.rot.rotate(j.anchor_b);
        let d = b.position - a.position + rb - ra;
        let m = a.inv_mass + b.inv_mass;
        let outer = |v: Vec2| Mat2::from_cols(v * v.x, v * v.y);
        let k = Mat2::IDENTITY * m + outer(ra.perp()) * a.inv_i + outer(rb.perp()) * b.inv_i;
        let (effective_mass, error) = match j.kind {
            JointKind::Distance { length } if length > 0.0 => {
                let axis = d.try_normalize().unwrap_or(Vec2::X);
                (
                    outer(axis) * (axis.dot(k * axis).recip()),
                    axis * (d.length() - length),
                )
            }
            _ => (k.inverse(), d),
        };
        Self {
            ra,
            rb,
            effective_mass,
            error,
        }
    }
}

pub(crate) struct JointConstraint {
    indices: [usize; 2],
    joint: Joint,
    jac: Jacobian,
    motor_impulse: f32,
}

impl JointConstraint {
    pub fn new(indices: [usize; 2], joint: Joint, m: &[Motion]) -> Self {
        let jac = Jacobian::new(&m[indices[0]], &m[indices[1]], &joint);
        Self {
            indices,
            joint,
            jac,
            motor_impulse: 0.0,
        }
    }

    pub fn solve_velocity(&mut self, m: &mut [Motion], dt: f32) {
        let (a, b) = pair(m, self.indices);
        if let JointKind::Revolute { motor: Some(motor) } = self.joint.kind {
            let inv_i = a.inv_i + b.inv_i;
            if inv_i > 0.0 {
                let limit = motor.max_torque * dt;
                let impulse = (motor.speed - b.spin + a.spin) / inv_i;
                let old = self.motor_impulse;
                self.motor_impulse = (old + impulse).clamp(-limit, limit);
                let delta = self.motor_impulse - old;
                a.spin -= a.inv_i * delta;
                b.spin += b.inv_i * delta;
            }
        }
        let j = &self.jac;
        let impulse = j.effective_mass * (a.velocity_at(j.ra) - b.velocity_at(j.rb));
        a.impulse(-impulse, j.ra);
        b.impulse(impulse, j.rb);
    }

    pub fn solve_position(&self, m: &mut [Motion], max_correction: f32) {
        let (a, b) = pair(m, self.indices);
        let j = Jacobian::new(a, b, &self.joint);
        let impulse = j.effective_mass * ((-0.75 * j.error).clamp_length_max(max_correction));
        a.shift(-impulse, j.ra);
        b.shift(impulse, j.rb);
    }
}
