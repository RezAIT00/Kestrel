//! Geometric sensor filters and bounded, decaying last-known contacts.
//! Positions and ranges are meters. The caller supplies line-of-sight queries.
use crate::{Decision, Trace};
use glam::{DVec3, Vec3};
use std::{cmp::Ordering, collections::BTreeMap, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerceptionError {
    InvalidVision,
    InvalidStimulus,
    InvalidDelta,
}
impl fmt::Display for PerceptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidVision => "invalid sight direction, range or field of view",
            Self::InvalidStimulus => "invalid stimulus position, strength or lifetime",
            Self::InvalidDelta => "memory delta must be finite and nonnegative",
        })
    }
}
impl std::error::Error for PerceptionError {}

#[derive(Clone, Copy, Debug)]
pub struct Vision {
    forward: DVec3,
    range_squared: f64,
    min_dot: f64,
}

impl Vision {
    /// Full cone angle in (0, 2π] radians. Zero range includes the origin only.
    pub fn new(forward: Vec3, range: f32, fov: f32) -> Result<Self, PerceptionError> {
        if !range.is_finite() || range < 0.0 || !(fov > 0.0 && fov <= std::f32::consts::TAU) {
            return Err(PerceptionError::InvalidVision);
        }
        let forward = forward
            .as_dvec3()
            .try_normalize()
            .ok_or(PerceptionError::InvalidVision)?;
        Ok(Self {
            forward,
            range_squared: f64::from(range).powi(2),
            // f32::TAU rounds slightly above a complete turn. At full FOV
            // include the exact antipode even after promotion to f64.
            min_dot: (f64::from(fov).min(std::f64::consts::TAU) * 0.5).cos(),
        })
    }

    /// Tests range and cone first. Invalid positions fail closed.
    pub fn sees(
        &self,
        eye: Vec3,
        target: Vec3,
        unobstructed: impl FnOnce(Vec3, Vec3) -> bool,
    ) -> bool {
        if !eye.is_finite() || !target.is_finite() {
            return false;
        }
        let offset = target.as_dvec3() - eye.as_dvec3();
        let squared = offset.length_squared();
        squared <= self.range_squared
            && offset.dot(self.forward) >= (self.min_dot - 4.0 * f64::EPSILON) * squared.sqrt()
            && unobstructed(eye, target)
    }
}

/// Omnidirectional hearing with an inclusive radius. Invalid inputs are inaudible.
pub fn audible(listener: Vec3, source: Vec3, radius: f32) -> bool {
    radius.is_finite()
        && radius >= 0.0
        && listener.is_finite()
        && source.is_finite()
        && listener.as_dvec3().distance_squared(source.as_dvec3()) <= f64::from(radius).powi(2)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sense {
    Sight,
    Sound,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stimulus {
    pub entity: u64,
    pub sense: Sense,
    pub position: Vec3,
    /// Initial confidence in (0, 1].
    pub strength: f32,
    /// Positive, finite lifetime in seconds.
    pub lifetime: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    pub last: Stimulus,
    age: f64,
}

impl Contact {
    pub fn age(&self) -> f32 {
        self.age as f32
    }

    pub fn confidence(&self) -> f32 {
        (f64::from(self.last.strength) * (1.0 - self.age / f64::from(self.last.lifetime))) as f32
    }

    fn rank(&self, other: &Self) -> Ordering {
        self.confidence()
            .total_cmp(&other.confidence())
            .then_with(|| other.last.entity.cmp(&self.last.entity))
    }
}

#[derive(Clone, Debug)]
pub struct Memory {
    capacity: usize,
    contacts: BTreeMap<u64, Contact>,
}

impl Memory {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            contacts: BTreeMap::new(),
        }
    }

    /// The latest valid observation replaces an existing contact. At capacity
    /// keep the strongest contacts, preferring lower entity IDs on ties.
    /// Returns false if the new contact did not qualify.
    pub fn observe(
        &mut self,
        stimulus: Stimulus,
        trace: &mut Trace,
    ) -> Result<bool, PerceptionError> {
        if !stimulus.position.is_finite()
            || !(stimulus.strength > 0.0 && stimulus.strength <= 1.0)
            || !stimulus.lifetime.is_finite()
            || stimulus.lifetime <= 0.0
        {
            return Err(PerceptionError::InvalidStimulus);
        }
        let new = Contact {
            last: stimulus,
            age: 0.0,
        };
        let entity = stimulus.entity;
        if self.contacts.len() == self.capacity && !self.contacts.contains_key(&entity) {
            let weakest = self.contacts.values().min_by(|a, b| a.rank(b));
            let Some(old) = weakest.filter(|old| new.rank(old).is_gt()) else {
                trace.record(Decision::Ignored { entity });
                return Ok(false);
            };
            let evicted = old.last.entity;
            self.contacts.remove(&evicted);
            trace.record(Decision::Evicted { entity: evicted });
        }
        self.contacts.insert(entity, new);
        trace.record(Decision::Observed {
            entity,
            sense: stimulus.sense,
        });
        Ok(true)
    }

    /// Apply linear decay and remove expired contacts in entity order.
    pub fn advance(&mut self, dt: f32, trace: &mut Trace) -> Result<(), PerceptionError> {
        if !dt.is_finite() || dt < 0.0 {
            return Err(PerceptionError::InvalidDelta);
        }
        self.contacts.retain(|&entity, contact| {
            contact.age += f64::from(dt);
            if contact.age >= f64::from(contact.last.lifetime) {
                trace.record(Decision::Expired { entity });
                false
            } else {
                true
            }
        });
        Ok(())
    }

    pub fn get(&self, entity: u64) -> Option<&Contact> {
        self.contacts.get(&entity)
    }

    pub fn strongest(&self) -> Option<&Contact> {
        self.contacts.values().max_by(|a, b| a.rank(b))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Contact> {
        self.contacts.values()
    }
}
