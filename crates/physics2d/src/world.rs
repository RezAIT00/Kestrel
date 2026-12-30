use crate::{
    Aabb, Body, BodyId, BodyKind, Contact, Error, Joint, JointId, Pose,
    collision::{Collider, collide},
    joint::JointConstraint,
    query::Sweep,
    shape::Face,
    solver::{Constraint, Motion},
};
use glam::Vec2;

// Allow for rounding when adjacent bodies translate by the same amount.
const CONTACT_MARGIN: f32 = 1.0e-5;

/// Defaults target objects of order one metre at 60 Hz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub dt: f32,
    /// Maximum ticks per call to `advance`. Excess whole ticks are dropped.
    pub max_steps: u32,
    pub velocity_iterations: u32,
    pub position_iterations: u32,
    /// Allow a small amount of overlap at rest.
    pub slop: f32,
    /// Maximum positional correction per constraint per iteration, in metres.
    pub max_correction: f32,
    /// Closing speeds below this threshold don't bounce.
    pub restitution_threshold: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dt: 1.0 / 60.0,
            max_steps: 8,
            velocity_iterations: 10,
            position_iterations: 5,
            slop: 0.002,
            max_correction: 0.2,
            restitution_threshold: 1.0,
        }
    }
}

impl Settings {
    fn validate(&self) -> Result<(), Error> {
        if !self.dt.is_finite()
            || self.dt <= 0.0
            || self.max_steps == 0
            || self.velocity_iterations == 0
            || self.position_iterations == 0
            || !self.slop.is_finite()
            || self.slop < 0.0
            || !self.max_correction.is_finite()
            || self.max_correction <= 0.0
            || !self.restitution_threshold.is_finite()
            || self.restitution_threshold < 0.0
        {
            return Err(Error::InvalidSettings);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepReport {
    pub steps: u32,
    /// Fraction of a tick retained for interpolation.
    pub alpha: f32,
    pub dropped_seconds: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Started,
    Stopped,
}

/// Pair transitions in deterministic tick and body-ID order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: EventKind,
    pub a: BodyId,
    pub b: BodyId,
    pub sensor: bool,
}

impl Event {
    fn new(kind: EventKind, c: &Contact) -> Self {
        Self {
            kind,
            a: c.a,
            b: c.b,
            sensor: c.sensor,
        }
    }
}

struct Entry {
    id: BodyId,
    body: Body,
    previous: Pose,
}

impl Entry {
    fn commit(&mut self, m: &Motion) {
        self.previous = self.body.pose();
        self.body.position = m.position;
        self.body.angle = m.angle;
        self.body.velocity = m.velocity;
        self.body.angular_velocity = m.spin;
        self.body.force = Vec2::ZERO;
        self.body.torque = 0.0;
    }
}

#[derive(Clone, Copy)]
struct Proxy {
    bounds: Aabb,
    start: usize,
    end: usize,
    radius: f32,
    sweep: bool,
}

/// Buffers retain their capacity across ticks. Index pairs refer to the dense
/// body array for this tick only, while user-facing contacts use stable IDs.
#[derive(Default)]
struct Scratch {
    motions: Vec<Motion>,
    faces: Vec<Face>,
    proxies: Vec<Proxy>,
    order: Vec<usize>,
    excluded: Vec<[usize; 2]>,
    joint_pairs: Vec<([usize; 2], Joint)>,
    pairs: Vec<[usize; 2]>,
    contacts: Vec<Contact>,
    constraints: Vec<Constraint>,
    joints: Vec<JointConstraint>,
}

impl Scratch {
    fn predict(&mut self, bodies: &[Entry], gravity: Vec2, dt: f32) -> Result<(), Error> {
        self.motions.clear();
        self.proxies.clear();
        self.faces.clear();
        self.order.clear();
        for (i, entry) in bodies.iter().enumerate() {
            let body = &entry.body;
            body.validate()?;
            let m = Motion::predict(body, gravity, dt);
            let mut bounds = body.shape.bounds(m.position, m.rot);
            if !m.finite() || !bounds.is_valid() {
                return Err(Error::NumericalOverflow);
            }
            let start = self.faces.len();
            body.shape.append_faces(m.position, m.rot, &mut self.faces);
            let radius = body.shape.radius();
            let sweep = body.continuous
                && body.kind == BodyKind::Dynamic
                && !body.sensor
                && radius > 0.0
                && body.position.distance_squared(m.position) > (0.5 * radius).powi(2);
            if sweep {
                let extent = Vec2::splat(radius);
                bounds.min = bounds.min.min(body.position - extent);
                bounds.max = bounds.max.max(body.position + extent);
            }
            self.proxies.push(Proxy {
                bounds,
                start,
                end: self.faces.len(),
                radius,
                sweep,
            });
            self.motions.push(m);
            self.order.push(i);
        }
        Ok(())
    }

    fn prepare_joints(
        &mut self,
        bodies: &[Entry],
        joints: &[(JointId, Joint)],
    ) -> Result<(), Error> {
        self.joint_pairs.clear();
        self.excluded.clear();
        for (_, joint) in joints {
            joint.validate()?;
            let a = lookup(bodies, joint.a)?;
            let b = lookup(bodies, joint.b)?;
            if !joint.collide_connected {
                self.excluded.push([a.min(b), a.max(b)]);
            }
            if self.motions[a].inv_mass + self.motions[b].inv_mass > 0.0 {
                self.joint_pairs.push(([a, b], *joint));
            }
        }
        self.excluded.sort_unstable();
        Ok(())
    }

    fn broadphase(&mut self, bodies: &[Entry]) {
        self.pairs.clear();
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for m in &self.motions {
            lo = lo.min(m.position);
            hi = hi.max(m.position);
        }
        let span = hi - lo;
        let axis = usize::from(span.y > span.x);
        let min = |i: usize| self.proxies[i].bounds.min[axis];
        self.order
            .sort_unstable_by(|&a, &b| min(a).total_cmp(&min(b)).then(a.cmp(&b)));
        for (k, &i) in self.order.iter().enumerate() {
            let mut bounds = self.proxies[i].bounds;
            bounds.min -= Vec2::splat(CONTACT_MARGIN);
            bounds.max += Vec2::splat(CONTACT_MARGIN);
            let a = &bodies[i].body;
            for &j in &self.order[k + 1..] {
                if min(j) > bounds.max[axis] {
                    break;
                }
                if !bounds.intersects(self.proxies[j].bounds) {
                    continue;
                }
                let b = &bodies[j].body;
                if !a.layers.interacts(b.layers)
                    || (a.kind == BodyKind::Fixed
                        && b.kind == BodyKind::Fixed
                        && !a.sensor
                        && !b.sensor)
                {
                    continue;
                }
                let pair = [i.min(j), i.max(j)];
                if self.excluded.binary_search(&pair).is_err() {
                    self.pairs.push(pair);
                }
            }
        }
        // A changing sweep axis must not change solver or event order.
        self.pairs.sort_unstable();
    }

    /// Shorten each fast circle's free flight at its first fixed obstacle.
    /// Reusing the progressively shorter segment makes pair order irrelevant.
    fn sweep_circles(&mut self, bodies: &[Entry]) {
        for &[i, j] in &self.pairs {
            let (i, j) = if self.proxies[i].sweep {
                (i, j)
            } else if self.proxies[j].sweep {
                (j, i)
            } else {
                continue;
            };
            let other = &bodies[j];
            if other.body.kind != BodyKind::Fixed || other.body.sensor {
                continue;
            }
            let origin = bodies[i].body.position;
            let d = self.motions[i].position - origin;
            let Some(dir) = d.try_normalize() else {
                continue;
            };
            let radius = self.proxies[i].radius;
            let ray = Sweep {
                origin,
                dir,
                radius,
                length: d.length(),
            };
            let p = self.proxies[j];
            let target = Collider {
                center: self.motions[j].position,
                radius: p.radius,
                faces: &self.faces[p.start..p.end],
            };
            let Some(hit) = ray.hit(other.id, target) else {
                continue;
            };
            let approach = -dir.dot(hit.normal);
            if approach <= 0.0 {
                continue;
            }
            // Keep ordinary shallow contacts for glancing/rolling motion.
            let end = Collider {
                center: self.motions[i].position,
                radius,
                faces: &[],
            };
            if (ray.length - hit.distance) * approach < radius * 0.5
                && collide(end, target, CONTACT_MARGIN).is_some()
            {
                continue;
            }
            self.motions[i].position = if hit.distance == 0.0 {
                origin
            } else {
                hit.point + hit.normal * radius
            };
        }
    }

    fn detect(&mut self, bodies: &[Entry], threshold: f32) {
        self.joints.clear();
        for &(indices, joint) in &self.joint_pairs {
            self.joints
                .push(JointConstraint::new(indices, joint, &self.motions));
        }
        self.contacts.clear();
        self.constraints.clear();
        let collider = |i: usize| {
            let p = self.proxies[i];
            Collider {
                center: self.motions[i].position,
                radius: p.radius,
                faces: &self.faces[p.start..p.end],
            }
        };
        for &[i, j] in &self.pairs {
            let (a, b) = (&bodies[i], &bodies[j]);
            let sensor = a.body.sensor || b.body.sensor;
            let margin = if sensor { 0.0 } else { CONTACT_MARGIN };
            if let Some(m) = collide(collider(i), collider(j), margin) {
                let contact = Contact::new(a.id, b.id, sensor, m);
                if !sensor && self.motions[i].inv_mass + self.motions[j].inv_mass > 0.0 {
                    self.constraints.push(Constraint::new(
                        [i, j],
                        self.contacts.len(),
                        &contact,
                        [&a.body, &b.body],
                        &self.motions,
                        threshold,
                    ));
                }
                self.contacts.push(contact);
            }
        }
    }

    fn solve(
        &mut self,
        bodies: &[Entry],
        previous: &[Contact],
        settings: &Settings,
    ) -> Result<(), Error> {
        let m = &mut self.motions;
        let mut cursor = 0;
        for constraint in &self.constraints {
            constraint.limit_response(m);
            let c = &mut self.contacts[constraint.contact];
            while cursor < previous.len() && previous[cursor].pair() < c.pair() {
                cursor += 1;
            }
            if let Some(old) = previous.get(cursor)
                && old.pair() == c.pair()
            {
                constraint.warm_start(m, c, old);
            }
        }
        for _ in 0..settings.velocity_iterations {
            for j in &mut self.joints {
                j.solve_velocity(m, settings.dt);
            }
            for k in &self.constraints {
                k.solve_velocity(m, &mut self.contacts[k.contact]);
            }
        }
        for (motion, entry) in m.iter_mut().zip(bodies) {
            motion.correct_prediction(&entry.body, settings.dt);
        }
        for _ in 0..settings.position_iterations {
            for j in &self.joints {
                j.solve_position(m, settings.max_correction);
            }
            for k in &self.constraints {
                k.solve_position(m, &self.contacts[k.contact], settings);
            }
        }
        if !m.iter().all(Motion::finite)
            || self.contacts.iter().any(|c| {
                !c.normal.is_finite()
                    || c.points().iter().any(|p| {
                        !p.position.is_finite()
                            || !p.penetration.is_finite()
                            || !p.normal_impulse.is_finite()
                            || !p.tangent_impulse.is_finite()
                    })
            })
        {
            return Err(Error::NumericalOverflow);
        }
        Ok(())
    }
}

fn lookup(bodies: &[Entry], id: BodyId) -> Result<usize, Error> {
    bodies
        .binary_search_by_key(&id, |e| e.id)
        .map_err(|_| Error::UnknownBody(id))
}

/// Headless simulation world. Bodies and joints iterate in insertion order.
pub struct World {
    pub gravity: Vec2,
    pub settings: Settings,
    bodies: Vec<Entry>,
    joints: Vec<(JointId, Joint)>,
    next_id: u64,
    accumulator: f64,
    contacts: Vec<Contact>,
    events: Vec<Event>,
    scratch: Scratch,
}

impl Default for World {
    fn default() -> Self {
        Self::new(Vec2::new(0.0, 9.81))
    }
}

impl World {
    pub fn new(gravity: Vec2) -> Self {
        Self {
            gravity,
            settings: Settings::default(),
            bodies: Vec::new(),
            joints: Vec::new(),
            next_id: 0,
            accumulator: 0.0,
            contacts: Vec::new(),
            events: Vec::new(),
            scratch: Scratch::default(),
        }
    }

    fn allocate(&mut self) -> Result<u64, Error> {
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or(Error::NumericalOverflow)?;
        Ok(self.next_id)
    }

    pub fn insert(&mut self, body: Body) -> Result<BodyId, Error> {
        body.validate()?;
        let id = BodyId(self.allocate()?);
        self.bodies.push(Entry {
            id,
            previous: body.pose(),
            body,
        });
        Ok(id)
    }

    pub fn body(&self, id: BodyId) -> Option<&Body> {
        Some(&self.bodies[lookup(&self.bodies, id).ok()?].body)
    }

    pub fn body_mut(&mut self, id: BodyId) -> Option<&mut Body> {
        let i = lookup(&self.bodies, id).ok()?;
        Some(&mut self.bodies[i].body)
    }

    pub fn bodies(&self) -> impl ExactSizeIterator<Item = (BodyId, &Body)> {
        self.bodies.iter().map(|e| (e.id, &e.body))
    }

    /// Interpolated previous-to-current pose for rendering after `advance`.
    pub fn interpolated(&self, id: BodyId, alpha: f32) -> Option<Pose> {
        let e = &self.bodies[lookup(&self.bodies, id).ok()?];
        let t = alpha.clamp(0.0, 1.0);
        Some(Pose {
            position: e.previous.position.lerp(e.body.position, t),
            angle: e.previous.angle + (e.body.angle - e.previous.angle) * t,
        })
    }

    /// Also removes attached joints and emits Stopped for active pairs.
    pub fn remove(&mut self, id: BodyId) -> Option<Body> {
        let i = lookup(&self.bodies, id).ok()?;
        self.joints.retain(|(_, j)| j.a != id && j.b != id);
        self.contacts.retain(|c| {
            if c.a == id || c.b == id {
                self.events.push(Event::new(EventKind::Stopped, c));
                false
            } else {
                true
            }
        });
        Some(self.bodies.remove(i).body)
    }

    pub fn add_joint(&mut self, joint: Joint) -> Result<JointId, Error> {
        joint.validate()?;
        lookup(&self.bodies, joint.a)?;
        lookup(&self.bodies, joint.b)?;
        let id = JointId(self.allocate()?);
        self.joints.push((id, joint));
        Ok(id)
    }

    pub fn joints(&self) -> impl ExactSizeIterator<Item = (JointId, &Joint)> {
        self.joints.iter().map(|&(id, ref j)| (id, j))
    }

    pub fn joint_mut(&mut self, id: JointId) -> Option<&mut Joint> {
        let i = self.joints.binary_search_by_key(&id, |j| j.0).ok()?;
        Some(&mut self.joints[i].1)
    }

    pub fn remove_joint(&mut self, id: JointId) -> Option<Joint> {
        let i = self.joints.binary_search_by_key(&id, |j| j.0).ok()?;
        Some(self.joints.remove(i).1)
    }

    /// Manifolds from the most recent successful tick, including sensors.
    pub fn contacts(&self) -> &[Contact] {
        &self.contacts
    }

    /// Transitions accumulate across substeps until drained.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    pub fn drain_events(&mut self) -> impl Iterator<Item = Event> + '_ {
        self.events.drain(..)
    }

    fn transitions(&mut self) {
        let mut prior = self.contacts.iter().peekable();
        for c in &self.scratch.contacts {
            while let Some(old) = prior.next_if(|p| p.pair() < c.pair()) {
                self.events.push(Event::new(EventKind::Stopped, old));
            }
            if let Some(old) = prior.next_if(|p| p.pair() == c.pair()) {
                if old.sensor == c.sensor {
                    continue;
                }
                self.events.push(Event::new(EventKind::Stopped, old));
            }
            self.events.push(Event::new(EventKind::Started, c));
        }
        self.events
            .extend(prior.map(|old| Event::new(EventKind::Stopped, old)));
        std::mem::swap(&mut self.contacts, &mut self.scratch.contacts);
    }

    /// Advance exactly one fixed tick. Does not touch the frame accumulator.
    /// A failed tick leaves bodies, contacts, events and forces unchanged.
    pub fn step(&mut self) -> Result<(), Error> {
        self.settings.validate()?;
        if !self.gravity.is_finite() {
            return Err(Error::InvalidSettings);
        }
        let s = &mut self.scratch;
        s.predict(&self.bodies, self.gravity, self.settings.dt)?;
        s.prepare_joints(&self.bodies, &self.joints)?;
        s.broadphase(&self.bodies);
        if s.proxies.iter().any(|p| p.sweep) {
            s.sweep_circles(&self.bodies);
        }
        s.detect(&self.bodies, self.settings.restitution_threshold);
        s.solve(&self.bodies, &self.contacts, &self.settings)?;
        for (entry, m) in self.bodies.iter_mut().zip(&s.motions) {
            entry.commit(m);
        }
        self.transitions();
        Ok(())
    }

    /// Accumulate wall time in seconds. Whole ticks above the catch-up budget
    /// are dropped, preserving the fractional remainder. Each tick commits
    /// independently. On failure, unsimulated time stays in the accumulator.
    pub fn advance(&mut self, elapsed: f32) -> Result<StepReport, Error> {
        self.settings.validate()?;
        if !elapsed.is_finite() || elapsed < 0.0 {
            return Err(Error::InvalidTime);
        }
        let dt = f64::from(self.settings.dt);
        self.accumulator += f64::from(elapsed);
        // A one-second f32 frame is very slightly shorter than 60 copies
        // of f32(1/60). Snap only within the input's rounding uncertainty.
        let ticks = self.accumulator / dt;
        let nearest = ticks.round();
        if nearest >= 1.0 && (ticks - nearest).abs() <= f64::from(f32::EPSILON) * ticks.min(256.0) {
            self.accumulator = nearest * dt;
        }
        let mut steps = 0;
        while self.accumulator >= dt && steps < self.settings.max_steps {
            self.step()?;
            self.accumulator -= dt;
            steps += 1;
        }
        let remainder = self.accumulator % dt;
        let dropped_seconds = (self.accumulator - remainder) as f32;
        self.accumulator = remainder;
        Ok(StepReport {
            steps,
            alpha: (remainder / dt) as f32,
            dropped_seconds,
        })
    }
}
