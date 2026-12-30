use crate::{Entity, entity::EMPTY};
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;

/// A query tried to borrow one type mutably and again in the same join.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryConflict {
    pub component: &'static str,
}

impl fmt::Display for QueryConflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "conflicting borrows of component {}", self.component)
    }
}

impl std::error::Error for QueryConflict {}

/// Parallel dense columns keep component data contiguous even for large T.
/// Sparse entries are dense row numbers indexed by reusable entity slot.
pub(crate) struct Table<T> {
    sparse: Vec<u32>,
    entities: Vec<Entity>,
    values: Vec<T>,
}

impl<T> Table<T> {
    fn new() -> Self {
        Self {
            sparse: Vec::new(),
            entities: Vec::new(),
            values: Vec::new(),
        }
    }

    pub fn reserve(&mut self, additional: usize) {
        self.sparse.reserve(additional);
        self.entities.reserve(additional);
        self.values.reserve(additional);
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    #[inline]
    fn row(&self, entity: Entity) -> Option<usize> {
        let row = *self.sparse.get(entity.index() as usize)? as usize;
        (self.entities.get(row) == Some(&entity)).then_some(row)
    }

    #[inline]
    pub fn get(&self, entity: Entity) -> Option<&T> {
        self.values.get(self.row(entity)?)
    }

    #[inline]
    pub fn get_mut(&mut self, entity: Entity) -> Option<&mut T> {
        let row = self.row(entity)?;
        self.values.get_mut(row)
    }

    // A join's entity comes from another live column of the same world.
    // All columns are detached before the allocator recycles a slot. Avoid
    // loading the second column's entity array for each probe in release.
    #[inline]
    fn join_row(&self, entity: Entity) -> Option<usize> {
        let row = *self.sparse.get(entity.index() as usize)?;
        debug_assert!(row == EMPTY || self.entities[row as usize] == entity);
        // EMPTY is out of bounds even at the maximum entity count.
        Some(row as usize)
    }

    #[inline]
    pub fn join(&self, entity: Entity) -> Option<&T> {
        self.values.get(self.join_row(entity)?)
    }

    #[inline]
    pub fn join_mut(&mut self, entity: Entity) -> Option<&mut T> {
        let row = self.join_row(entity)?;
        self.values.get_mut(row)
    }

    pub fn insert(&mut self, entity: Entity, value: T) -> Option<T> {
        let index = entity.index() as usize;
        if index >= self.sparse.len() {
            self.sparse.resize(index + 1, EMPTY);
        }
        let row = &mut self.sparse[index];
        if *row != EMPTY {
            debug_assert_eq!(self.entities[*row as usize], entity);
            return Some(std::mem::replace(&mut self.values[*row as usize], value));
        }
        *row = self.values.len() as u32;
        self.entities.push(entity);
        self.values.push(value);
        None
    }

    pub fn remove(&mut self, entity: Entity) -> Option<T> {
        let row = self.row(entity)?;
        self.sparse[entity.index() as usize] = EMPTY;
        self.entities.swap_remove(row);
        if let Some(moved) = self.entities.get(row) {
            self.sparse[moved.index() as usize] = row as u32;
        }
        Some(self.values.swap_remove(row))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (Entity, &T)> + DoubleEndedIterator {
        Self::read_rows(Some(self))
    }

    pub fn iter_mut(
        &mut self,
    ) -> impl ExactSizeIterator<Item = (Entity, &mut T)> + DoubleEndedIterator {
        Self::write_rows(Some(self))
    }

    pub fn read_rows(
        table: Option<&Self>,
    ) -> impl ExactSizeIterator<Item = (Entity, &T)> + DoubleEndedIterator {
        let (ids, values): (&[Entity], &[T]) = match table {
            Some(t) => (&t.entities, &t.values),
            None => (&[], &[]),
        };
        ids.iter().copied().zip(values)
    }

    pub fn write_rows(
        table: Option<&mut Self>,
    ) -> impl ExactSizeIterator<Item = (Entity, &mut T)> + DoubleEndedIterator {
        let (ids, values): (&[Entity], &mut [T]) = match table {
            Some(t) => (&t.entities, &mut t.values),
            None => (&[], &mut []),
        };
        ids.iter().copied().zip(values)
    }
}

trait ErasedTable: Any {
    fn detach(&mut self, entity: Entity);
    fn clear(&mut self);
}

impl<T: 'static> ErasedTable for Table<T> {
    fn detach(&mut self, entity: Entity) {
        self.remove(entity);
    }

    fn clear(&mut self) {
        self.sparse.clear();
        self.entities.clear();
        self.values.clear();
    }
}

// Type lookups happen once per column per query. The vector gives deterministic
// teardown order and allows disjoint borrowing with safe slice APIs.
#[derive(Default)]
pub(crate) struct Tables {
    indices: HashMap<TypeId, usize>,
    columns: Vec<Box<dyn ErasedTable>>,
}

type Pair<'a, A, B> = (&'a mut Table<A>, &'a mut Table<B>);

impl Tables {
    pub fn ensure<T: 'static>(&mut self) -> &mut Table<T> {
        let index = *self.indices.entry(TypeId::of::<T>()).or_insert_with(|| {
            let index = self.columns.len();
            self.columns.push(Box::new(Table::<T>::new()));
            index
        });
        Self::typed_mut(&mut *self.columns[index])
    }

    fn typed_mut<T: 'static>(column: &mut dyn ErasedTable) -> &mut Table<T> {
        (column as &mut dyn Any)
            .downcast_mut()
            .expect("column type matches its TypeId")
    }

    pub fn get<T: 'static>(&self) -> Option<&Table<T>> {
        let index = *self.indices.get(&TypeId::of::<T>())?;
        (&*self.columns[index] as &dyn Any).downcast_ref()
    }

    pub fn get_mut<T: 'static>(&mut self) -> Option<&mut Table<T>> {
        let index = *self.indices.get(&TypeId::of::<T>())?;
        Some(Self::typed_mut(&mut *self.columns[index]))
    }

    pub fn pair_mut<A: 'static, B: 'static>(
        &mut self,
    ) -> Result<Option<Pair<'_, A, B>>, QueryConflict> {
        let a = TypeId::of::<A>();
        let b = TypeId::of::<B>();
        if a == b {
            return Err(QueryConflict {
                component: std::any::type_name::<A>(),
            });
        }
        let (Some(&i), Some(&j)) = (self.indices.get(&a), self.indices.get(&b)) else {
            return Ok(None);
        };
        let [left, right] = self
            .columns
            .get_disjoint_mut([i, j])
            .expect("distinct registered columns");
        Ok(Some((
            Self::typed_mut(&mut **left),
            Self::typed_mut(&mut **right),
        )))
    }

    pub fn detach(&mut self, entity: Entity) {
        for column in &mut self.columns {
            column.detach(entity);
        }
    }

    pub fn clear(&mut self) {
        for column in &mut self.columns {
            column.clear();
        }
    }
}
