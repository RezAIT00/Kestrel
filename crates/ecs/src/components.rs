use crate::entity::Entities;
use crate::storage::{Table, Tables};
use crate::{Entity, QueryConflict};

/// Component access when the world is split into independent borrows.
/// Use [`World::split`](crate::World::split) to also access resources and events.
#[derive(Default)]
pub struct Components {
    pub(crate) entities: Entities,
    pub(crate) tables: Tables,
}

impl Components {
    /// Look up one entity, checking its full generation.
    pub fn get<T: 'static>(&self, entity: Entity) -> Option<&T> {
        self.tables.get()?.get(entity)
    }

    /// Mutably borrow one component.
    pub fn get_mut<T: 'static>(&mut self, entity: Entity) -> Option<&mut T> {
        self.tables.get_mut()?.get_mut(entity)
    }

    /// Iterate all rows of one type in dense order.
    pub fn query<T: 'static>(
        &self,
    ) -> impl ExactSizeIterator<Item = (Entity, &T)> + DoubleEndedIterator {
        Table::read_rows(self.tables.get())
    }

    /// Mutably iterate all rows of one type in dense order.
    pub fn query_mut<T: 'static>(
        &mut self,
    ) -> impl ExactSizeIterator<Item = (Entity, &mut T)> + DoubleEndedIterator {
        Table::write_rows(self.tables.get_mut())
    }

    /// Read matching components in the smaller table's order, preferring A on ties.
    /// Equal types are legal for a shared join.
    pub fn query2<A: 'static, B: 'static>(&self) -> impl Iterator<Item = (Entity, &A, &B)> {
        let pair = self.tables.get::<A>().zip(self.tables.get::<B>());
        let (left, right) = match pair {
            Some((a, b)) if b.len() < a.len() => (None, pair),
            _ => (pair, None),
        };
        let from_a = left
            .into_iter()
            .flat_map(|(a, b)| a.iter().filter_map(move |(e, x)| Some((e, x, b.join(e)?))));
        let from_b = right
            .into_iter()
            .flat_map(|(a, b)| b.iter().filter_map(move |(e, y)| Some((e, a.join(e)?, y))));
        from_a.chain(from_b)
    }

    /// Mutable A plus shared B, in A's dense order. An absent type gives an
    /// empty iterator. A repeated type always gives [`QueryConflict`].
    pub fn query2_mut<A: 'static, B: 'static>(
        &mut self,
    ) -> Result<impl Iterator<Item = (Entity, &mut A, &B)>, QueryConflict> {
        let pair = self.tables.pair_mut::<A, B>()?;
        Ok(pair.into_iter().flat_map(|(a, b)| {
            let b = &*b;
            a.iter_mut()
                .filter_map(move |(e, x)| Some((e, x, b.join(e)?)))
        }))
    }

    /// Write A and read B, visiting the smaller table (A on ties). Prefer
    /// this callback over [`Self::query2_mut`] when B is much sparser than A.
    pub fn for_each_mut_read<A: 'static, B: 'static>(
        &mut self,
        mut visit: impl FnMut(Entity, &mut A, &B),
    ) -> Result<(), QueryConflict> {
        self.for_each_mut_mut::<A, B>(|e, a, b| visit(e, a, b))
    }

    /// Mutate two distinct types in the smaller table's order (A on ties).
    /// The callback's loans end each row, allowing safe random access to B or A.
    pub fn for_each_mut_mut<A: 'static, B: 'static>(
        &mut self,
        mut visit: impl FnMut(Entity, &mut A, &mut B),
    ) -> Result<(), QueryConflict> {
        if let Some((a, b)) = self.tables.pair_mut::<A, B>()? {
            if a.len() <= b.len() {
                for (e, x) in a.iter_mut() {
                    if let Some(y) = b.join_mut(e) {
                        visit(e, x, y);
                    }
                }
            } else {
                for (e, y) in b.iter_mut() {
                    if let Some(x) = a.join_mut(e) {
                        visit(e, x, y);
                    }
                }
            }
        }
        Ok(())
    }
}
