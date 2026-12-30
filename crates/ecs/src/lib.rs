#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod commands;
mod components;
mod entity;
mod random;
mod schedule;
mod state;
mod storage;

pub use commands::{CommandReport, Commands};
pub use components::Components;
pub use entity::{Entity, NoSuchEntity};
pub use random::Rng;
pub use schedule::{Schedule, Stage};
pub use state::{Events, Resources};
pub use storage::QueryConflict;

/// Single-threaded owner of the entity allocator, components, resources and
/// events. Any owned `'static` type can participate without registration.
#[derive(Default)]
pub struct World {
    components: Components,
    resources: Resources,
    events: Events,
}

impl World {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reserve space for more entity handles and slots.
    pub fn reserve_entities(&mut self, additional: usize) {
        self.components.entities.reserve(additional);
    }

    /// Reserve dense component rows and sparse indices for bulk insertion.
    pub fn reserve<T: 'static>(&mut self, additional: usize) {
        self.components.tables.ensure::<T>().reserve(additional);
    }

    /// Allocate an empty entity. Panics if all u32::MAX slots are in use
    /// or retired. [`Self::try_spawn`] handles that case explicitly.
    pub fn spawn(&mut self) -> Entity {
        self.try_spawn().expect("entity slot limit reached")
    }

    /// Returns None when the slot index space is exhausted.
    pub fn try_spawn(&mut self) -> Option<Entity> {
        self.components.entities.try_spawn()
    }

    pub fn is_alive(&self, entity: Entity) -> bool {
        self.components.entities.contains(entity)
    }

    /// Remove all components and release the slot. Returns false for stale handles.
    pub fn despawn(&mut self, entity: Entity) -> bool {
        if !self.is_alive(entity) {
            return false;
        }
        self.components.tables.detach(entity);
        self.components.entities.release(entity);
        true
    }

    /// Despawn every entity in bulk, preserving resources, events and allocations.
    pub fn clear_entities(&mut self) {
        self.components.tables.clear();
        let entities = &mut self.components.entities;
        while let Some(&entity) = entities.live().last() {
            entities.release(entity);
        }
    }

    /// Number of live entities, including those without components.
    pub fn len(&self) -> usize {
        self.components.entities.live().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Dense live handles. Despawn swaps the last handle into the vacated row.
    pub fn entities(&self) -> impl ExactSizeIterator<Item = Entity> + DoubleEndedIterator + '_ {
        self.components.entities.live().iter().copied()
    }

    /// Insert or replace one component, returning its previous value.
    pub fn insert<T: 'static>(
        &mut self,
        entity: Entity,
        value: T,
    ) -> Result<Option<T>, NoSuchEntity> {
        if !self.is_alive(entity) {
            return Err(NoSuchEntity(entity));
        }
        Ok(self.components.tables.ensure().insert(entity, value))
    }

    pub fn get<T: 'static>(&self, entity: Entity) -> Option<&T> {
        self.components.get(entity)
    }

    pub fn get_mut<T: 'static>(&mut self, entity: Entity) -> Option<&mut T> {
        self.components.get_mut(entity)
    }

    pub fn has<T: 'static>(&self, entity: Entity) -> bool {
        self.get::<T>(entity).is_some()
    }

    /// Take a component. Stale handles and absent components return None.
    pub fn remove<T: 'static>(&mut self, entity: Entity) -> Option<T> {
        self.components.tables.get_mut()?.remove(entity)
    }

    /// Read all T components. See [`Components::query`].
    pub fn query<T: 'static>(
        &self,
    ) -> impl ExactSizeIterator<Item = (Entity, &T)> + DoubleEndedIterator {
        self.components.query()
    }

    /// Write all T components. See [`Components::query_mut`].
    pub fn query_mut<T: 'static>(
        &mut self,
    ) -> impl ExactSizeIterator<Item = (Entity, &mut T)> + DoubleEndedIterator {
        self.components.query_mut()
    }

    /// Read the A/B intersection. See [`Components::query2`].
    pub fn query2<A: 'static, B: 'static>(&self) -> impl Iterator<Item = (Entity, &A, &B)> {
        self.components.query2()
    }

    /// Write A and read B. See [`Components::query2_mut`].
    pub fn query2_mut<A: 'static, B: 'static>(
        &mut self,
    ) -> Result<impl Iterator<Item = (Entity, &mut A, &B)>, QueryConflict> {
        self.components.query2_mut()
    }

    /// Write A and read B in the smaller table's order. See [`Components::for_each_mut_read`].
    pub fn for_each_mut_read<A: 'static, B: 'static>(
        &mut self,
        visit: impl FnMut(Entity, &mut A, &B),
    ) -> Result<(), QueryConflict> {
        self.components.for_each_mut_read(visit)
    }

    /// Write both A and B. See [`Components::for_each_mut_mut`].
    pub fn for_each_mut_mut<A: 'static, B: 'static>(
        &mut self,
        visit: impl FnMut(Entity, &mut A, &mut B),
    ) -> Result<(), QueryConflict> {
        self.components.for_each_mut_mut(visit)
    }

    /// Split the world to use resources and events while iterating components.
    pub fn split(&mut self) -> (&mut Components, &mut Resources, &mut Events) {
        (&mut self.components, &mut self.resources, &mut self.events)
    }

    pub fn insert_resource<T: 'static>(&mut self, resource: T) -> Option<T> {
        self.resources.insert(resource)
    }

    pub fn resource<T: 'static>(&self) -> Option<&T> {
        self.resources.get()
    }

    pub fn resource_mut<T: 'static>(&mut self) -> Option<&mut T> {
        self.resources.get_mut()
    }

    pub fn remove_resource<T: 'static>(&mut self) -> Option<T> {
        self.resources.remove()
    }

    pub fn send_event<T: 'static>(&mut self, event: T) {
        self.events.send(event);
    }

    /// Non-consuming read of all pending events of this type.
    pub fn events<T: 'static>(&self) -> &[T] {
        self.events.read()
    }

    /// Drain one event type, including unconsumed items on iterator drop.
    pub fn drain_events<T: 'static>(&mut self) -> impl Iterator<Item = T> + '_ {
        self.events.drain()
    }

    pub fn clear_events(&mut self) {
        self.events.clear();
    }
}
