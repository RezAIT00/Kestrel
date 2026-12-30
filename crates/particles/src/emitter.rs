use crate::{
    Burst, EmitterConfig, Force, ParticleError, Plane, Response, Space, Transform,
    render::TrailStore, require, reserve, sample::Random,
};
use glam::Vec3;
use std::sync::Arc;

/// Unique within one playback. Dense indices may change after any update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ParticleId(pub u64);

/// Simulation-space state. Read through [`Emitter::particles`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub id: ParticleId,
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f32,
    pub lifetime: f32,
    pub initial_size: f32,
    pub rotation: f32,
    pub spin: f32,
    pub frame_offset: u32,
    pub(crate) birth_roll: f32,
    // Compensate repeatedly adding f32 steps, using the remaining padding.
    age_error: f32,
}

impl Particle {
    pub fn normalized_age(&self) -> f32 {
        (self.age / self.lifetime).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeathReason {
    Expired,
    Collision,
    /// Numerical overflow during simulation. Event uses the last finite state.
    NonFinite,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventKind {
    Spawn,
    /// Velocity in this event is the incoming velocity.
    Collision {
        plane: usize,
        normal: Vec3,
    },
    Death(DeathReason),
}

/// World-space snapshot. Positions include the pose at the time of the event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub id: ParticleId,
    pub kind: EventKind,
    pub position: Vec3,
    pub velocity: Vec3,
}

/// Counts for one operation. Excess spawns are discarded, never deferred.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StepStats {
    pub spawned: u64,
    pub died: u64,
    pub collisions: u64,
    pub dropped: u64,
    pub events_dropped: u64,
}

impl std::ops::AddAssign for StepStats {
    fn add_assign(&mut self, other: Self) {
        self.spawned = self.spawned.saturating_add(other.spawned);
        self.died = self.died.saturating_add(other.died);
        self.collisions = self.collisions.saturating_add(other.collisions);
        self.dropped = self.dropped.saturating_add(other.dropped);
        self.events_dropped = self.events_dropped.saturating_add(other.events_dropped);
    }
}

struct Events {
    queue: Vec<Event>,
    limit: usize,
}

impl Events {
    fn push(
        &mut self,
        particle: &Particle,
        kind: EventKind,
        pose: Option<Transform>,
        stats: &mut StepStats,
    ) {
        if self.limit == 0 {
            return;
        }
        if self.queue.len() == self.limit {
            stats.events_dropped += 1;
            return;
        }
        let (mut position, mut velocity) = (particle.position, particle.velocity);
        let mut kind = kind;
        if let Some(pose) = pose {
            position = pose.point(position);
            velocity = pose.rotation * velocity;
            if let EventKind::Collision { normal, .. } = &mut kind {
                *normal = pose.rotation * *normal;
            }
        }
        self.queue.push(Event {
            id: particle.id,
            kind,
            position,
            velocity,
        });
    }
}

/// A dense, bounded particle pool and its automatic emission timeline.
/// Simulation, manual emission, event draining and restarting reuse storage.
pub struct Emitter {
    pub(crate) config: Arc<EmitterConfig>,
    particles: Vec<Particle>,
    pub(crate) trails: TrailStore,
    events: Events,
    transform: Transform,
    pub(crate) roll: f32,
    random: Random,
    next_id: u64,
    clock: f64,
    credit: f64,
    next_burst: usize,
    emitting: bool,
}

impl Emitter {
    pub fn new(config: EmitterConfig, seed: u64) -> Result<Self, ParticleError> {
        Self::prepared(Arc::new(config.prepare()?), seed)
    }

    pub(crate) fn prepared(config: Arc<EmitterConfig>, seed: u64) -> Result<Self, ParticleError> {
        Ok(Self {
            particles: reserve(config.capacity)?,
            trails: TrailStore::new(&config)?,
            events: Events {
                queue: reserve(config.event_capacity)?,
                limit: config.event_capacity,
            },
            config,
            transform: Transform::default(),
            roll: 0.0,
            random: Random(seed),
            next_id: 1,
            clock: 0.0,
            credit: 0.0,
            next_burst: 0,
            emitting: true,
        })
    }

    /// Prepared settings with normalized axes and time-sorted bursts.
    pub fn config(&self) -> &EmitterConfig {
        &self.config
    }

    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }

    pub fn len(&self) -> usize {
        self.particles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.particles.is_empty()
    }

    pub fn transform(&self) -> Transform {
        self.transform
    }

    pub fn set_transform(&mut self, transform: Transform) -> Result<(), ParticleError> {
        self.transform = transform.normalized()?;
        let x = self.transform.rotation * Vec3::X;
        self.roll = x.y.atan2(x.x);
        Ok(())
    }

    pub(crate) fn local_pose(&self) -> Option<Transform> {
        (self.config.space == Space::Local).then_some(self.transform)
    }

    /// Playback time. Automatic emission stops advancing while disabled.
    pub fn elapsed(&self) -> f64 {
        self.clock
    }

    /// Pause or resume the automatic timeline. Live particles continue to move.
    /// Manual [`Self::emit`] is always available.
    pub fn set_emitting(&mut self, enabled: bool) {
        self.emitting = enabled;
    }

    /// No live particles and no pending automatic emission while enabled.
    /// A paused, empty emitter is also considered finished.
    pub fn is_finished(&self) -> bool {
        self.is_empty()
            && (!self.emitting
                || (self.next_burst == self.config.bursts.len()
                    && (self.config.rate == 0.0
                        || self
                            .config
                            .duration
                            .is_some_and(|end| self.clock >= end as f64))))
    }

    /// Clear all live particles, events, IDs and playback state. Keep the pose.
    pub fn restart(&mut self, seed: u64) {
        self.particles.clear();
        self.events.queue.clear();
        self.random = Random(seed);
        self.next_id = 1;
        self.clock = 0.0;
        self.credit = 0.0;
        self.next_burst = 0;
        self.emitting = true;
    }

    /// Snapshots persist until drained or restarted, oldest first. Spawn events
    /// precede integration events. Interactions are ordered per particle.
    pub fn events(&self) -> &[Event] {
        &self.events.queue
    }

    pub fn drain_events(&mut self) -> impl ExactSizeIterator<Item = Event> + '_ {
        self.events.queue.drain(..)
    }

    /// Spawn immediately without consuming scheduled bursts or rate credit.
    pub fn emit(&mut self, count: u32) -> StepStats {
        let mut stats = StepStats::default();
        self.spawn(count as u64, 0.0, 0.0, &mut stats);
        stats
    }

    fn spawn(&mut self, count: u64, delay: f64, interval: f64, stats: &mut StepStats) {
        let config = &self.config;
        let accepted = count.min((config.capacity - self.len()) as u64);
        stats.dropped = stats.dropped.saturating_add(count - accepted);
        let pose = self.local_pose();
        let rng = &mut self.random;
        for i in 0..accepted {
            let mut position = rng.position(config.shape);
            let mut velocity = rng.direction(config.direction, position) * rng.sample(config.speed)
                + config.velocity;
            if config.space == Space::World {
                position = self.transform.point(position);
                velocity = self.transform.rotation * velocity;
            }
            if !position.is_finite() || !velocity.is_finite() {
                stats.dropped = stats.dropped.saturating_add(1);
                continue;
            }
            let p = Particle {
                id: ParticleId(self.next_id),
                position,
                velocity,
                // Negative age is a temporary start offset, consumed in this update.
                age: -(delay + interval * i as f64) as f32,
                age_error: 0.0,
                lifetime: rng.sample(config.lifetime),
                initial_size: rng.sample(config.size),
                rotation: rng.sample(config.rotation),
                spin: rng.sample(config.spin),
                frame_offset: if config.sheet.random_start {
                    ((rng.next() as u64 * config.sheet.frames() as u64) >> 32) as u32
                } else {
                    0
                },
                birth_roll: self.roll,
            };
            self.next_id = self.next_id.wrapping_add(1);
            self.events.push(&p, EventKind::Spawn, pose, stats);
            self.trails.begin(self.particles.len(), position);
            self.particles.push(p);
            stats.spawned += 1;
        }
    }

    fn rate_segment(&mut self, from: f64, until: f64, stats: &mut StepStats) {
        let rate = self.config.rate as f64;
        if rate == 0.0 || until <= from {
            return;
        }
        let first = (1.0 - self.credit) / rate;
        let amount = self.credit + (until - from) * rate;
        // A nominal f32 step such as 0.01 s is slightly short. Allow up to
        // half an f32 epsilon of the accumulated count, capped at 1/4096 of
        // a particle, and carry any rounding debt into the next step.
        let tolerance = (until * rate).min(4096.) * (f32::EPSILON as f64 * 0.5);
        let whole = (amount + tolerance).floor().max(0.0);
        self.credit = amount - whole;
        if whole > 0.0 {
            self.spawn(whole as u64, from - self.clock + first, rate.recip(), stats);
        }
    }

    fn schedule(&mut self, dt: f32, stats: &mut StepStats) {
        let mut end = self.clock + dt as f64;
        if let Some(duration) = self.config.duration
            && end as f32 >= duration
        {
            end = duration as f64;
        }
        let mut cursor = self.clock;
        while let Some(&Burst { time, count }) = self.config.bursts.get(self.next_burst) {
            if time > end as f32 {
                break;
            }
            let time = (time as f64).min(end);
            self.rate_segment(cursor, time, stats);
            self.spawn(count as u64, time - self.clock, 0.0, stats);
            self.next_burst += 1;
            cursor = time;
        }
        self.rate_segment(cursor, end, stats);
        self.clock = end;
    }

    /// Simulate one interval in seconds. Use a fixed small dt for replay and
    /// predictable forces. Zero is a no-op. Births are admitted against free
    /// slots at step start, then integrated only for the remaining interval.
    pub fn update(&mut self, dt: f32) -> Result<StepStats, ParticleError> {
        require(
            dt.is_finite() && dt >= 0.0,
            "dt must be finite and nonnegative",
        )?;
        let mut stats = StepStats::default();
        if dt == 0.0 {
            return Ok(stats);
        }
        if self.emitting {
            self.schedule(dt, &mut stats);
        }
        let config = &self.config;
        let pose = self.local_pose();
        let damping = (-config.drag * dt).exp();
        let mut i = 0;
        while i < self.particles.len() {
            let p = &mut self.particles[i];
            let step = (dt + p.age.min(0.0)).max(0.0);
            p.age = p.age.max(0.0);
            let remaining = p.lifetime - p.age;
            let h = step.min(remaining);
            let mut death = None;
            if h > 0.0 {
                let old = (p.position, p.velocity);
                let mut accel = config.acceleration;
                for force in &config.forces {
                    accel += force.acceleration(p.position);
                }
                let decay = if h == dt {
                    damping
                } else {
                    (-config.drag * h).exp()
                };
                p.velocity = (p.velocity + accel * h) * decay;
                p.rotation += p.spin * h;
                if config.planes.is_empty() {
                    p.position += p.velocity * h;
                } else if p.velocity.is_finite() {
                    death = collide(p, h, &config.planes, &mut self.events, pose, &mut stats);
                }
                if !p.position.is_finite() || !p.velocity.is_finite() || !p.rotation.is_finite() {
                    (p.position, p.velocity) = old;
                    death = Some(DeathReason::NonFinite);
                }
                let increment = h - p.age_error;
                let age = p.age + increment;
                p.age_error = (age - p.age) - increment;
                p.age = age;
            }
            // Adding the rounded difference back to age can land one ULP
            // below lifetime. Test the original interval before rounding too.
            if death.is_none() && (step >= remaining || p.age >= p.lifetime) {
                death = Some(DeathReason::Expired);
            }
            if let Some(why) = death {
                self.events.push(p, EventKind::Death(why), pose, &mut stats);
                self.particles.swap_remove(i);
                self.trails.remove(i, self.particles.len());
                stats.died += 1;
            } else {
                self.trails.follow(i, p.position);
                i += 1;
            }
        }
        Ok(stats)
    }
}

impl Force {
    fn acceleration(self, position: Vec3) -> Vec3 {
        match self {
            Self::Attractor {
                center,
                strength,
                softening,
            } => {
                let delta = center - position;
                let d2 = delta.length_squared() + softening * softening;
                delta * (strength / (d2 * d2.sqrt()))
            }
            Self::Vortex {
                origin,
                axis,
                strength,
            } => axis.cross(position - origin).normalize_or_zero() * strength,
        }
    }
}

// Sweep the velocity segment to the nearest plane. Keep the unused time after
// contact. Bound work for corners, coincident planes and very fast particles.
fn collide(
    p: &mut Particle,
    mut remaining: f32,
    planes: &[Plane],
    events: &mut Events,
    pose: Option<Transform>,
    stats: &mut StepStats,
) -> Option<DeathReason> {
    for _ in 0..4 {
        let mut hit = None;
        let mut nearest = remaining;
        for (index, plane) in planes.iter().enumerate() {
            let distance = plane.normal.dot(p.position) - plane.offset;
            let speed = plane.normal.dot(p.velocity);
            if distance < 0.0 && speed >= 0.0 && plane.response != Response::Kill {
                p.position -= plane.normal * distance;
                continue;
            }
            if distance < 0.0 || (speed < 0.0 && distance <= -speed * nearest) {
                let t = if distance <= 0.0 {
                    0.0
                } else {
                    distance / -speed
                };
                if hit.is_none() || t < nearest {
                    nearest = t;
                    hit = Some((index, plane, speed));
                }
            }
        }
        let Some((index, plane, speed)) = hit else {
            p.position += p.velocity * remaining;
            break;
        };
        p.position += p.velocity * nearest;
        let normal = plane.normal;
        p.position += normal * (plane.offset - normal.dot(p.position));
        stats.collisions += 1;
        events.push(
            p,
            EventKind::Collision {
                plane: index,
                normal,
            },
            pose,
            stats,
        );
        match plane.response {
            Response::Kill => return Some(DeathReason::Collision),
            Response::Bounce {
                restitution,
                friction,
            } => {
                let tangent = p.velocity - speed * normal;
                p.velocity = tangent * (1.0 - friction) - speed * restitution * normal;
            }
        }
        remaining -= nearest;
        if remaining <= 0.0 {
            break;
        }
    }
    None
}
