//! Typed, named slots. A slot retains its type until removal.

use std::any::{Any, type_name};
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;

/// Keys are cheap values and can be declared as constants, even for non-Copy types.
pub struct Key<T> {
    name: &'static str,
    marker: PhantomData<fn(T) -> T>,
}

impl<T> Copy for Key<T> {}
impl<T> Clone for Key<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Key<T> {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            marker: PhantomData,
        }
    }

    pub const fn name(self) -> &'static str {
        self.name
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeMismatch {
    pub key: &'static str,
    pub stored: &'static str,
    pub requested: &'static str,
}

impl fmt::Display for TypeMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "slot '{}' contains {}, requested {}",
            self.key, self.stored, self.requested
        )
    }
}
impl std::error::Error for TypeMismatch {}

struct Slot {
    ty: &'static str,
    value: Box<dyn Any + Send + Sync>,
}

impl Slot {
    fn mismatch<T>(&self, key: Key<T>) -> TypeMismatch {
        TypeMismatch {
            key: key.name,
            stored: self.ty,
            requested: type_name::<T>(),
        }
    }
}

#[derive(Default)]
pub struct Blackboard {
    slots: HashMap<&'static str, Slot>,
}

impl Blackboard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces a value of the same type in place. A type conflict leaves it untouched.
    pub fn set<T: Send + Sync + 'static>(
        &mut self,
        key: Key<T>,
        value: T,
    ) -> Result<Option<T>, TypeMismatch> {
        if let Some(old) = self.get_mut(key)? {
            return Ok(Some(std::mem::replace(old, value)));
        }
        self.slots.insert(
            key.name,
            Slot {
                ty: type_name::<T>(),
                value: Box::new(value),
            },
        );
        Ok(None)
    }

    pub fn get<T: 'static>(&self, key: Key<T>) -> Result<Option<&T>, TypeMismatch> {
        self.slots
            .get(key.name)
            .map(|slot| slot.value.downcast_ref().ok_or_else(|| slot.mismatch(key)))
            .transpose()
    }

    pub fn get_mut<T: 'static>(&mut self, key: Key<T>) -> Result<Option<&mut T>, TypeMismatch> {
        let Some(slot) = self.slots.get_mut(key.name) else {
            return Ok(None);
        };
        let error = slot.mismatch(key);
        slot.value.downcast_mut().map(Some).ok_or(error)
    }

    pub fn remove<T: 'static>(&mut self, key: Key<T>) -> Result<Option<T>, TypeMismatch> {
        if self.get(key)?.is_none() {
            return Ok(None);
        }
        let slot = self.slots.remove(key.name).expect("checked occupied slot");
        Ok(Some(*slot.value.downcast().expect("checked slot type")))
    }

    pub fn clear(&mut self) {
        self.slots.clear();
    }
}
