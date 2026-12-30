use crate::{
    Body, BodyId, BodyKind, Joint, JointId, PhysicsError,
    collision::{Bounds, Geometry},
    sleep::{Sleep, SleepSettings},
    solver::{self, Constraint, State},
};
use glam::Vec3;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Tick length used by World::advance, in seconds.
    pub fixed_dt: f32,
    pub max_substeps: u32,
    pub velocity_iterations: u32,
    pub position_iterations: u32,
    pub contact_slop: f32,
    /// Relative approach speed below which collisions are inelastic.
    pub restitution_threshold: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            fixed_dt: 1.0 / 60.0,
            max_substeps: 8,
            velocity_iterations: 16,
            position_iterations: 12,
            contact_slop: 0.001,
            restitution_threshold: 1.0,
        }
    }
}

impl Settings {
    fn validate(&self) -> Result<(), PhysicsError> {
        if !self.fixed_dt.is_finite()
            || self.fixed_dt <= 0.0
            || self.max_substeps == 0
            || self.velocity_iterations == 0
            || self.position_iterations == 0
            || !self.contact_slop.is_finite()
            || self.contact_slop < 0.0
            || !self.restitution_threshold.is_finite()
            || self.restitution_threshold < 0.0
        {
            return Err(PhysicsError::InvalidSettings);
        }
        Ok(())
    }
}

/// Witness from the predicted, pre-correction poses. Impulses act on body B.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub a: BodyId,
    pub b: BodyId,
    pub point: Vec3,
    /// Unit vector from A toward B.
    pub normal: Vec3,
    pub penetration: f32,
    pub is_sensor: bool,
    pub normal_impulse: f32,
    pub friction_impulse: Vec3,
}

impl Contact {
    fn pair(self) -> (BodyId, BodyId) {
        (self.a, self.b)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Started,
    Stopped,
}

/// One transition per pair, independent of contact point count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CollisionEvent {
    pub a: BodyId,
    pub b: BodyId,
    pub kind: EventKind,
    pub is_sensor: bool,
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct StepStats {
    pub steps: u32,
    /// Filtered broad-phase candidates over all executed ticks.
    pub candidate_pairs: usize,
    /// Total number of contact points, including sensors, over all ticks.
    pub contacts: usize,
    /// Whole ticks discarded by the catch-up limit, in seconds.
    pub dropped_seconds: f32,
}

#[derive(Debug, Default)]
struct Scratch {
    states: Vec<State>,
    geometries: Vec<Geometry>,
    finite: Vec<(usize, Bounds)>,
    planes: Vec<usize>,
    pairs: Vec<[usize; 2]>,
    excluded: HashSet<(BodyId, BodyId)>,
    rows: Vec<Constraint>,
    contacts: Vec<Contact>,
    merged: Vec<Contact>,
    edges: Vec<[usize; 2]>,
}

/// A headless, single-threaded 3D simulation. Handles are local to this world.
#[derive(Debug)]
pub struct World {
    pub gravity: Vec3,
    pub settings: Settings,
    bodies: Vec<(BodyId, Body)>,
    indices: HashMap<BodyId, usize>,
    joints: Vec<(JointId, Joint)>,
    next_body: u64,
    next_joint: u64,
    accumulator: f64,
    last_dt: f32,
    contacts: Vec<Contact>,
    events: Vec<CollisionEvent>,
    scratch: Scratch,
    sleep: Sleep,
    loads_dirty: bool,
}

impl Default for World {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            settings: Settings::default(),
            bodies: Vec::new(),
            indices: HashMap::new(),
            joints: Vec::new(),
            next_body: 0,
            next_joint: 0,
            accumulator: 0.0,
            last_dt: 0.0,
            contacts: Vec::new(),
            events: Vec::new(),
            scratch: Scratch::default(),
            sleep: Sleep::default(),
            loads_dirty: false,
        }
    }
}

impl World {
    pub fn new() -> Self {
        Self::default()
    }

    /// Enable island sleeping with the given thresholds, or pass None to
    /// restore fully active simulation. Changing mode wakes every body.
    pub fn set_sleeping(&mut self, mode: Option<SleepSettings>) -> Result<(), PhysicsError> {
        if let Some(config) = mode {
            config.validate()?;
        }
        self.sleep.configure(mode, self.bodies.len());
        Ok(())
    }

    pub fn sleep_settings(&self) -> Option<SleepSettings> {
        self.sleep.config
    }

    pub fn sleeping_count(&self) -> usize {
        self.sleep.count
    }

    pub fn is_sleeping(&self, id: BodyId) -> bool {
        self.indices.get(&id).is_some_and(|&i| self.sleep.asleep(i))
    }

    /// Wake a dynamic body's entire island immediately. Returns true when a
    /// sleeping island was activated.
    pub fn wake_up(&mut self, id: BodyId) -> bool {
        self.indices.get(&id).is_some_and(|&i| self.sleep.wake(i))
    }

    pub fn add_body(&mut self, mut body: Body) -> Result<BodyId, PhysicsError> {
        body.validate()?;
        body.rotation = body.rotation.normalize();
        let id = BodyId(self.next_body);
        self.next_body = self
            .next_body
            .checked_add(1)
            .ok_or(PhysicsError::NumericalOverflow)?;
        self.indices.insert(id, self.bodies.len());
        self.bodies.push((id, body));
        self.sleep.insert();
        self.loads_dirty = true;
        Ok(id)
    }

    pub fn body(&self, id: BodyId) -> Option<&Body> {
        self.indices.get(&id).map(|&i| &self.bodies[i].1)
    }

    pub fn body_mut(&mut self, id: BodyId) -> Option<&mut Body> {
        let i = *self.indices.get(&id)?;
        self.loads_dirty = true;
        // The old support may be moved away or lose its collision mask.
        // Wake its dependents before returning an unrestricted mutable borrow.
        if self.sleep.config.is_some() && self.bodies[i].1.kind != BodyKind::Dynamic {
            for c in &self.contacts {
                if !c.is_sensor && (c.a == id || c.b == id) {
                    self.sleep
                        .wake(self.indices[&if c.a == id { c.b } else { c.a }]);
                }
            }
            for (_, joint) in &self.joints {
                if joint.a == id || joint.b == id {
                    self.sleep
                        .wake(self.indices[&if joint.a == id { joint.b } else { joint.a }]);
                }
            }
        }
        self.sleep.edit(i);
        Some(&mut self.bodies[i].1)
    }

    pub fn bodies(&self) -> impl ExactSizeIterator<Item = (BodyId, &Body)> {
        self.bodies.iter().map(|(id, b)| (*id, b))
    }

    /// Also removes connected joints and purges contact/event history for this body.
    pub fn remove_body(&mut self, id: BodyId) -> Option<Body> {
        let i = self.indices.remove(&id)?;
        let (_, body) = self.bodies.swap_remove(i);
        self.sleep.configure(self.sleep.config, self.bodies.len());
        if i < self.bodies.len() {
            self.indices.insert(self.bodies[i].0, i);
        }
        self.joints.retain(|(_, j)| j.a != id && j.b != id);
        self.contacts.retain(|c| c.a != id && c.b != id);
        self.events.retain(|e| e.a != id && e.b != id);
        Some(body)
    }

    pub fn add_joint(&mut self, joint: Joint) -> Result<JointId, PhysicsError> {
        joint.validate()?;
        for id in [joint.a, joint.b] {
            if !self.indices.contains_key(&id) {
                return Err(PhysicsError::MissingBody(id));
            }
        }
        let id = JointId(self.next_joint);
        self.next_joint = self
            .next_joint
            .checked_add(1)
            .ok_or(PhysicsError::NumericalOverflow)?;
        self.wake_up(joint.a);
        self.wake_up(joint.b);
        self.joints.push((id, joint));
        Ok(id)
    }

    pub fn joints(&self) -> impl ExactSizeIterator<Item = (JointId, &Joint)> {
        self.joints.iter().map(|(id, j)| (*id, j))
    }

    pub fn remove_joint(&mut self, id: JointId) -> Option<Joint> {
        let i = self.joints.iter().position(|(key, _)| *key == id)?;
        let joint = self.joints.remove(i).1;
        self.wake_up(joint.a);
        self.wake_up(joint.b);
        Some(joint)
    }

    /// Contacts in the latest completed tick, in ascending handle-pair order.
    pub fn contacts(&self) -> &[Contact] {
        &self.contacts
    }

    /// All transitions from the last step or advance, in tick order.
    pub fn events(&self) -> &[CollisionEvent] {
        &self.events
    }

    /// Remaining fraction of an advance tick, for render interpolation.
    pub fn interpolation_alpha(&self) -> f32 {
        (self.accumulator / self.settings.fixed_dt as f64) as f32
    }

    /// Execute a single tick. Use a constant dt. Does not change the accumulator.
    pub fn step(&mut self, dt: f32) -> Result<StepStats, PhysicsError> {
        if !dt.is_finite() || dt <= 0.0 {
            return Err(PhysicsError::InvalidTime);
        }
        self.validate()?;
        let mut stats = StepStats::default();
        self.tick(dt, &mut stats)?;
        self.clear_forces();
        Ok(stats)
    }

    /// Accumulate frame time, retaining a fractional tick and bounding catch-up work.
    /// Loads persist across all ticks of this call, or until a tick runs.
    pub fn advance(&mut self, elapsed: f32) -> Result<StepStats, PhysicsError> {
        if !elapsed.is_finite() || elapsed < 0.0 {
            return Err(PhysicsError::InvalidTime);
        }
        self.validate()?;
        let dt = self.settings.fixed_dt;
        let interval = f64::from(dt);
        let total = self.accumulator + f64::from(elapsed);
        let mut ticks = (total / interval).floor();
        let mut remainder = total % interval;
        // A rounded f32 tick (e.g. 1/60) can make one second just shy of
        // sixty ticks. Snap only within the precision of the frame input.
        if interval - remainder <= (f64::from(f32::EPSILON) * total).min(interval * 1e-5) {
            ticks += 1.0;
            remainder = 0.0;
        }
        let steps = (ticks as u32).min(self.settings.max_substeps);
        let mut stats = StepStats::default();
        if steps == 0 {
            self.events.clear();
        }
        for _ in 0..steps {
            self.tick(dt, &mut stats)?;
        }
        self.accumulator = remainder;
        stats.dropped_seconds = ((ticks - f64::from(steps)) * interval) as f32;
        if steps > 0 {
            self.clear_forces();
        }
        Ok(stats)
    }

    fn clear_forces(&mut self) {
        if !self.loads_dirty {
            return;
        }
        for (_, b) in &mut self.bodies {
            b.clear_forces();
        }
        self.loads_dirty = false;
    }

    fn validate(&self) -> Result<(), PhysicsError> {
        if !self.gravity.is_finite() {
            return Err(PhysicsError::InvalidSettings);
        }
        self.settings.validate()
    }

    fn tick(&mut self, dt: f32, stats: &mut StepStats) -> Result<(), PhysicsError> {
        if self.sleep.begin(self.gravity, &self.settings, dt) {
            if stats.steps == 0 {
                self.events.clear();
            }
            stats.steps += 1;
            stats.contacts += self.contacts.len();
            return Ok(());
        }
        let s = &mut self.scratch;
        s.rows.clear();
        s.contacts.clear();
        s.edges.clear();
        s.excluded.clear();
        for (_, joint) in &self.joints {
            if !joint.collide_connected {
                s.excluded
                    .insert((joint.a.min(joint.b), joint.a.max(joint.b)));
            }
        }
        let mut pass = 0;
        loop {
            s.states.clear();
            s.geometries.clear();
            for (i, (_, body)) in self.bodies.iter().enumerate() {
                let state = if self.sleep.asleep(i) {
                    State::resting(body)
                } else {
                    State::predict(body, dt, self.gravity)?
                };
                s.geometries
                    .push(Geometry::new(body.shape, state.position, state.rotation));
                s.states.push(state);
            }
            for (i, (_, body)) in self.bodies.iter().enumerate() {
                if body.continuous && !self.sleep.asleep(i) {
                    let state = &mut s.states[i];
                    crate::sweep::clamp_to_hit(i, &self.bodies, &s.geometries, state, &s.excluded);
                    s.geometries[i] = Geometry::new(body.shape, state.position, state.rotation);
                }
            }
            s.broad_phase(&self.bodies)?;
            if self.sleep.count == 0 {
                break;
            }
            let mut woke = false;
            for (_, joint) in &self.joints {
                if let Some(i) = self.sleep.wake_candidate(
                    [self.indices[&joint.a], self.indices[&joint.b]],
                    &self.bodies,
                ) {
                    woke |= self.sleep.wake(i);
                }
            }
            for &[a, b] in &s.pairs {
                if !self.bodies[a].1.is_sensor
                    && !self.bodies[b].1.is_sensor
                    && let Some(i) = self.sleep.wake_candidate([a, b], &self.bodies)
                    && !s.geometries[a].collide(s.geometries[b]).points().is_empty()
                {
                    woke |= self.sleep.wake(i);
                }
            }
            if !woke {
                break;
            }
            // Predict newly awake bodies with gravity in this same tick.
            // Bound work even in a chain of touching independent islands.
            pass += 1;
            if pass >= 2 {
                self.sleep.invalidate();
            }
        }
        for (_, joint) in &self.joints {
            let pair = [self.indices[&joint.a], self.indices[&joint.b]];
            if self.sleep.asleep(pair[0]) || self.sleep.asleep(pair[1]) {
                continue;
            }
            if self.sleep.config.is_some() {
                s.edges.push(pair);
            }
            Constraint::joint_rows(&mut s.rows, &s.states, pair, joint);
        }
        let scale = if self.last_dt > 0.0 {
            (dt / self.last_dt).min(2.0)
        } else {
            0.0
        };
        let mut previous = self.contacts.as_slice();
        for &[i, j] in &s.pairs {
            let (a, first) = &self.bodies[i];
            let (b, second) = &self.bodies[j];
            let sensor = first.is_sensor || second.is_sensor;
            if !sensor && (self.sleep.asleep(i) || self.sleep.asleep(j)) {
                continue;
            }
            let patch = s.geometries[i].collide(s.geometries[j]);
            if patch.points().is_empty() {
                continue;
            }
            if !sensor && self.sleep.config.is_some() {
                s.edges.push([i, j]);
            }
            let materials = (
                first.friction.sqrt() * second.friction.sqrt(),
                first.restitution.max(second.restitution),
            );
            let key = (*a, *b);
            while previous.first().is_some_and(|c| c.pair() < key) {
                previous = &previous[1..];
            }
            let mut used = 0u8;
            for point in patch.points() {
                if !point.depth.is_finite()
                    || !point.position.is_finite()
                    || !patch.normal.is_finite()
                {
                    return Err(PhysicsError::NumericalOverflow);
                }
                let mut contact = Contact {
                    a: *a,
                    b: *b,
                    point: point.position,
                    normal: patch.normal,
                    penetration: point.depth,
                    normal_impulse: 0.0,
                    friction_impulse: Vec3::ZERO,
                    is_sensor: sensor,
                };
                if !sensor {
                    // Match a previous witness at most once, even as polygons change size.
                    let mut limit = 0.04 * 0.04;
                    let mut matched = 0;
                    for (k, old) in previous.iter().take_while(|c| c.pair() == key).enumerate() {
                        let d = old.point.distance_squared(contact.point);
                        if used & (1 << k) == 0
                            && d < limit
                            && old.normal.dot(contact.normal) > 0.98
                        {
                            limit = d;
                            matched = 1 << k;
                            contact.normal_impulse = old.normal_impulse * scale;
                            contact.friction_impulse = old.friction_impulse * scale;
                        }
                    }
                    used |= matched;
                    s.rows.push(Constraint::contact(
                        &s.states,
                        [i, j],
                        &contact,
                        s.contacts.len(),
                        materials,
                        &self.settings,
                    ));
                }
                s.contacts.push(contact);
            }
        }
        solver::solve(&mut s.states, &mut s.rows, &mut s.contacts, &self.settings);
        for state in &mut s.states {
            state.finish()?;
        }
        for (state, (_, body)) in s.states.iter().zip(&mut self.bodies) {
            state.write(body);
        }
        if self.sleep.count > 0 {
            // Retain frozen solid contacts in global handle order. Sensors
            // always use this tick's geometry, even on a sleeping body.
            s.merged.clear();
            let mut live = s.contacts.as_slice();
            for c in &self.contacts {
                if c.is_sensor
                    || !(self.sleep.asleep(self.indices[&c.a])
                        || self.sleep.asleep(self.indices[&c.b]))
                {
                    continue;
                }
                while live.first().is_some_and(|next| next.pair() < c.pair()) {
                    s.merged.push(live[0]);
                    live = &live[1..];
                }
                s.merged.push(*c);
            }
            s.merged.extend_from_slice(live);
            std::mem::swap(&mut s.contacts, &mut s.merged);
        }
        self.sleep.finish(&mut self.bodies, &s.edges, dt);
        if stats.steps == 0 {
            self.events.clear();
        }
        transitions(&self.contacts, &s.contacts, &mut self.events);
        std::mem::swap(&mut self.contacts, &mut s.contacts);
        self.last_dt = dt;
        stats.steps += 1;
        stats.candidate_pairs += s.pairs.len();
        stats.contacts += self.contacts.len();
        Ok(())
    }
}

impl Scratch {
    fn broad_phase(&mut self, bodies: &[(BodyId, Body)]) -> Result<(), PhysicsError> {
        self.pairs.clear();
        self.finite.clear();
        self.planes.clear();
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for (i, &shape) in self.geometries.iter().enumerate() {
            if let Some(bounds) = shape.bounds() {
                if !bounds.min.is_finite() || !bounds.max.is_finite() {
                    return Err(PhysicsError::NumericalOverflow);
                }
                let center = self.states[i].position;
                min = min.min(center);
                max = max.max(center);
                self.finite.push((i, bounds));
            } else {
                self.planes.push(i);
            }
        }
        // Sweep along the widest center distribution. Infinite half-spaces
        // have no sortable interval and are checked separately.
        let axis = (max - min).max_position();
        self.finite
            .sort_unstable_by(|a, b| a.1.min[axis].total_cmp(&b.1.min[axis]).then(a.0.cmp(&b.0)));
        let mut candidate = |mut i: usize, mut j: usize| {
            if bodies[i].0 > bodies[j].0 {
                std::mem::swap(&mut i, &mut j);
            }
            let (id_a, a) = &bodies[i];
            let (id_b, b) = &bodies[j];
            if a.mask & b.group == 0
                || b.mask & a.group == 0
                || (a.kind != BodyKind::Dynamic
                    && b.kind != BodyKind::Dynamic
                    && !a.is_sensor
                    && !b.is_sensor)
                || self.excluded.contains(&(*id_a, *id_b))
            {
                return;
            }
            self.pairs.push([i, j]);
        };
        for (k, &(i, a)) in self.finite.iter().enumerate() {
            for &(j, b) in &self.finite[k + 1..] {
                if b.min[axis] > a.max[axis] {
                    break;
                }
                if a.overlaps(b) {
                    candidate(i, j);
                }
            }
            for &j in &self.planes {
                if let Geometry::Plane { point, normal } = self.geometries[j] {
                    let corner = Vec3::select(normal.cmpge(Vec3::ZERO), a.min, a.max);
                    if normal.dot(corner - point) <= 1e-6 {
                        candidate(i, j);
                    }
                }
            }
        }
        self.pairs
            .sort_unstable_by_key(|&[i, j]| (bodies[i].0, bodies[j].0));
        Ok(())
    }
}

// Merge sorted manifolds in linear time. Changing sensor mode ends the old
// interaction before starting the new one.
fn transitions(mut old: &[Contact], mut new: &[Contact], events: &mut Vec<CollisionEvent>) {
    let mut emit = |c: Contact, kind| {
        events.push(CollisionEvent {
            a: c.a,
            b: c.b,
            kind,
            is_sensor: c.is_sensor,
        })
    };
    while !old.is_empty() || !new.is_empty() {
        let a = old.first().copied();
        let b = new.first().copied();
        let key = match (a, b) {
            (Some(a), Some(b)) => a.pair().min(b.pair()),
            (Some(c), None) | (None, Some(c)) => c.pair(),
            (None, None) => break,
        };
        let was = a.filter(|c| c.pair() == key);
        let now = b.filter(|c| c.pair() == key);
        if was.map(|c| c.is_sensor) != now.map(|c| c.is_sensor) {
            if let Some(c) = was {
                emit(c, EventKind::Stopped);
            }
            if let Some(c) = now {
                emit(c, EventKind::Started);
            }
        }
        while old.first().is_some_and(|c| c.pair() == key) {
            old = &old[1..];
        }
        while new.first().is_some_and(|c| c.pair() == key) {
            new = &new[1..];
        }
    }
}
