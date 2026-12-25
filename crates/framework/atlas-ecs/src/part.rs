//! Splitting a world between systems that run at the same time.
//!
//! [`World::split`] takes the access each system declared (the components it reads and the ones
//! it writes) and hands out one [`WorldPart`] per system. A part can only query what its access
//! declares, and the world is split **by column**: a column written by one system goes to that
//! system alone as a mutable reference, a column that is only read goes to every reader as a
//! shared reference, and a column nobody asked for stays out of reach. Two systems whose access
//! conflicts (one writes what the other reads or writes) cannot be split at all. All of this
//! is checked by the borrow checker and by these two rules, with no `unsafe` code: the parts can
//! be moved to different threads and used at the same time, and a system that touches a
//! component it did not declare gets an error instead of a data race.
//!
//! Structural changes (spawning, despawning, adding and removing components) are not possible
//! through a part: they go through [`Commands`](crate::Commands), applied after the systems
//! have finished.
//!
//! A split makes two lists for each part. [`World::split_in`] fills those of an earlier one
//! ([`PartRoom`]), so a caller that splits in every tick asks for no memory.

use std::any::{Any, TypeId};
use std::mem::take;
use std::sync::{Mutex, PoisonError};

use atlas_core::{err, Result};
use atlas_jobs::JobSystem;

use crate::archetype::{Archetype, Chunk};
use crate::component::{Column, Component};
use crate::enable::{for_each_run, masks, Disabled};
use crate::entity::Entity;
use crate::errors::{SPLIT_CONFLICT, UNDECLARED_ACCESS};
use crate::query::{check_distinct, Query};
use crate::recycle::recycle;
use crate::world::World;

/// The components one system reads and the ones it writes.
#[derive(Clone, Debug, Default)]
pub struct Access {
    reads: Vec<(TypeId, &'static str)>,
    writes: Vec<(TypeId, &'static str)>,
}

impl Access {
    /// No access.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a component the system reads.
    #[must_use]
    pub fn reads<T: Component>(mut self) -> Self {
        self.reads
            .push((TypeId::of::<T>(), std::any::type_name::<T>()));
        self
    }

    /// Adds a component the system writes (and may therefore also read).
    #[must_use]
    pub fn writes<T: Component>(mut self) -> Self {
        self.writes
            .push((TypeId::of::<T>(), std::any::type_name::<T>()));
        self
    }

    /// Adds a component the system reads, by type identifier (for callers that only have the
    /// identifier, like a scheduler).
    #[must_use]
    pub fn read_id(mut self, id: TypeId, name: &'static str) -> Self {
        self.reads.push((id, name));
        self
    }

    /// Adds a component the system writes, by type identifier.
    #[must_use]
    pub fn write_id(mut self, id: TypeId, name: &'static str) -> Self {
        self.writes.push((id, name));
        self
    }

    fn writes_id(&self, id: TypeId) -> bool {
        self.writes.iter().any(|(w, _)| *w == id)
    }

    fn reads_id(&self, id: TypeId) -> bool {
        self.reads.iter().any(|(r, _)| *r == id)
    }

    /// Refuses a use of `id` the access does not declare: a write needs `writes`, a read
    /// `reads` or `writes`.
    pub(crate) fn check_id(&self, id: TypeId, name: &'static str, is_mut: bool) -> Result<()> {
        let allowed = if is_mut {
            self.writes_id(id)
        } else {
            self.reads_id(id) || self.writes_id(id)
        };
        if allowed {
            Ok(())
        } else {
            Err(err!(
                UNDECLARED_ACCESS,
                component = name,
                kind = if is_mut { "write" } else { "read" }
            ))
        }
    }

    /// Refuses a query that repeats a component or uses one the access does not declare.
    pub(crate) fn check_query<Q: Query>(&self) -> Result<()> {
        let ids = Q::component_ids();
        let names = Q::component_names();
        check_distinct(&ids, &names)?;
        for ((id, name), is_mut) in ids.iter().zip(names.iter()).zip(Q::mutability().iter()) {
            self.check_id(*id, name, *is_mut)?;
        }
        Ok(())
    }

    /// The name of a component this access shares with `other` in a way that conflicts (it
    /// writes what the other reads or writes, or the other way round).
    fn conflict_with(&self, other: &Self) -> Option<&'static str> {
        self.writes
            .iter()
            .find(|(id, _)| other.writes_id(*id) || other.reads_id(*id))
            .or_else(|| {
                other
                    .writes
                    .iter()
                    .find(|(id, _)| self.reads_id(*id) || self.writes_id(*id))
            })
            .map(|(_, name)| *name)
    }
}

/// What a part holds of one column of one chunk.
#[doc(hidden)]
pub enum Slot<'w> {
    /// Shared with other readers.
    Read(&'w (dyn Column + 'static)),
    /// Owned by this part alone, with the tick of its last modification.
    Write {
        /// The column.
        column: &'w mut (dyn Column + 'static),
        /// The tick at which the column was last modified.
        changed: &'w mut u64,
    },
}

impl Slot<'_> {
    /// The same for a shorter time, after which this one can be used again.
    fn lend(&mut self) -> Slot<'_> {
        match self {
            Self::Read(column) => Slot::Read(*column),
            Self::Write { column, changed } => Slot::Write {
                column: &mut **column,
                changed,
            },
        }
    }
}

/// A chunk of a part. It has one slot for each of its types, after those of the chunk before it.
pub(crate) struct PartOfChunk<'w> {
    entities: &'w [Entity],
    types: &'w [TypeId],
}

/// The room of the lists of a [`WorldPart`], with nothing in it: [`WorldPart::into_room`] gives it
/// and [`World::split_in`] takes it.
#[derive(Default)]
pub struct PartRoom {
    pub(crate) chunks: Vec<PartOfChunk<'static>>,
    pub(crate) slots: Vec<Option<Slot<'static>>>,
}

/// The fewest rows [`WorldPart::map_chunks`] shares out: waking the workers costs more than a few
/// rows of any work.
const SHARED_ROWS: usize = 1024; // fixed: a quarter of a chunk, some tens of microseconds of the slowest work (a script)

/// Marks one column of one chunk as modified in the tick of the world.
pub struct ChangeMark<'c> {
    changed: &'c mut u64,
    tick: u64,
}

impl ChangeMark<'_> {
    /// Marks the column. Nothing else does it: a column written and not marked is a change that
    /// readers of the change ticks do not see.
    pub fn mark(&mut self) {
        // Written once: the marks of several chunks share a cache line, and a write for every row
        // makes the workers wait for each other.
        if *self.changed != self.tick {
            *self.changed = self.tick;
        }
    }
}

/// One column of a [`PartChunk`]: a `Vec<T>` of the component behind `dyn Any`.
pub enum PartColumn<'c> {
    /// The access reads it.
    Read(&'c dyn Any),
    /// The access writes it; it is marked only by the mark that comes with it.
    Write(&'c mut dyn Any, ChangeMark<'c>),
}

/// One chunk of [`WorldPart::map_chunks`]: its entities and the columns of the access,
/// row-aligned, for callers that know the components by identifier.
pub struct PartChunk<'c> {
    entities: &'c [Entity],
    types: &'c [TypeId],
    slots: &'c mut [Option<Slot<'c>>],
    tick: u64,
}

impl<'c> PartChunk<'c> {
    /// The entities of the chunk, in row order. Those on which a component is disabled are
    /// among them.
    #[must_use]
    pub fn entities(&self) -> &'c [Entity] {
        self.entities
    }

    /// Takes the column of the component `id` out, so that several can be used at once; `None`
    /// for one taken before or that the access does not declare.
    pub fn take(&mut self, id: TypeId) -> Option<PartColumn<'c>> {
        let index = self.types.binary_search(&id).ok()?;
        Some(match self.slots.get_mut(index)?.take()? {
            Slot::Read(column) => PartColumn::Read(column.as_any()),
            Slot::Write { column, changed } => {
                let tick = self.tick;
                PartColumn::Write(column.as_any_mut(), ChangeMark { changed, tick })
            }
        })
    }
}

/// The part of a world one system may use: the columns of its access, nothing else.
pub struct WorldPart<'w> {
    access: &'w Access,
    tick: u64,
    disabled: &'w Disabled,
    chunks: Vec<PartOfChunk<'w>>,
    /// What the part has of every column of its chunks, one chunk after the other.
    slots: Vec<Option<Slot<'w>>>,
}

impl World {
    /// Splits the world into one [`WorldPart`] per access, to run the systems at the same time.
    ///
    /// # Errors
    /// `ATL-ECS-0005` if two accesses conflict (one writes a component the other reads or
    /// writes); nothing is split then.
    pub fn split<'w>(
        &'w mut self,
        accesses: impl IntoIterator<Item = &'w Access>,
    ) -> Result<Vec<WorldPart<'w>>> {
        let mut parts = Vec::new();
        let accesses = accesses.into_iter().map(|a| (a, PartRoom::default()));
        self.split_in(accesses, &mut parts)?;
        Ok(parts)
    }

    /// [`World::split`] into `parts`, emptied first, with the room of earlier parts. When the
    /// rooms and `parts` are large enough it asks for no memory. Any room serves any access: what
    /// a part holds never depends on it.
    ///
    /// # Errors
    /// As [`World::split`]; `parts` is empty then.
    pub fn split_in<'w>(
        &'w mut self,
        accesses: impl IntoIterator<Item = (&'w Access, PartRoom)>,
        parts: &mut Vec<WorldPart<'w>>,
    ) -> Result<()> {
        let tick = self.tick;
        let disabled = &self.disabled;
        parts.clear();
        parts.extend(accesses.into_iter().map(|(access, room)| WorldPart {
            access,
            tick,
            disabled,
            chunks: room.chunks,
            slots: room.slots,
        }));
        let conflict = parts.iter().enumerate().find_map(|(i, a)| {
            let mut others = parts[i + 1..].iter();
            others.find_map(|b| a.access.conflict_with(b.access))
        });
        if let Some(component) = conflict {
            parts.clear();
            return Err(err!(SPLIT_CONFLICT, component = component));
        }
        for Archetype { types, chunks, .. } in &mut self.archetypes {
            let types: &[TypeId] = types;
            for Chunk {
                entities,
                columns,
                changed,
                ..
            } in chunks
            {
                if entities.is_empty() {
                    continue;
                }
                for part in &mut *parts {
                    part.slots
                        .resize_with(part.slots.len() + types.len(), || None);
                }
                let columns = types.iter().zip(columns).zip(changed);
                for (index, ((id, column), changed)) in columns.enumerate() {
                    let writer = parts.iter_mut().find(|part| part.access.writes_id(*id));
                    if let Some(part) = writer {
                        let column = &mut **column;
                        part.last_slots(types)[index] = Some(Slot::Write { column, changed });
                    } else {
                        let shared: &(dyn Column + 'static) = &**column;
                        for part in &mut *parts {
                            if part.access.reads_id(*id) {
                                part.last_slots(types)[index] = Some(Slot::Read(shared));
                            }
                        }
                    }
                }
                for part in &mut *parts {
                    if part.last_slots(types).iter().any(Option::is_some) {
                        part.chunks.push(PartOfChunk { entities, types });
                    } else {
                        part.slots.truncate(part.slots.len() - types.len());
                    }
                }
            }
        }
        Ok(())
    }
}

impl<'w> WorldPart<'w> {
    /// The slots of the chunk added last, one for each of its `types`.
    fn last_slots(&mut self, types: &[TypeId]) -> &mut [Option<Slot<'w>>] {
        let first = self.slots.len() - types.len();
        &mut self.slots[first..]
    }

    /// The lists of the part, empty, for a later [`World::split_in`].
    #[must_use]
    pub fn into_room(self) -> PartRoom {
        PartRoom {
            chunks: recycle(self.chunks),
            slots: recycle(self.slots),
        }
    }
}

impl WorldPart<'_> {
    /// The access this part was made for.
    #[must_use]
    pub fn access(&self) -> &Access {
        self.access
    }

    /// Iterates entities by chunk like [`World::for_each_chunk`], over the columns of this part
    /// (entities on which a queried component is disabled are left out, as there).
    ///
    /// # Errors
    /// `ATL-ECS-0006` if the query reads or writes a component the access did not declare,
    /// `ATL-ECS-0002` if it names the same component twice.
    pub fn for_each_chunk<Q: Query>(
        &mut self,
        mut f: impl FnMut(&[Entity], Q::Slices<'_>),
    ) -> Result<()> {
        self.access.check_query::<Q>()?;
        let wanted = Q::component_ids();
        let mutable = Q::mutability();
        let masks = masks(self.disabled, &wanted);
        let tick = self.tick;
        let mut rest = self.slots.as_mut_slice();
        for chunk in &self.chunks {
            let (slots, after) = take(&mut rest).split_at_mut(chunk.types.len());
            rest = after;
            let Some(indices) = wanted.try_map(|id| chunk.types.binary_search(&id).ok()) else {
                continue;
            };
            // Mark the columns that are asked for with `&mut` before the slices borrow them.
            for (&column, &is_mut) in indices.iter().zip(mutable.iter()) {
                if let (true, Some(Slot::Write { changed, .. })) = (is_mut, slots[column].as_mut())
                {
                    **changed = tick;
                }
            }
            let entities = chunk.entities;
            if let Some(slices) = Q::fetch_slots(slots, &indices) {
                for_each_run::<Q>(entities, slices, &masks, &mut f);
            }
        }
        Ok(())
    }

    /// Runs `f` on every chunk that has all the components of the access, at the same time on the
    /// workers of `jobs` (without them, or for a few rows, one after the other on this thread),
    /// and gives the results in chunk order, the same at any thread count. Which entities share a
    /// chunk depends on how the world is stored. It makes a few lists, the same number for any
    /// number of chunks.
    pub fn map_chunks<R: Send>(
        &mut self,
        jobs: Option<&JobSystem>,
        f: impl Fn(PartChunk<'_>) -> R + Sync,
    ) -> Vec<R> {
        let Self {
            access,
            tick,
            chunks,
            slots,
            ..
        } = self;
        // Lent for this walk: a column that is taken is in the part again for the next one.
        let lent = slots.iter_mut().map(|slot| Some(slot.as_mut()?.lend()));
        let mut lent: Vec<Option<Slot<'_>>> = lent.collect();
        let mut rest = lent.as_mut_slice();
        let mut work: Vec<(Option<PartChunk<'_>>, Option<R>)> = Vec::with_capacity(chunks.len());
        let mut rows = 0;
        for &PartOfChunk { entities, types } in &*chunks {
            let (slots, after) = take(&mut rest).split_at_mut(types.len());
            rest = after;
            let mut ids = access.reads.iter().chain(&access.writes);
            if ids.all(|(id, _)| types.binary_search(id).is_ok()) {
                rows += entities.len();
                let tick = *tick;
                let chunk = PartChunk {
                    entities,
                    types,
                    slots,
                    tick,
                };
                work.push((Some(chunk), None));
            }
        }
        let run = |(chunk, out): &mut (Option<PartChunk<'_>>, Option<R>)| {
            *out = chunk.take().map(&f);
        };
        match jobs {
            Some(jobs) if work.len() > 1 && rows >= SHARED_ROWS => {
                // Each worker takes the next chunk when it is done with one: few and long
                // pieces of work, which halving the list would share out unevenly.
                let queue = Mutex::new(work.iter_mut());
                let next = || queue.lock().unwrap_or_else(PoisonError::into_inner).next();
                jobs.parallel_for(jobs.threads(), 1, |_| {
                    while let Some(chunk) = next() {
                        run(chunk);
                    }
                });
            }
            _ => work.iter_mut().for_each(run),
        }
        work.into_iter().filter_map(|(_, out)| out).collect()
    }

    /// Iterates every entity that has all the components of the query, like
    /// [`World::for_each`].
    ///
    /// # Errors
    /// As [`WorldPart::for_each_chunk`].
    pub fn for_each<Q: Query>(&mut self, mut f: impl FnMut(Entity, Q::Item<'_>)) -> Result<()> {
        self.for_each_chunk::<Q>(|entities, mut slices| {
            for (row, entity) in entities.iter().enumerate().take(Q::len(&slices)) {
                f(*entity, Q::row(&mut slices, row));
            }
        })
    }
}
