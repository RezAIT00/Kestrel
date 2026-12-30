use crate::{Entity, World};

/// Outcome counts for one flush, stage or schedule. Each top-level queued
/// command contributes to exactly one count. Nested user code is opaque.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandReport {
    pub applied: usize,
    /// A target had already been despawned or was unknown.
    pub stale: usize,
    /// A removal targeted a live entity without that component.
    pub missing: usize,
    /// No free entity slots remained for a spawn.
    pub exhausted: usize,
}

type Command = Box<dyn FnOnce(&mut World, &mut CommandReport)>;

/// A FIFO of owned operations. Enqueue during a query and apply afterwards.
/// Built-in operations revalidate handles at execution time.
#[derive(Default)]
pub struct Commands {
    pending: Vec<Command>,
}

impl Commands {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Discard queued commands without running them.
    pub fn clear(&mut self) {
        self.pending.clear();
    }

    /// Run an arbitrary operation at flush time. Counts as one applied command.
    pub fn push(&mut self, operation: impl FnOnce(&mut World) + 'static) {
        self.pending.push(Box::new(move |world, report| {
            operation(world);
            report.applied += 1;
        }));
    }

    /// Allocate at flush time. The initializer receives the fresh entity,
    /// allowing several components to be attached with a single command.
    pub fn spawn(&mut self, init: impl FnOnce(&mut World, Entity) + 'static) {
        self.pending.push(Box::new(move |world, report| {
            if let Some(entity) = world.try_spawn() {
                init(world, entity);
                report.applied += 1;
            } else {
                report.exhausted += 1;
            }
        }));
    }

    pub fn despawn(&mut self, entity: Entity) {
        self.pending.push(Box::new(move |world, report| {
            if world.despawn(entity) {
                report.applied += 1;
            } else {
                report.stale += 1;
            }
        }));
    }

    pub fn insert<T: 'static>(&mut self, entity: Entity, value: T) {
        self.pending.push(Box::new(move |world, report| {
            if world.insert(entity, value).is_ok() {
                report.applied += 1;
            } else {
                report.stale += 1;
            }
        }));
    }

    pub fn remove<T: 'static>(&mut self, entity: Entity) {
        self.pending.push(Box::new(move |world, report| {
            if world.remove::<T>(entity).is_some() {
                report.applied += 1;
            } else if world.is_alive(entity) {
                report.missing += 1;
            } else {
                report.stale += 1;
            }
        }));
    }

    pub fn send_event<T: 'static>(&mut self, event: T) {
        self.push(move |world| world.send_event(event));
    }

    /// Execute and empty the queue. Completed commands are never rolled back.
    /// If a command unwinds, the remaining commands are discarded.
    pub fn apply(&mut self, world: &mut World) -> CommandReport {
        let mut report = CommandReport::default();
        self.apply_into(world, &mut report);
        report
    }

    pub(crate) fn apply_into(&mut self, world: &mut World, report: &mut CommandReport) {
        for command in self.pending.drain(..) {
            command(world, report);
        }
    }
}
