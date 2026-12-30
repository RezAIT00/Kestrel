//! Sequential impulses, with a separate displacement solve for penetration drift.
use crate::{Body, BodyKind, Contact, Joint, JointKind, PhysicsError, Settings};
use glam::{Mat3, Quat, Vec2, Vec3};

#[derive(Default, Debug, Clone, Copy)]
struct Motion {
    linear: Vec3,
    angular: Vec3,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct State {
    pub position: Vec3,
    pub rotation: Quat,
    velocity: Motion,
    displacement: Motion,
    inv_mass: f32,
    inv_inertia: Mat3,
}

fn rotate(q: Quat, angle: Vec3) -> Result<Quat, PhysicsError> {
    if angle == Vec3::ZERO {
        return Ok(q);
    }
    if !angle.length_squared().is_finite() {
        return Err(PhysicsError::NumericalOverflow);
    }
    let q = (Quat::from_scaled_axis(angle) * q).normalize();
    if q.is_finite() {
        Ok(q)
    } else {
        Err(PhysicsError::NumericalOverflow)
    }
}

impl State {
    /// An unedited sleeping pose participates in broad phase and sensor
    /// tests. The wake pass runs before constructing any solid constraints.
    pub fn resting(b: &Body) -> Self {
        Self {
            position: b.position,
            rotation: b.rotation,
            velocity: Motion::default(),
            displacement: Motion::default(),
            inv_mass: 0.0,
            inv_inertia: Mat3::ZERO,
        }
    }

    pub fn predict(b: &Body, dt: f32, gravity: Vec3) -> Result<Self, PhysicsError> {
        b.validate()?;
        let mut q = b.rotation.normalize();
        let mut v = b.linear_velocity;
        let mut w = b.angular_velocity;
        let mut inv_mass = 0.0;
        match b.kind {
            BodyKind::Static => {
                v = Vec3::ZERO;
                w = Vec3::ZERO;
            }
            BodyKind::Kinematic => {}
            BodyKind::Dynamic => {
                inv_mass = b.mass.recip();
                let (force, torque) = b.loads();
                v += (gravity * b.gravity_scale + force * inv_mass) * dt;
                if torque != Vec3::ZERO {
                    w += b.inv_inertia(q) * torque * dt;
                }
                v /= 1.0 + dt * b.linear_damping;
                w /= 1.0 + dt * b.angular_damping;
            }
        }
        q = rotate(q, w * dt)?;
        let position = b.position + v * dt;
        if !position.is_finite() || !w.is_finite() || !v.is_finite() {
            return Err(PhysicsError::NumericalOverflow);
        }
        Ok(Self {
            position,
            rotation: q,
            velocity: Motion {
                linear: v,
                angular: w,
            },
            displacement: Motion::default(),
            inv_mass,
            inv_inertia: b.inv_inertia(q),
        })
    }

    pub fn finish(&mut self) -> Result<(), PhysicsError> {
        self.position += self.displacement.linear;
        self.rotation = rotate(self.rotation, self.displacement.angular)?;
        if !self.position.is_finite()
            || !self.velocity.linear.is_finite()
            || !self.velocity.angular.is_finite()
        {
            return Err(PhysicsError::NumericalOverflow);
        }
        Ok(())
    }

    pub fn write(&self, body: &mut Body) {
        body.position = self.position;
        body.rotation = self.rotation;
        body.linear_velocity = self.velocity.linear;
        body.angular_velocity = self.velocity.angular;
    }
}

#[derive(Default, Debug, Clone, Copy)]
struct Axis {
    direction: Vec3,
    torque_a: Vec3,
    torque_b: Vec3,
    angular_a: Vec3,
    angular_b: Vec3,
    mass: f32,
}

impl Axis {
    fn new(a: &State, b: &State, ra: Vec3, rb: Vec3, direction: Vec3) -> Self {
        let torque_a = ra.cross(direction);
        let torque_b = rb.cross(direction);
        let angular_a = a.inv_inertia * torque_a;
        let angular_b = b.inv_inertia * torque_b;
        let k = a.inv_mass + b.inv_mass + torque_a.dot(angular_a) + torque_b.dot(angular_b);
        Self {
            direction,
            torque_a,
            torque_b,
            angular_a,
            angular_b,
            mass: if k > 0.0 { k.recip() } else { 0.0 },
        }
    }

    #[inline]
    fn relative(&self, a: Motion, b: Motion) -> f32 {
        self.direction.dot(b.linear - a.linear) + self.torque_b.dot(b.angular)
            - self.torque_a.dot(a.angular)
    }

    #[inline]
    fn apply(&self, a: &mut State, b: &mut State, impulse: f32) {
        a.velocity.linear -= self.direction * (impulse * a.inv_mass);
        b.velocity.linear += self.direction * (impulse * b.inv_mass);
        a.velocity.angular -= self.angular_a * impulse;
        b.velocity.angular += self.angular_b * impulse;
    }
}

#[derive(Debug, Clone)]
struct Friction {
    u: Axis,
    v: Axis,
    coefficient: f32,
    impulse: Vec2,
    index: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct Constraint {
    indices: [usize; 2],
    normal: Axis,
    target_velocity: f32,
    target_displacement: f32,
    minimum: f32,
    impulse: f32,
    correction: f32,
    friction: Option<Friction>,
}

impl Constraint {
    pub fn contact(
        states: &[State],
        indices: [usize; 2],
        contact: &Contact,
        index: usize,
        materials: (f32, f32),
        settings: &Settings,
    ) -> Self {
        let (mu, restitution) = materials;
        let [i, j] = indices;
        let (a, b) = (&states[i], &states[j]);
        let ra = contact.point - a.position;
        let rb = contact.point - b.position;
        let n = contact.normal;
        let normal = Axis::new(a, b, ra, rb, n);
        let speed = normal.relative(a.velocity, b.velocity);
        let tangent = n.any_orthonormal_vector();
        let bitangent = n.cross(tangent);
        let impulse = contact.friction_impulse;
        let friction = Friction {
            u: Axis::new(a, b, ra, rb, tangent),
            v: Axis::new(a, b, ra, rb, bitangent),
            coefficient: mu,
            impulse: Vec2::new(impulse.dot(tangent), impulse.dot(bitangent))
                .clamp_length_max(mu * contact.normal_impulse),
            index,
        };
        Self {
            indices,
            normal,
            impulse: contact.normal_impulse,
            correction: 0.0,
            target_velocity: if speed < -settings.restitution_threshold {
                -speed * restitution
            } else {
                0.0
            },
            target_displacement: ((contact.penetration - settings.contact_slop) * 0.85)
                .clamp(0.0, 0.25),
            minimum: 0.0,
            friction: Some(friction),
        }
    }

    pub fn joint_rows(rows: &mut Vec<Self>, states: &[State], indices: [usize; 2], joint: &Joint) {
        let [i, j] = indices;
        let (a, b) = (&states[i], &states[j]);
        let ra = a.rotation * joint.anchor_a;
        let rb = b.rotation * joint.anchor_b;
        let delta = (b.position + rb) - (a.position + ra);
        let mut add = |n: Vec3, error: f32, bilateral: bool| {
            rows.push(Self {
                indices,
                normal: Axis::new(a, b, ra, rb, n),
                target_velocity: 0.0,
                target_displacement: (-0.85 * error).clamp(-0.25, 0.25),
                minimum: if bilateral { f32::NEG_INFINITY } else { 0.0 },
                impulse: 0.0,
                correction: 0.0,
                friction: None,
            });
        };
        match joint.kind {
            JointKind::Distance(length) => add(
                delta.try_normalize().unwrap_or(Vec3::X),
                delta.length() - length,
                true,
            ),
            JointKind::Rope(length) => {
                let d = delta.length();
                if d >= length {
                    add(-delta / d, length - d, false);
                }
            }
            JointKind::Ball => {
                for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                    add(axis, axis.dot(delta), true);
                }
            }
        }
    }

    fn bodies<'a>(&self, states: &'a mut [State]) -> (&'a mut State, &'a mut State) {
        let [i, j] = self.indices;
        let [a, b] = states
            .get_disjoint_mut([i, j])
            .expect("two distinct live solver bodies");
        (a, b)
    }

    fn warm_start(&self, states: &mut [State]) {
        if self.impulse == 0.0 {
            return;
        }
        let (a, b) = self.bodies(states);
        self.normal.apply(a, b, self.impulse);
        if let Some(f) = &self.friction {
            f.u.apply(a, b, f.impulse.x);
            f.v.apply(a, b, f.impulse.y);
        }
    }

    fn solve_velocity(&mut self, states: &mut [State]) {
        let (a, b) = self.bodies(states);
        let change = (self.target_velocity - self.normal.relative(a.velocity, b.velocity))
            * self.normal.mass;
        let old = self.impulse;
        self.impulse = (old + change).max(self.minimum);
        self.normal.apply(a, b, self.impulse - old);
        if let Some(f) = &mut self.friction {
            // Project the accumulated tangent impulse onto a circular Coulomb cone.
            let previous = f.impulse;
            let delta = Vec2::new(
                f.u.relative(a.velocity, b.velocity) * f.u.mass,
                f.v.relative(a.velocity, b.velocity) * f.v.mass,
            );
            f.impulse = (previous - delta).clamp_length_max(f.coefficient * self.impulse);
            f.u.apply(a, b, f.impulse.x - previous.x);
            f.v.apply(a, b, f.impulse.y - previous.y);
        }
    }

    fn solve_displacement(&mut self, states: &mut [State]) {
        let (a, b) = self.bodies(states);
        let n = self.normal;
        let change =
            (self.target_displacement - n.relative(a.displacement, b.displacement)) * n.mass;
        let old = self.correction;
        self.correction = (old + change).max(self.minimum);
        let impulse = self.correction - old;
        a.displacement.linear -= n.direction * (a.inv_mass * impulse);
        b.displacement.linear += n.direction * (b.inv_mass * impulse);
        a.displacement.angular -= n.angular_a * impulse;
        b.displacement.angular += n.angular_b * impulse;
    }
}

pub(crate) fn solve(
    states: &mut [State],
    rows: &mut [Constraint],
    contacts: &mut [Contact],
    settings: &Settings,
) {
    for row in rows.iter() {
        row.warm_start(states);
    }
    for _ in 0..settings.velocity_iterations {
        for row in rows.iter_mut() {
            row.solve_velocity(states);
        }
    }
    for _ in 0..settings.position_iterations {
        for row in rows.iter_mut() {
            row.solve_displacement(states);
        }
    }
    for row in rows {
        if let Some(f) = &row.friction {
            contacts[f.index].normal_impulse = row.impulse;
            contacts[f.index].friction_impulse =
                f.u.direction * f.impulse.x + f.v.direction * f.impulse.y;
        }
    }
}
