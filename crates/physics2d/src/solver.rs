use crate::{Body, BodyKind, Contact, Settings};
use glam::{Mat2, Vec2};

/// Hot state is kept dense and separate from material, geometry and game data.
/// A failed tick can discard this whole buffer without touching the world.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Motion {
    pub position: Vec2,
    pub angle: f32,
    pub rot: Vec2,
    pub velocity: Vec2,
    pub spin: f32,
    pub inv_mass: f32,
    pub inv_i: f32,
    response_time: f32,
}

impl Motion {
    pub fn predict(body: &Body, gravity: Vec2, dt: f32) -> Self {
        let inv_mass = body.inverse_mass();
        let inv_i = body.inverse_inertia();
        let mut velocity = body.velocity;
        let mut spin = body.angular_velocity;
        match body.kind {
            BodyKind::Fixed => {
                velocity = Vec2::ZERO;
                spin = 0.0;
            }
            BodyKind::Kinematic => (),
            BodyKind::Dynamic => {
                velocity += (gravity * body.gravity_scale + body.force * inv_mass) * dt;
                spin += body.torque * inv_i * dt;
                velocity /= 1.0 + body.linear_damping * dt;
                spin /= 1.0 + body.angular_damping * dt;
            }
        }
        if body.lock_rotation {
            spin = 0.0;
        }
        let angle = body.angle + spin * dt;
        Self {
            position: body.position + velocity * dt,
            angle,
            rot: Vec2::from_angle(angle),
            velocity,
            spin,
            inv_mass,
            inv_i,
            response_time: dt,
        }
    }

    /// Integrate with the solved velocity over the part of the tick after
    /// impact. Resting contacts get the full tick, so static friction cancels
    /// tangential acceleration without allowing a small slide every frame.
    pub fn correct_prediction(&mut self, body: &Body, dt: f32) {
        if body.kind != BodyKind::Dynamic {
            return;
        }
        let fraction = self.response_time / dt;
        let solved = body.position + self.velocity * dt;
        self.position += (solved - self.position) * fraction;
        let angle = body.angle + self.spin * dt;
        if angle != self.angle {
            self.angle += (angle - self.angle) * fraction;
            self.rot = Vec2::from_angle(self.angle);
        }
    }

    pub fn finite(&self) -> bool {
        self.position.is_finite()
            && self.angle.is_finite()
            && self.velocity.is_finite()
            && self.spin.is_finite()
    }

    pub fn velocity_at(&self, arm: Vec2) -> Vec2 {
        self.velocity + arm.perp() * self.spin
    }

    pub fn impulse(&mut self, p: Vec2, arm: Vec2) {
        self.velocity += p * self.inv_mass;
        self.spin += self.inv_i * arm.perp_dot(p);
    }

    pub fn shift(&mut self, p: Vec2, arm: Vec2) {
        self.position += p * self.inv_mass;
        let turn = self.inv_i * arm.perp_dot(p);
        if turn != 0.0 {
            self.angle += turn;
            self.rot = Vec2::from_angle(self.angle);
        }
    }
}

pub(crate) fn pair(m: &mut [Motion], indices: [usize; 2]) -> (&mut Motion, &mut Motion) {
    let [a, b] = m
        .get_disjoint_mut(indices)
        .expect("distinct live endpoints");
    (a, b)
}

#[derive(Clone, Copy, Default)]
struct Anchors {
    ra: Vec2,
    rb: Vec2,
}

impl Anchors {
    fn relative(self, a: &Motion, b: &Motion) -> Vec2 {
        b.velocity_at(self.rb) - a.velocity_at(self.ra)
    }

    fn apply(self, a: &mut Motion, b: &mut Motion, p: Vec2) {
        a.impulse(-p, self.ra);
        b.impulse(p, self.rb);
    }

    fn effective_k(self, a: &Motion, b: &Motion, axis: Vec2) -> f32 {
        a.inv_mass
            + b.inv_mass
            + a.inv_i * self.ra.perp_dot(axis).powi(2)
            + b.inv_i * self.rb.perp_dot(axis).powi(2)
    }
}

#[derive(Clone, Copy, Default)]
struct PointConstraint {
    arms: Anchors,
    local: Anchors,
    normal_mass: f32,
    tangent_mass: f32,
    bounce: f32,
}

/// A two-point manifold is solved as a tiny complementarity problem. Solving
/// both ends of a flat patch together prevents spurious angular impulses.
struct Block {
    k: Mat2,
    inverse: Mat2,
}

impl Block {
    fn new(a: &Motion, b: &Motion, arms: [Anchors; 2], n: Vec2) -> Option<Self> {
        let [p, q] = arms;
        let x = p.effective_k(a, b, n);
        let y = q.effective_k(a, b, n);
        let xy = a.inv_mass
            + b.inv_mass
            + a.inv_i * p.ra.perp_dot(n) * q.ra.perp_dot(n)
            + b.inv_i * p.rb.perp_dot(n) * q.rb.perp_dot(n);
        let k = Mat2::from_cols(Vec2::new(x, xy), Vec2::new(xy, y));
        // Degenerate patches and rotation-locked pairs use scalar PGS.
        (k.determinant() > 1.0e-4 * x * y).then(|| Self {
            k,
            inverse: k.inverse(),
        })
    }

    fn solve(&self, rhs: Vec2) -> Vec2 {
        let both = self.inverse * rhs;
        if both.cmpge(Vec2::ZERO).all() {
            return both;
        }
        let x = rhs.x / self.k.x_axis.x;
        if x >= 0.0 && self.k.x_axis.y * x >= rhs.y {
            return Vec2::new(x, 0.0);
        }
        Vec2::new(0.0, (rhs.y / self.k.y_axis.y).max(0.0))
    }
}

pub(crate) struct Constraint {
    pub contact: usize,
    indices: [usize; 2],
    friction: f32,
    points: [PointConstraint; 2],
    block: Option<Block>,
    response_time: f32,
}

impl Constraint {
    pub fn new(
        indices: [usize; 2],
        contact: usize,
        c: &Contact,
        bodies: [&Body; 2],
        m: &[Motion],
        threshold: f32,
    ) -> Self {
        let (a, b) = (&m[indices[0]], &m[indices[1]]);
        let n = c.normal;
        let [ba, bb] = bodies;
        let friction = ba.friction.sqrt() * bb.friction.sqrt();
        let restitution = ba.restitution.max(bb.restitution);
        let mut points = [PointConstraint::default(); 2];
        let mut response_time = 0.0_f32;
        for (p, cp) in points.iter_mut().zip(c.points()) {
            let arms = Anchors {
                ra: cp.position - a.position,
                rb: cp.position - b.position,
            };
            let offset = n * (0.5 * cp.penetration);
            let local = Anchors {
                ra: Vec2::new(a.rot.x, -a.rot.y).rotate(arms.ra + offset),
                rb: Vec2::new(b.rot.x, -b.rot.y).rotate(arms.rb - offset),
            };
            let speed = arms.relative(a, b).dot(n);
            // Linearize approach at each surface point. If the gap closed
            // partway through this tick, preserve the incoming free flight.
            let duration = if speed < 0.0 {
                cp.penetration / -speed
            } else {
                f32::INFINITY
            };
            response_time = response_time.max(duration);
            *p = PointConstraint {
                arms,
                local,
                normal_mass: arms.effective_k(a, b, n).recip(),
                tangent_mass: arms.effective_k(a, b, n.perp()).recip(),
                bounce: if speed < -threshold {
                    -restitution * speed
                } else {
                    0.0
                },
            };
        }
        let block = if c.count == 2 {
            Block::new(a, b, points.map(|p| p.arms), n)
        } else {
            None
        };
        Self {
            indices,
            contact,
            friction,
            points,
            block,
            response_time,
        }
    }

    pub fn limit_response(&self, m: &mut [Motion]) {
        for i in self.indices {
            m[i].response_time = m[i].response_time.min(self.response_time);
        }
    }

    pub fn warm_start(&self, m: &mut [Motion], c: &mut Contact, previous: &Contact) {
        if previous.sensor || previous.normal.dot(c.normal) < 0.98 {
            return;
        }
        let (a, b) = pair(m, self.indices);
        let mut taken = [false; 2];
        for (p, cp) in self.points.iter().zip(&mut c.points[..c.count]) {
            let nearest = previous
                .points()
                .iter()
                .enumerate()
                .filter(|(i, _)| !taken[*i])
                .map(|(i, old)| (i, cp.position.distance_squared(old.position)))
                .min_by(|x, y| x.1.total_cmp(&y.1));
            if let Some((i, d)) = nearest
                && d <= 0.05 * 0.05
            {
                taken[i] = true;
                let old = previous.points[i];
                cp.normal_impulse = old.normal_impulse;
                cp.tangent_impulse = old.tangent_impulse;
                p.arms.apply(
                    a,
                    b,
                    c.normal * cp.normal_impulse + c.normal.perp() * cp.tangent_impulse,
                );
            }
        }
    }

    pub fn solve_velocity(&self, m: &mut [Motion], c: &mut Contact) {
        let (a, b) = pair(m, self.indices);
        let n = c.normal;
        let points = &mut c.points[..c.count];
        if let Some(block) = &self.block {
            let old = Vec2::new(points[0].normal_impulse, points[1].normal_impulse);
            let rhs = self.points.map(|p| p.bounce - p.arms.relative(a, b).dot(n));
            let next = block.solve(Vec2::from_array(rhs) + block.k * old);
            for i in 0..2 {
                self.points[i].arms.apply(a, b, n * (next[i] - old[i]));
                points[i].normal_impulse = next[i];
            }
        } else {
            for (cp, p) in points.iter_mut().zip(&self.points) {
                let change = (p.bounce - p.arms.relative(a, b).dot(n)) * p.normal_mass;
                let old = cp.normal_impulse;
                cp.normal_impulse = (old + change).max(0.0);
                p.arms.apply(a, b, n * (cp.normal_impulse - old));
            }
        }
        for (cp, p) in points.iter_mut().zip(&self.points) {
            let change = -p.arms.relative(a, b).dot(n.perp()) * p.tangent_mass;
            let bound = self.friction * cp.normal_impulse;
            let old = cp.tangent_impulse;
            cp.tangent_impulse = (old + change).max(-bound).min(bound);
            p.arms.apply(a, b, n.perp() * (cp.tangent_impulse - old));
        }
    }

    pub fn solve_position(&self, m: &mut [Motion], c: &Contact, settings: &Settings) {
        let (a, b) = pair(m, self.indices);
        let n = c.normal;
        let mut arms = [Anchors::default(); 2];
        let mut rhs = Vec2::ZERO;
        for i in 0..c.count {
            let local = self.points[i].local;
            let ra = a.rot.rotate(local.ra);
            let rb = b.rot.rotate(local.rb);
            arms[i] = Anchors { ra, rb };
            let depth = (a.position - b.position + ra - rb).dot(n);
            rhs[i] = (0.5 * (depth - settings.slop)).clamp(0.0, settings.max_correction);
        }
        if rhs == Vec2::ZERO {
            return;
        }
        if c.count == 2
            && let Some(block) = Block::new(a, b, arms, n)
        {
            let correction = block.solve(rhs);
            for i in 0..2 {
                a.shift(-n * correction[i], arms[i].ra);
                b.shift(n * correction[i], arms[i].rb);
            }
        } else {
            // Collinear constraints (e.g. both rotations locked) need only
            // one correction, otherwise the same translation is counted twice.
            let i = usize::from(rhs.y > rhs.x);
            let correction = n * (rhs[i] / arms[i].effective_k(a, b, n));
            a.shift(-correction, arms[i].ra);
            b.shift(correction, arms[i].rb);
        }
    }
}
