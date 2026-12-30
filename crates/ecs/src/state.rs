use std::any::{Any, TypeId};
use std::collections::HashMap;

/// Per-world singletons. Newtype wrappers distinguish multiple values with
/// the same underlying type. Components and events use separate namespaces.
#[derive(Default)]
pub struct Resources {
    values: HashMap<TypeId, Box<dyn Any>>,
}

impl Resources {
    /// Replace a singleton, returning its previous value.
    pub fn insert<T: 'static>(&mut self, value: T) -> Option<T> {
        self.values
            .insert(TypeId::of::<T>(), Box::new(value))
            .map(unbox)
    }

    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.values.get(&TypeId::of::<T>())?.downcast_ref()
    }

    pub fn get_mut<T: 'static>(&mut self) -> Option<&mut T> {
        self.values.get_mut(&TypeId::of::<T>())?.downcast_mut()
    }

    /// Initialize on first use.
    pub fn get_or_insert_with<T: 'static>(&mut self, init: impl FnOnce() -> T) -> &mut T {
        self.values
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(init()))
            .downcast_mut()
            .expect("resource type matches its TypeId")
    }

    pub fn remove<T: 'static>(&mut self) -> Option<T> {
        self.values.remove(&TypeId::of::<T>()).map(unbox)
    }
}

fn unbox<T: 'static>(value: Box<dyn Any>) -> T {
    *value
        .downcast::<T>()
        .expect("resource type matches its TypeId")
}

trait Queue: Any {
    fn clear(&mut self);
}

impl<T: 'static> Queue for Vec<T> {
    fn clear(&mut self) {
        Vec::clear(self);
    }
}

/// Independent, typed FIFO queues. Sends are immediately visible to all
/// readers. Events remain until explicitly drained or cleared.
#[derive(Default)]
pub struct Events {
    queues: HashMap<TypeId, Box<dyn Queue>>,
}

impl Events {
    pub fn send<T: 'static>(&mut self, event: T) {
        let queue = self
            .queues
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::<Vec<T>>::default());
        (&mut **queue as &mut dyn Any)
            .downcast_mut::<Vec<T>>()
            .expect("queue type matches its TypeId")
            .push(event);
    }

    /// All pending events for T. Reading leaves the queue intact.
    pub fn read<T: 'static>(&self) -> &[T] {
        let Some(queue) = self.queues.get(&TypeId::of::<T>()) else {
            return &[];
        };
        (&**queue as &dyn Any)
            .downcast_ref::<Vec<T>>()
            .expect("queue type matches its TypeId")
    }

    /// Consume the queue in send order. Dropping a partially consumed
    /// iterator discards all remaining events of this type.
    pub fn drain<T: 'static>(&mut self) -> impl Iterator<Item = T> + '_ {
        let queue = self.queues.get_mut(&TypeId::of::<T>());
        queue
            .map(|queue| {
                (&mut **queue as &mut dyn Any)
                    .downcast_mut::<Vec<T>>()
                    .expect("queue type matches its TypeId")
                    .drain(..)
            })
            .into_iter()
            .flatten()
    }

    /// Clear all event types, retaining allocations.
    pub fn clear(&mut self) {
        for queue in self.queues.values_mut() {
            queue.clear();
        }
    }
}
