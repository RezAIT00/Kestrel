use crate::{Emitter, EmitterConfig, ParticleError, StepStats, Transform, require, reserve};
use std::sync::Arc;

/// Handle scoped to one pool. A recycled slot never matches its old handle
/// until its 64-bit generation wraps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EmitterId {
    slot: usize,
    generation: u64,
}

struct Slot {
    emitter: Emitter,
    generation: u64,
    active_index: Option<usize>,
}

/// Reusable emitters with shared settings and independent random streams.
/// All slots and per-emitter buffers are reserved up front. After [`Self::update`],
/// consume any pending events, then call [`Self::recycle_finished`] when ready.
pub struct EmitterPool {
    slots: Vec<Slot>,
    active: Vec<usize>,
    free: Vec<usize>,
}

impl EmitterPool {
    pub fn new(config: EmitterConfig, count: usize) -> Result<Self, ParticleError> {
        require(count > 0, "emitter pool must have at least one slot")?;
        let config = Arc::new(config.prepare()?);
        let mut slots = reserve(count)?;
        let active = reserve(count)?;
        let mut free = reserve(count)?;
        for index in 0..count {
            slots.push(Slot {
                emitter: Emitter::prepared(Arc::clone(&config), 0)?,
                generation: 0,
                active_index: None,
            });
            free.push(count - index - 1);
        }
        Ok(Self {
            slots,
            active,
            free,
        })
    }

    pub fn len(&self) -> usize {
        self.active.len()
    }

    pub fn is_empty(&self) -> bool {
        self.active.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// Start a fresh playback. Returns None when full, preserving live effects.
    pub fn play(
        &mut self,
        transform: Transform,
        seed: u64,
    ) -> Result<Option<EmitterId>, ParticleError> {
        let Some(&index) = self.free.last() else {
            return Ok(None);
        };
        let slot = &mut self.slots[index];
        slot.emitter.set_transform(transform)?;
        slot.emitter.restart(seed);
        slot.active_index = Some(self.active.len());
        slot.generation = slot.generation.wrapping_add(1);
        self.free.pop();
        self.active.push(index);
        Ok(Some(EmitterId {
            slot: index,
            generation: slot.generation,
        }))
    }

    pub fn get(&self, id: EmitterId) -> Option<&Emitter> {
        let slot = self.slots.get(id.slot)?;
        (slot.active_index.is_some() && slot.generation == id.generation).then_some(&slot.emitter)
    }

    pub fn get_mut(&mut self, id: EmitterId) -> Option<&mut Emitter> {
        let slot = self.slots.get_mut(id.slot)?;
        (slot.active_index.is_some() && slot.generation == id.generation)
            .then_some(&mut slot.emitter)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (EmitterId, &Emitter)> {
        self.active.iter().map(|&index| {
            let slot = &self.slots[index];
            (
                EmitterId {
                    slot: index,
                    generation: slot.generation,
                },
                &slot.emitter,
            )
        })
    }

    /// Visit live emitters for mutation, e.g. draining independent event queues.
    pub fn for_each_mut(&mut self, mut visit: impl FnMut(EmitterId, &mut Emitter)) {
        for &index in &self.active {
            let slot = &mut self.slots[index];
            visit(
                EmitterId {
                    slot: index,
                    generation: slot.generation,
                },
                &mut slot.emitter,
            );
        }
    }

    pub fn update(&mut self, dt: f32) -> Result<StepStats, ParticleError> {
        require(
            dt.is_finite() && dt >= 0.0,
            "dt must be finite and nonnegative",
        )?;
        let mut stats = StepStats::default();
        for &index in &self.active {
            stats += self.slots[index].emitter.update(dt)?;
        }
        Ok(stats)
    }

    fn free_index(&mut self, position: usize) {
        let index = self.active.swap_remove(position);
        self.slots[index].active_index = None;
        self.free.push(index);
        if let Some(&moved) = self.active.get(position) {
            self.slots[moved].active_index = Some(position);
        }
    }

    /// Stop and recycle an effect immediately. A stale handle has no effect.
    pub fn release(&mut self, id: EmitterId) -> bool {
        let Some(slot) = self.slots.get(id.slot) else {
            return false;
        };
        let Some(position) = slot.active_index else {
            return false;
        };
        if slot.generation != id.generation {
            return false;
        }
        self.free_index(position);
        true
    }

    /// Release finished emitters, discarding their unread events.
    pub fn recycle_finished(&mut self) -> usize {
        let before = self.len();
        for pos in (0..before).rev() {
            if self.slots[self.active[pos]].emitter.is_finished() {
                self.free_index(pos);
            }
        }
        before - self.len()
    }
}
