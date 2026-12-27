//! Queries over the world: per-chunk slices and per-entity iteration.
//!
//! A query is a tuple of `&T` and `&mut T`. Chunk iteration yields one contiguous slice per
//! component, which is the fast path (vectorizable and parallelizable).

use std::any::TypeId;

use atlas_core::{err, Result};

use atlas_jobs::JobSystem;

use crate::archetype::{Archetype, Chunk};
use crate::commands::Commands;
use crate::component::{Column, Component};
use crate::enable::{for_each_run, masks, Disabled, Masks};
use crate::entity::Entity;
use crate::errors;
use crate::items::Items;
use crate::lod::Due;
use crate::part::Slot;
use crate::world::World;

/// Query item: `&T` or `&mut T`.
pub trait QueryItem {
    /// Slice of a chunk.
    type Slice<'a>: Send;
    /// Per-entity value.
    type Item<'b>;
    /// Component type it reads or writes.
    fn component_id() -> TypeId;
    /// Name of the component type.
    fn component_name() -> &'static str;
    /// Returns whether it needs write access.
    const MUTABLE: bool;
    /// Gets the slice of a column.
    fn slice(column: &mut Box<dyn Column>) -> Option<Self::Slice<'_>>;
    /// Gets the slice from what a [`WorldPart`](crate::WorldPart) holds of a column: a read
    /// accepts a shared or an owned column, a write needs an owned one.
    #[doc(hidden)]
    fn slice_slot<'a, 'w: 'a>(slot: &'a mut Slot<'w>) -> Option<Self::Slice<'a>>;
    /// Length of the slice.
    fn slice_len(slice: &Self::Slice<'_>) -> usize;
    /// Splits the slice at `mid` (at most its length).
    #[doc(hidden)]
    fn split_at(slice: Self::Slice<'_>, mid: usize) -> (Self::Slice<'_>, Self::Slice<'_>);
    /// Value at row `row`.
    fn row<'a, 'b>(slice: &'b mut Self::Slice<'a>, row: usize) -> Self::Item<'b>
    where
        'a: 'b;
}

impl<T: Component> QueryItem for &T {
    type Slice<'a> = &'a [T];
    type Item<'b> = &'b T;
    const MUTABLE: bool = false;

    fn component_id() -> TypeId {
        TypeId::of::<T>()
    }

    fn component_name() -> &'static str {
        std::any::type_name::<T>()
    }

    fn slice(column: &mut Box<dyn Column>) -> Option<&[T]> {
        column.as_any().downcast_ref::<Vec<T>>().map(Vec::as_slice)
    }

    fn slice_slot<'a, 'w: 'a>(slot: &'a mut Slot<'w>) -> Option<&'a [T]> {
        let column: &'a (dyn Column + 'static) = match slot {
            Slot::Read(column) => *column,
            Slot::Write { column, .. } => &**column,
        };
        column.as_any().downcast_ref::<Vec<T>>().map(Vec::as_slice)
    }

    fn slice_len(slice: &&[T]) -> usize {
        slice.len()
    }

    fn split_at(slice: Self::Slice<'_>, mid: usize) -> (Self::Slice<'_>, Self::Slice<'_>) {
        slice.split_at(mid)
    }

    fn row<'a, 'b>(slice: &'b mut &'a [T], row: usize) -> &'b T
    where
        'a: 'b,
    {
        &slice[row]
    }
}

impl<T: Component> QueryItem for &mut T {
    type Slice<'a> = &'a mut [T];
    type Item<'b> = &'b mut T;
    const MUTABLE: bool = true;

    fn component_id() -> TypeId {
        TypeId::of::<T>()
    }

    fn component_name() -> &'static str {
        std::any::type_name::<T>()
    }

    fn slice(column: &mut Box<dyn Column>) -> Option<&mut [T]> {
        column
            .as_any_mut()
            .downcast_mut::<Vec<T>>()
            .map(Vec::as_mut_slice)
    }

    fn slice_slot<'a, 'w: 'a>(slot: &'a mut Slot<'w>) -> Option<&'a mut [T]> {
        match slot {
            Slot::Write { column, .. } => column
                .as_any_mut()
                .downcast_mut::<Vec<T>>()
                .map(Vec::as_mut_slice),
            Slot::Read(_) => None,
        }
    }

    fn slice_len(slice: &&mut [T]) -> usize {
        slice.len()
    }

    fn split_at(slice: Self::Slice<'_>, mid: usize) -> (Self::Slice<'_>, Self::Slice<'_>) {
        slice.split_at_mut(mid)
    }

    #[expect(clippy::mut_mut, reason = "required by the query iteration interface")]
    fn row<'a, 'b>(slice: &'b mut &'a mut [T], row: usize) -> &'b mut T
    where
        'a: 'b,
    {
        &mut slice[row]
    }
}

/// Query: tuple of items (up to 6) over distinct components.
pub trait Query {
    /// Slices of a chunk, one per item.
    type Slices<'a>: Send;
    /// Values of an entity, one per item.
    type Item<'b>;
    /// Accessed types.
    fn component_ids() -> Items<TypeId>;
    /// Names of the accessed types, in the same order (for error messages).
    fn component_names() -> Items<&'static str>;
    /// For each item, whether it requests write access.
    fn mutability() -> Items<bool>;
    /// Takes the slices of a chunk; `indices` gives the column of each item.
    fn fetch<'a>(columns: &'a mut [Box<dyn Column>], indices: &[usize])
        -> Option<Self::Slices<'a>>;
    /// Takes the slices of a chunk of a [`WorldPart`](crate::WorldPart); `indices` gives the
    /// slot of each item.
    #[doc(hidden)]
    fn fetch_slots<'a, 'w: 'a>(
        slots: &'a mut [Option<Slot<'w>>],
        indices: &[usize],
    ) -> Option<Self::Slices<'a>>;
    /// Number of entities in the slices.
    fn len(slices: &Self::Slices<'_>) -> usize;
    /// Splits every slice at row `mid` (at most their length).
    #[doc(hidden)]
    fn split_at(slices: Self::Slices<'_>, mid: usize) -> (Self::Slices<'_>, Self::Slices<'_>);
    /// Values at row `row`.
    fn row<'a, 'b>(slices: &'b mut Self::Slices<'a>, row: usize) -> Self::Item<'b>
    where
        'a: 'b;
}

macro_rules! impl_query {
    ($n:literal; $($q:ident $i:tt),+) => {
        impl<$($q: QueryItem),+> Query for ($($q,)+) {
            type Slices<'a> = ($($q::Slice<'a>,)+);
            type Item<'b> = ($($q::Item<'b>,)+);

            fn mutability() -> Items<bool> {
                Items::new([$($q::MUTABLE),+])
            }

            fn component_names() -> Items<&'static str> {
                Items::new([$($q::component_name()),+])
            }

            fn component_ids() -> Items<TypeId> {
                Items::new([$($q::component_id()),+])
            }

            fn fetch<'a>(
                columns: &'a mut [Box<dyn Column>],
                indices: &[usize],
            ) -> Option<Self::Slices<'a>> {
                let picked: [&'a mut Box<dyn Column>; $n] =
                    columns.get_disjoint_mut([$(*indices.get($i)?),+]).ok()?;
                let mut picked = picked.into_iter();
                Some(($($q::slice(picked.next()?)?,)+))
            }

            fn fetch_slots<'a, 'w: 'a>(
                slots: &'a mut [Option<Slot<'w>>],
                indices: &[usize],
            ) -> Option<Self::Slices<'a>> {
                let picked: [&'a mut Option<Slot<'w>>; $n] =
                    slots.get_disjoint_mut([$(*indices.get($i)?),+]).ok()?;
                let mut picked = picked.into_iter();
                Some(($($q::slice_slot(picked.next()?.as_mut()?)?,)+))
            }

            fn len(slices: &Self::Slices<'_>) -> usize {
                [$($q::slice_len(&slices.$i)),+][0]
            }

            fn split_at(slices: Self::Slices<'_>, mid: usize) -> (Self::Slices<'_>, Self::Slices<'_>) {
                let parts = ($($q::split_at(slices.$i, mid),)+);
                (($(parts.$i.0,)+), ($(parts.$i.1,)+))
            }

            fn row<'a, 'b>(slices: &'b mut Self::Slices<'a>, row: usize) -> Self::Item<'b>
            where
                'a: 'b,
            {
                ($($q::row(&mut slices.$i, row),)+)
            }
        }
    };
}

impl_query!(1; A 0);
impl_query!(2; A 0, B 1);
impl_query!(3; A 0, B 1, C 2);
impl_query!(4; A 0, B 1, C 2, D 3);
impl_query!(5; A 0, B 1, C 2, D 3, E 4);
impl_query!(6; A 0, B 1, C 2, D 3, E 4, F 5);

pub(crate) fn check_distinct(ids: &[TypeId], names: &[&'static str]) -> Result<()> {
    match (1..ids.len()).find(|&i| ids[..i].contains(&ids[i])) {
        Some(repeated) => Err(err!(errors::QUERY_ALIASING, component = names[repeated])),
        None => Ok(()),
    }
}

/// Which chunks a query visits besides those that have the requested components.
#[derive(Clone, Copy, Default)]
struct Filter {
    /// Only the chunks whose turn it is in this step.
    due: Option<Due>,
    /// Only the chunks whose component column changed at `since` or later.
    changed: Option<(TypeId, u64)>,
    /// Also the entities on which a queried component is disabled.
    with_disabled: bool,
}

/// Marks the columns a query asked for with `&mut` as modified at `tick`; `indices` gives the
/// column of each of its components.
#[inline]
pub(crate) fn mark(changed: &mut [u64], indices: &Items<usize>, mutable: &Items<bool>, tick: u64) {
    for (&column, &is_mut) in indices.iter().zip(mutable.iter()) {
        if is_mut {
            changed[column] = tick;
        }
    }
}

/// A query over one world: what is the same for all its chunks. Nothing of it asks for memory.
struct Visit<'d> {
    wanted: Items<TypeId>,
    mutable: Items<bool>,
    masks: Masks<'d>,
    tick: u64,
    filter: Filter,
}

/// Where the columns of a query are in one archetype.
#[derive(Clone, Copy)]
struct Columns {
    indices: Items<usize>,
    /// The column whose change the filter asks for, and since when.
    changed: Option<(usize, u64)>,
}

impl<'d> Visit<'d> {
    fn new<Q: Query>(disabled: &'d Disabled, tick: u64, filter: Filter) -> Result<Self> {
        let wanted = Q::component_ids();
        check_distinct(&wanted, &Q::component_names())?;
        let masks = if filter.with_disabled {
            None
        } else {
            masks(disabled, &wanted)
        };
        Ok(Self {
            wanted,
            mutable: Q::mutability(),
            masks,
            tick,
            filter,
        })
    }

    /// The columns in this archetype, or `None` when it lacks a component. Inline: as a call it cost
    /// 10 ns for each archetype.
    #[inline]
    fn columns(&self, arch: &Archetype) -> Option<Columns> {
        let changed = match self.filter.changed {
            Some((id, since)) => Some((arch.column_index(id)?, since)),
            None => None,
        };
        let indices = self.wanted.try_map(|id| arch.column_index(id))?;
        Some(Columns { indices, changed })
    }

    /// Visits a chunk that has entities and passes the filter: one call per run of rows whose
    /// queried components are enabled (unless the filter asks for disabled ones too). The columns
    /// asked for with `&mut` are marked before.
    #[inline]
    fn chunk<'w, Q: Query>(
        &self,
        columns: &Columns,
        chunk: &'w mut Chunk,
        f: &mut impl FnMut(&'w [Entity], Q::Slices<'w>),
    ) {
        if chunk.entities.is_empty()
            || self
                .filter
                .due
                .as_ref()
                .is_some_and(|due| !due.has(chunk.lod, chunk.phase))
            || (columns.changed).is_some_and(|(column, since)| chunk.changed[column] < since)
        {
            return;
        }
        if let Some(slices) = Q::fetch(&mut chunk.columns, &columns.indices) {
            mark(
                &mut chunk.changed,
                &columns.indices,
                &self.mutable,
                self.tick,
            );
            for_each_run::<Q>(&chunk.entities, slices, &self.masks, f);
        }
    }
}

/// Visits the chunks of the query one after the other.
fn visit_chunks<'w, Q: Query>(
    archetypes: &'w mut [Archetype],
    disabled: &Disabled,
    tick: u64,
    filter: Filter,
    f: &mut impl FnMut(&'w [Entity], Q::Slices<'w>),
) -> Result<()> {
    let visit = Visit::new::<Q>(disabled, tick, filter)?;
    for arch in archetypes {
        if let Some(columns) = visit.columns(arch) {
            for chunk in &mut arch.chunks {
                visit.chunk::<Q>(&columns, chunk, f);
            }
        }
    }
    Ok(())
}

impl World {
    fn visit<Q: Query>(
        &mut self,
        filter: Filter,
        f: &mut impl FnMut(&[Entity], Q::Slices<'_>),
    ) -> Result<()> {
        visit_chunks::<Q>(&mut self.archetypes, &self.disabled, self.tick, filter, f)
    }

    fn due(&self) -> Filter {
        Filter {
            due: Some(self.due_now()),
            ..Filter::default()
        }
    }

    /// Iterates entities by chunk: `f` receives the chunk's entities and one slice per component.
    /// Entities on which a queried component is disabled are left out: a chunk that has some is
    /// given as several calls, one per run of enabled rows.
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn for_each_chunk<Q: Query>(
        &mut self,
        mut f: impl FnMut(&[Entity], Q::Slices<'_>),
    ) -> Result<()> {
        self.visit::<Q>(Filter::default(), &mut f)
    }

    /// Like [`World::for_each_chunk`], but also over the entities on which a queried component
    /// is disabled: one call per non-empty chunk.
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn for_each_chunk_with_disabled<Q: Query>(
        &mut self,
        mut f: impl FnMut(&[Entity], Q::Slices<'_>),
    ) -> Result<()> {
        let filter = Filter {
            with_disabled: true,
            ..Filter::default()
        };
        self.visit::<Q>(filter, &mut f)
    }

    /// Like [`World::for_each_chunk`], but only over the entities whose turn it is in this step
    /// of the world ([`World::is_due`]): those of a level with a period are spread over it by
    /// their identifier, and nobody is due in a tick in which the world does not run.
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn for_each_chunk_due<Q: Query>(
        &mut self,
        mut f: impl FnMut(&[Entity], Q::Slices<'_>),
    ) -> Result<()> {
        let filter = self.due();
        self.visit::<Q>(filter, &mut f)
    }

    /// Like [`World::for_each_chunk`], but only over the chunks whose `C` column changed at tick
    /// `since` or later (chunk granularity: a chunk may appear even if not every entity changed).
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn for_each_chunk_changed<Q: Query, C: Component>(
        &mut self,
        since: u64,
        mut f: impl FnMut(&[Entity], Q::Slices<'_>),
    ) -> Result<()> {
        let filter = Filter {
            changed: Some((TypeId::of::<C>(), since)),
            ..Filter::default()
        };
        self.visit::<Q>(filter, &mut f)
    }

    /// Like [`World::for_each_chunk`], but spreads the chunks across the threads of `jobs`.
    /// The result does not depend on the thread count as long as `f` only touches what it receives.
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn par_for_each_chunk<Q: Query>(
        &mut self,
        jobs: &JobSystem,
        f: impl Fn(&[Entity], Q::Slices<'_>) + Sync,
    ) -> Result<()> {
        self.par_visit::<Q>(jobs, Filter::default(), &f)
    }

    /// Like [`World::par_for_each_chunk`], but every chunk job also receives its own
    /// [`Commands`] buffer. The buffers are merged with [`Commands::merge_canonical`] in chunk
    /// order, so the returned queue does not depend on the thread count; call
    /// [`Commands::set_origin`] for each entity to make it independent of chunking too.
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn par_for_each_chunk_commands<Q: Query>(
        &mut self,
        jobs: &JobSystem,
        f: impl Fn(&[Entity], Q::Slices<'_>, &mut Commands) + Sync,
    ) -> Result<Commands> {
        let mut work = Vec::new();
        visit_chunks::<Q>(
            &mut self.archetypes,
            &self.disabled,
            self.tick,
            Filter::default(),
            &mut |entities, slices| work.push((Some((entities, slices)), Commands::new())),
        )?;
        jobs.parallel_for_each_mut(&mut work, |(item, commands)| {
            if let Some((entities, slices)) = item.take() {
                f(entities, slices, commands);
            }
        });
        Ok(Commands::merge_canonical(
            work.into_iter().map(|(_, commands)| commands).collect(),
        ))
    }

    /// Runs `f` on every chunk across the threads of `jobs` and returns what each call returned,
    /// **in chunk order**: the output of chunk `i` is stored at index `i` (a chunk with disabled
    /// components gives one output per run of enabled rows, in row order), so work stealing may
    /// change which thread runs a chunk but never the content or the order of the results
    /// (refinement R8 of the ECS design).
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn par_map_chunks<Q: Query, T: Send>(
        &mut self,
        jobs: &JobSystem,
        f: impl Fn(&[Entity], Q::Slices<'_>) -> T + Sync,
    ) -> Result<Vec<T>> {
        let mut work = Vec::new();
        visit_chunks::<Q>(
            &mut self.archetypes,
            &self.disabled,
            self.tick,
            Filter::default(),
            &mut |entities, slices| work.push((Some((entities, slices)), None)),
        )?;
        jobs.parallel_for_each_mut(&mut work, |(item, output)| {
            if let Some((entities, slices)) = item.take() {
                *output = Some(f(entities, slices));
            }
        });
        Ok(work.into_iter().filter_map(|(_, output)| output).collect())
    }

    /// Maps every chunk with `map` in parallel and folds the results with `reduce` from the left
    /// in chunk order, starting from `identity`: `reduce(reduce(reduce(identity, r0), r1), r2)`
    /// and so on. The shape of the fold does not depend on the thread count, so a float
    /// reduction has the same bits on 1 thread and on 16 (R8).
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn par_reduce_chunks<Q: Query, T: Send, M>(
        &mut self,
        jobs: &JobSystem,
        identity: T,
        map: M,
        reduce: impl Fn(T, T) -> T,
    ) -> Result<T>
    where
        M: Fn(&[Entity], Q::Slices<'_>) -> T + Sync,
    {
        Ok(self
            .par_map_chunks::<Q, T>(jobs, map)?
            .into_iter()
            .fold(identity, reduce))
    }

    /// Parallel version of [`World::for_each_chunk_due`].
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn par_for_each_chunk_due<Q: Query>(
        &mut self,
        jobs: &JobSystem,
        f: impl Fn(&[Entity], Q::Slices<'_>) + Sync,
    ) -> Result<()> {
        let filter = self.due();
        self.par_visit::<Q>(jobs, filter, &f)
    }

    fn par_visit<Q: Query>(
        &mut self,
        jobs: &JobSystem,
        filter: Filter,
        f: &(impl Fn(&[Entity], Q::Slices<'_>) + Sync),
    ) -> Result<()> {
        let visit = Visit::new::<Q>(&self.disabled, self.tick, filter)?;
        // Without a list of the chunks: a worker that takes an archetype shares out its chunks,
        // and each chunk is one worker's alone.
        jobs.parallel_for_each_mut(&mut self.archetypes, |arch| {
            if let Some(columns) = visit.columns(arch) {
                jobs.parallel_for_each_mut(&mut arch.chunks, |chunk| {
                    visit.chunk::<Q>(&columns, chunk, &mut |entities, slices| f(entities, slices));
                });
            }
        });
        Ok(())
    }

    /// Iterates every entity that has all the components of the query.
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn for_each<Q: Query>(&mut self, f: impl FnMut(Entity, Q::Item<'_>)) -> Result<()> {
        self.each::<Q>(Filter::default(), f)
    }

    /// Like [`World::for_each`], but also over the entities on which a queried component is
    /// disabled.
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn for_each_with_disabled<Q: Query>(
        &mut self,
        f: impl FnMut(Entity, Q::Item<'_>),
    ) -> Result<()> {
        let filter = Filter {
            with_disabled: true,
            ..Filter::default()
        };
        self.each::<Q>(filter, f)
    }

    /// Like [`World::for_each`], but only over the entities whose turn it is
    /// ([`World::for_each_chunk_due`]).
    ///
    /// # Errors
    /// If the query requests the same component more than once.
    pub fn for_each_due<Q: Query>(&mut self, f: impl FnMut(Entity, Q::Item<'_>)) -> Result<()> {
        let filter = self.due();
        self.each::<Q>(filter, f)
    }

    fn each<Q: Query>(
        &mut self,
        filter: Filter,
        mut f: impl FnMut(Entity, Q::Item<'_>),
    ) -> Result<()> {
        self.visit::<Q>(filter, &mut |entities, mut slices| {
            for (row, entity) in entities.iter().enumerate().take(Q::len(&slices)) {
                f(*entity, Q::row(&mut slices, row));
            }
        })
    }
}

#[cfg(test)]
#[path = "query_tests.rs"]
mod tests;
