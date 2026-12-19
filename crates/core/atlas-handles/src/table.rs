//! The table: slots with generations, a free list and a leak report.

use atlas_core::{err, Result};

use crate::errors::{LEAKED, NOT_RESERVED, STALE_HANDLE};
use crate::Handle;

enum State<T> {
    /// Free; `next` continues the free list.
    Free { next: Option<u32> },
    /// A handle was given out but no value stored yet.
    Reserved,
    /// Holds a value.
    Occupied(T),
    /// The generation counter of the slot is exhausted: the slot is never reused, so an old
    /// handle can never match a new object.
    Retired,
}

struct Slot<T> {
    generation: u32,
    state: State<T>,
}

/// Counts of handles still alive in a table, with the table's label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeakReport {
    /// Label the table was created with.
    pub table: &'static str,
    /// Slots holding a value.
    pub live: usize,
    /// Slots reserved but never initialised or released.
    pub reserved: usize,
}

impl LeakReport {
    /// Returns whether nothing is alive.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.live == 0 && self.reserved == 0
    }
}

/// Owns values of type `T` and gives out generational [`Handle`]s to them.
///
/// Freed slots are reused most-recently-freed first, so the handles given out depend only on the
/// sequence of calls. All operations are O(1) except [`HandleTable::iter`].
pub struct HandleTable<T> {
    label: &'static str,
    slots: Vec<Slot<T>>,
    free_head: Option<u32>,
    live: usize,
    reserved: usize,
}

impl<T> HandleTable<T> {
    /// Creates an empty table; `label` names it in errors and leak reports.
    #[must_use]
    pub fn new(label: &'static str) -> Self {
        Self::with_capacity(label, 0)
    }

    /// Creates an empty table with room for `capacity` slots.
    #[must_use]
    pub fn with_capacity(label: &'static str, capacity: usize) -> Self {
        Self {
            label,
            slots: Vec::with_capacity(capacity),
            free_head: None,
            live: 0,
            reserved: 0,
        }
    }

    /// Number of slots holding a value.
    #[must_use]
    pub fn len(&self) -> usize {
        self.live
    }

    /// Returns whether no slot holds a value.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// Number of reserved slots that have no value yet.
    #[must_use]
    pub fn reserved_len(&self) -> usize {
        self.reserved
    }

    fn stale(&self, handle: Handle<T>) -> atlas_core::AtlasError {
        err!(
            STALE_HANDLE,
            table = self.label,
            index = handle.index(),
            generation = handle.generation()
        )
    }

    /// Takes a slot (reusing the most recently freed one) and returns its handle, without
    /// storing a value: the slot is *reserved* until [`HandleTable::insert`] or
    /// [`HandleTable::release`].
    #[must_use = "a reserved handle must be inserted or released"]
    pub fn reserve(&mut self) -> Handle<T> {
        self.reserved += 1;
        if let Some(index) = self.free_head {
            let slot = &mut self.slots[index as usize];
            if let State::Free { next } = slot.state {
                self.free_head = next;
            }
            slot.state = State::Reserved;
            return Handle::new(index, slot.generation);
        }
        let index = u32::try_from(self.slots.len()).unwrap_or(u32::MAX);
        self.slots.push(Slot {
            generation: 0,
            state: State::Reserved,
        });
        Handle::new(index, 0)
    }

    /// Stores the value of a reserved handle.
    ///
    /// # Errors
    /// `ATL-HANDLE-0001` if the handle is stale or foreign; `ATL-HANDLE-0002` if it is live but
    /// not reserved (already inserted).
    pub fn insert(&mut self, handle: Handle<T>, value: T) -> Result<()> {
        let table = self.label;
        let slot = self
            .slots
            .get_mut(handle.index() as usize)
            .filter(|slot| slot.generation == handle.generation());
        let Some(slot) = slot else {
            return Err(self.stale(handle));
        };
        match slot.state {
            State::Reserved => {
                slot.state = State::Occupied(value);
                self.reserved -= 1;
                self.live += 1;
                Ok(())
            }
            State::Occupied(_) => Err(err!(
                NOT_RESERVED,
                table = table,
                index = handle.index(),
                generation = handle.generation()
            )),
            State::Free { .. } | State::Retired => Err(self.stale(handle)),
        }
    }

    /// Stores `value` and returns its handle ([`HandleTable::reserve`] plus
    /// [`HandleTable::insert`]).
    pub fn create(&mut self, value: T) -> Handle<T> {
        let handle = self.reserve();
        let slot = &mut self.slots[handle.index() as usize];
        slot.state = State::Occupied(value);
        self.reserved -= 1;
        self.live += 1;
        handle
    }

    /// Returns the value, or `None` if the handle is stale, foreign or only reserved.
    #[must_use]
    pub fn get(&self, handle: Handle<T>) -> Option<&T> {
        match self.slots.get(handle.index() as usize) {
            Some(Slot {
                generation,
                state: State::Occupied(value),
            }) if *generation == handle.generation() => Some(value),
            _ => None,
        }
    }

    /// Returns the value mutably, or `None` under the same conditions as [`HandleTable::get`].
    #[must_use]
    pub fn get_mut(&mut self, handle: Handle<T>) -> Option<&mut T> {
        match self.slots.get_mut(handle.index() as usize) {
            Some(Slot {
                generation,
                state: State::Occupied(value),
            }) if *generation == handle.generation() => Some(value),
            _ => None,
        }
    }

    /// Returns whether the handle refers to a stored value.
    #[must_use]
    pub fn contains(&self, handle: Handle<T>) -> bool {
        self.get(handle).is_some()
    }

    /// Frees a slot: bumps its generation (retiring the slot if the counter is exhausted) and
    /// puts it on the free list.
    fn free(&mut self, index: u32) {
        let slot = &mut self.slots[index as usize];
        if let Some(next_generation) = slot.generation.checked_add(1) {
            slot.generation = next_generation;
            slot.state = State::Free {
                next: self.free_head,
            };
            self.free_head = Some(index);
        } else {
            slot.state = State::Retired;
        }
    }

    /// Removes and returns the value; the handle (and every copy of it) becomes stale.
    ///
    /// # Errors
    /// `ATL-HANDLE-0001` if the handle is stale, foreign or only reserved (use
    /// [`HandleTable::release`] for those).
    pub fn remove(&mut self, handle: Handle<T>) -> Result<T> {
        let Some(slot) = self
            .slots
            .get_mut(handle.index() as usize)
            .filter(|slot| slot.generation == handle.generation())
        else {
            return Err(self.stale(handle));
        };
        if !matches!(slot.state, State::Occupied(_)) {
            return Err(self.stale(handle));
        }
        let State::Occupied(value) = std::mem::replace(&mut slot.state, State::Reserved) else {
            return Err(self.stale(handle));
        };
        self.live -= 1;
        self.free(handle.index());
        Ok(value)
    }

    /// Gives back a reserved handle that was never initialised.
    ///
    /// # Errors
    /// `ATL-HANDLE-0001` if the handle is stale, foreign or not reserved.
    pub fn release(&mut self, handle: Handle<T>) -> Result<()> {
        let reserved = self.slots.get(handle.index() as usize).is_some_and(|slot| {
            slot.generation == handle.generation() && matches!(slot.state, State::Reserved)
        });
        if !reserved {
            return Err(self.stale(handle));
        }
        self.reserved -= 1;
        self.free(handle.index());
        Ok(())
    }

    /// Iterates the stored values in slot order (ascending index), which is deterministic.
    pub fn iter(&self) -> impl Iterator<Item = (Handle<T>, &T)> + '_ {
        self.slots.iter().enumerate().filter_map(|(index, slot)| {
            if let State::Occupied(value) = &slot.state {
                let index = u32::try_from(index).unwrap_or(u32::MAX);
                Some((Handle::new(index, slot.generation), value))
            } else {
                None
            }
        })
    }

    /// Reports the handles still alive.
    #[must_use]
    pub fn leak_report(&self) -> LeakReport {
        LeakReport {
            table: self.label,
            live: self.live,
            reserved: self.reserved,
        }
    }

    /// Ends the table's life and fails if anything is still alive: tests call this at
    /// teardown so a forgotten release shows up as a failure with the table's label.
    ///
    /// # Errors
    /// `ATL-HANDLE-0003` if any slot still holds a value or is reserved.
    pub fn finish(self) -> Result<()> {
        let report = self.leak_report();
        if report.is_clean() {
            Ok(())
        } else {
            Err(err!(
                LEAKED,
                table = report.table,
                live = report.live,
                reserved = report.reserved
            ))
        }
    }

    /// Test hook: sets the generation of a free or occupied slot.
    #[cfg(test)]
    fn set_generation_for_test(&mut self, index: u32, generation: u32) {
        self.slots[index as usize].generation = generation;
    }
}

#[cfg(test)]
#[path = "table_tests.rs"]
mod tests;
