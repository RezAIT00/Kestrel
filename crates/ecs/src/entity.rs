use std::fmt;

/// A world-local handle. Recycling a slot changes its generation.
///
/// An entity from another world may have identical bits. Keep the originating
/// world with the handle, including when restoring serialized data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Entity {
    index: u32,
    generation: u32,
}

impl Entity {
    /// The reusable slot index, useful as an array subscript.
    pub const fn index(self) -> u32 {
        self.index
    }

    /// The slot's incarnation, starting at 1.
    pub const fn generation(self) -> u32 {
        self.generation
    }

    /// The generation in the high 32 bits and slot index in the low 32.
    pub const fn to_bits(self) -> u64 {
        ((self.generation as u64) << 32) | self.index as u64
    }

    /// Restore a handle without checking liveness. All world operations check
    /// the full handle before accessing an entity.
    pub const fn from_bits(bits: u64) -> Self {
        Self {
            index: bits as u32,
            generation: (bits >> 32) as u32,
        }
    }
}

/// An insertion targeted a dead or unknown entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSuchEntity(pub Entity);

impl fmt::Display for NoSuchEntity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "entity {}v{} is not alive",
            self.0.index, self.0.generation
        )
    }
}

impl std::error::Error for NoSuchEntity {}

// MAX is the free list terminator. This also bounds all dense row numbers
// (including component rows) to 0..u32::MAX.
pub(crate) const EMPTY: u32 = u32::MAX;

struct Slot {
    generation: u32,
    // Dense row if occupied, next free index otherwise.
    link: u32,
}

pub(crate) struct Entities {
    slots: Vec<Slot>,
    live: Vec<Entity>,
    free: u32,
}

impl Default for Entities {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            live: Vec::new(),
            free: EMPTY,
        }
    }
}

impl Entities {
    pub fn reserve(&mut self, additional: usize) {
        self.slots.reserve(additional);
        self.live.reserve(additional);
    }

    pub fn try_spawn(&mut self) -> Option<Entity> {
        let index = if self.free == EMPTY {
            let index = self.slots.len() as u32;
            if index == EMPTY {
                return None;
            }
            self.slots.push(Slot {
                generation: 1,
                link: EMPTY,
            });
            index
        } else {
            self.free
        };
        let slot = &mut self.slots[index as usize];
        self.free = slot.link;
        slot.link = self.live.len() as u32;
        let entity = Entity {
            index,
            generation: slot.generation,
        };
        self.live.push(entity);
        Some(entity)
    }

    pub fn live(&self) -> &[Entity] {
        &self.live
    }

    pub fn contains(&self, entity: Entity) -> bool {
        // A free slot's link could be a valid row. Check that row's full ID.
        self.slots
            .get(entity.index as usize)
            .is_some_and(|slot| self.live.get(slot.link as usize) == Some(&entity))
    }

    /// Caller has validated liveness and detached the components.
    pub fn release(&mut self, entity: Entity) {
        debug_assert!(self.contains(entity));
        let slot = &mut self.slots[entity.index as usize];
        let row = slot.link;
        self.live.swap_remove(row as usize);
        if let Some(next) = slot.generation.checked_add(1) {
            slot.generation = next;
            slot.link = self.free;
            self.free = entity.index;
        } else {
            // Retire instead of ever reviving a stale handle.
            slot.link = EMPTY;
        }
        if let Some(moved) = self.live.get(row as usize) {
            self.slots[moved.index as usize].link = row;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_generation_retires_slot() {
        let mut entities = Entities::default();
        let first = entities.try_spawn().unwrap();
        entities.release(first);
        entities.slots[0].generation = u32::MAX;
        let last = entities.try_spawn().unwrap();
        assert_eq!(last.generation(), u32::MAX);
        entities.release(last);
        let fresh = entities.try_spawn().unwrap();
        assert_ne!(fresh.index(), first.index());
        assert!(!entities.contains(first));
        assert!(!entities.contains(last));
        assert!(entities.contains(fresh));
    }
}
