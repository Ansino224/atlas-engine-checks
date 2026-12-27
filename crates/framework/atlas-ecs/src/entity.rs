//! Entity identifiers with generations.

/// Entity identifier: index plus generation (prevents reusing a stale identifier).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Entity {
    index: u32,
    generation: u32,
}

impl Entity {
    /// Slot index.
    #[must_use]
    pub fn index(self) -> u32 {
        self.index
    }

    /// Generation of the slot when the entity was created.
    #[must_use]
    pub fn generation(self) -> u32 {
        self.generation
    }
}
use atlas_core::{err, Result};

use crate::errors;

/// Internal state of the identifier allocator: it rebuilds a world with **the same
/// entities and the same slot reuse order**.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllocatorState {
    /// Current generation of each slot.
    pub generations: Vec<u32>,
    /// Whether each slot is alive.
    pub alive: Vec<bool>,
    /// Free slots, in the order they will be reused (the last one comes out first).
    pub free: Vec<u32>,
}

/// Allocates and recycles entity identifiers.
#[derive(Default, Debug)]
pub struct EntityAllocator {
    generations: Vec<u32>,
    alive: Vec<bool>,
    free: Vec<u32>,
    alive_count: usize,
}

impl EntityAllocator {
    /// Internal state, to store it in a snapshot.
    #[must_use]
    pub fn state(&self) -> AllocatorState {
        AllocatorState {
            generations: self.generations.clone(),
            alive: self.alive.clone(),
            free: self.free.clone(),
        }
    }

    /// Rebuilds the allocator from a saved state, checking that it is consistent.
    ///
    /// # Errors
    /// `ATL-ECS-0004` if the sizes do not match or the free list does not correspond to the dead
    /// slots.
    pub fn from_state(state: AllocatorState) -> Result<Self> {
        let bad = |reason: &str| err!(errors::BAD_ALLOCATOR_STATE, reason = reason);
        if state.generations.len() != state.alive.len() {
            return Err(bad("slot arrays differ in length"));
        }
        let mut listed = vec![false; state.alive.len()];
        for &index in &state.free {
            let i = index as usize;
            match (state.alive.get(i), listed.get_mut(i)) {
                (Some(false), Some(seen)) if !*seen => *seen = true,
                (Some(true), _) => return Err(bad("a free slot is alive")),
                (Some(false), _) => return Err(bad("a slot is listed twice")),
                _ => return Err(bad("a free slot is out of range")),
            }
        }
        if state
            .alive
            .iter()
            .zip(&listed)
            .any(|(alive, seen)| !alive && !seen)
        {
            return Err(bad("a dead slot is not in the free list"));
        }
        let alive_count = state.alive.iter().filter(|a| **a).count();
        Ok(Self {
            generations: state.generations,
            alive: state.alive,
            free: state.free,
            alive_count,
        })
    }

    /// Slots of the index, live and free (for the memory report).
    pub(crate) fn slot_count(&self) -> usize {
        self.generations.len()
    }

    /// Bytes allocated by the index arrays: generations, alive flags and the free list.
    pub(crate) fn allocated_bytes(&self) -> usize {
        self.generations.capacity() * std::mem::size_of::<u32>()
            + self.alive.capacity() * std::mem::size_of::<bool>()
            + self.free.capacity() * std::mem::size_of::<u32>()
    }

    /// Live entities in index order.
    #[must_use]
    pub fn alive_entities(&self) -> Vec<Entity> {
        self.alive
            .iter()
            .enumerate()
            .filter(|(_, alive)| **alive)
            .map(|(i, _)| Entity {
                index: u32::try_from(i).unwrap_or(u32::MAX),
                generation: self.generations[i],
            })
            .collect()
    }

    /// Creates a new entity, reusing a free slot if there is one.
    pub fn allocate(&mut self) -> Entity {
        self.alive_count += 1;
        if let Some(index) = self.free.pop() {
            self.alive[index as usize] = true;
            return Entity {
                index,
                generation: self.generations[index as usize],
            };
        }
        let index = u32::try_from(self.generations.len()).unwrap_or(u32::MAX);
        self.generations.push(0);
        self.alive.push(true);
        Entity {
            index,
            generation: 0,
        }
    }

    /// How many more entities can live before the 32-bit identifiers run out.
    pub(crate) fn room(&self) -> usize {
        self.free.len() + (u32::MAX as usize).saturating_sub(self.generations.len())
    }

    /// Makes room for `count` more entities, so allocating them does not grow the arrays again.
    pub(crate) fn reserve(&mut self, count: usize) {
        let fresh = count.saturating_sub(self.free.len());
        self.generations.reserve(fresh);
        self.alive.reserve(fresh);
    }

    /// The entity the `nth` next [`EntityAllocator::allocate`] will give (0 is the next one),
    /// with nothing freed in between: the free slots last freed first, then new slots.
    #[must_use]
    pub fn upcoming(&self, nth: usize) -> Entity {
        if let Some(at) = self.free.len().checked_sub(nth + 1) {
            let index = self.free[at];
            return Entity {
                index,
                generation: self.generations[index as usize],
            };
        }
        let fresh = self.generations.len() + (nth - self.free.len());
        Entity {
            index: u32::try_from(fresh).unwrap_or(u32::MAX),
            generation: 0,
        }
    }

    /// How many freed slots the next entities reuse before new slots.
    #[must_use]
    pub fn reusable(&self) -> usize {
        self.free.len()
    }

    /// The live entity in slot `index` with `generation`, if there is one.
    #[must_use]
    pub fn live(&self, index: u32, generation: u32) -> Option<Entity> {
        let entity = Entity { index, generation };
        self.is_alive(entity).then_some(entity)
    }

    /// Creates `count` entities at once.
    pub fn allocate_many(&mut self, count: usize) -> Vec<Entity> {
        (0..count).map(|_| self.allocate()).collect()
    }

    /// Frees a live entity; returns `false` if it was no longer alive.
    pub fn free(&mut self, entity: Entity) -> bool {
        if !self.is_alive(entity) {
            return false;
        }
        let i = entity.index as usize;
        self.alive[i] = false;
        self.generations[i] = self.generations[i].wrapping_add(1);
        self.free.push(entity.index);
        self.alive_count -= 1;
        true
    }

    /// Returns whether the identifier is still valid.
    #[must_use]
    pub fn is_alive(&self, entity: Entity) -> bool {
        let i = entity.index as usize;
        i < self.generations.len() && self.alive[i] && self.generations[i] == entity.generation
    }

    /// Number of live entities.
    #[must_use]
    pub fn alive_count(&self) -> usize {
        self.alive_count
    }
}

#[cfg(test)]
mod tests {
    use super::EntityAllocator;

    #[test]
    fn allocates_sequential_indices_with_generation_zero() {
        let mut a = EntityAllocator::default();
        let e0 = a.allocate();
        let e1 = a.allocate();
        assert_eq!((e0.index(), e0.generation()), (0, 0));
        assert_eq!((e1.index(), e1.generation()), (1, 0));
    }

    #[test]
    fn freed_slot_is_reused_with_new_generation_and_old_id_is_dead() {
        let mut a = EntityAllocator::default();
        let old = a.allocate();
        assert!(a.free(old));
        let new = a.allocate();
        assert_eq!(new.index(), old.index());
        assert_eq!(new.generation(), old.generation() + 1);
        assert!(!a.is_alive(old));
        assert!(a.is_alive(new));
    }

    #[test]
    fn the_room_left_counts_free_and_unused_slots() {
        let mut a = EntityAllocator::default();
        assert_eq!(a.room(), u32::MAX as usize);
        let first = a.allocate();
        a.allocate();
        assert_eq!(a.room(), u32::MAX as usize - 2);
        a.free(first);
        assert_eq!(a.room(), u32::MAX as usize - 1);
    }

    #[test]
    fn double_free_and_stale_free_are_rejected() {
        let mut a = EntityAllocator::default();
        let e = a.allocate();
        assert!(a.free(e));
        assert!(!a.free(e));
        let _reused = a.allocate();
        assert!(!a.free(e));
    }

    #[test]
    fn batch_allocation_matches_individual_allocation() {
        let mut a = EntityAllocator::default();
        let first = a.allocate();
        a.free(first);
        let batch = a.allocate_many(3);
        assert_eq!(batch.len(), 3);
        assert_eq!(batch[0].index(), 0);
        assert_eq!(batch[0].generation(), 1);
        assert_eq!(a.alive_count(), 3);
    }

    #[test]
    fn state_round_trips_and_continues_the_same_allocation_sequence() {
        let mut a = EntityAllocator::default();
        let all: Vec<_> = (0..6).map(|_| a.allocate()).collect();
        a.free(all[1]);
        a.free(all[4]);
        a.free(all[2]);
        let mut b = EntityAllocator::from_state(a.state()).unwrap();
        assert_eq!(b.state(), a.state());
        for _ in 0..5 {
            assert_eq!(a.allocate(), b.allocate());
        }
    }

    #[test]
    fn from_state_rejects_inconsistent_state() {
        use super::AllocatorState;
        let good = AllocatorState {
            generations: vec![0, 1, 0],
            alive: vec![true, false, true],
            free: vec![1],
        };
        assert!(EntityAllocator::from_state(good.clone()).is_ok());
        let bad = [
            AllocatorState {
                alive: vec![true, false],
                ..good.clone()
            },
            AllocatorState {
                free: vec![0],
                ..good.clone()
            },
            AllocatorState {
                free: vec![1, 1],
                ..good.clone()
            },
            AllocatorState {
                free: vec![],
                ..good.clone()
            },
            AllocatorState {
                free: vec![7],
                ..good
            },
        ];
        for state in bad {
            assert!(EntityAllocator::from_state(state).is_err());
        }
    }
}
