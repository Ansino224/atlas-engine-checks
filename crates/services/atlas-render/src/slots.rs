//! Objects by an id that is never reused: the ids of the renderer's meshes, textures and
//! materials, and of the tables that name them.

/// Bits of an id that are the place of its object; the bits above are the generation of the
/// place. On 32 bits a place is used 4096 times and then left empty.
const INDEX_BITS: u32 = if usize::BITS >= 64 { 32 } else { 20 }; // fixed: 4 G objects, 1 M on 32 bits
const INDEX_MASK: usize = (1 << INDEX_BITS) - 1; // fixed: the bits of the place
const LAST_GENERATION: usize = usize::MAX >> INDEX_BITS; // fixed: what is left for the generation

#[derive(Clone, Debug)]
struct Slot<T> {
    generation: usize,
    value: Option<T>,
}

/// Values by id. The first ids are `0, 1, 2, ...` in the order of the inserts; the place of a
/// removed value is used again under a new id (its generation in the high bits), so an id kept
/// after the removal names nothing, never what took the place.
#[derive(Clone, Debug)]
pub struct Slots<T> {
    slots: Vec<Slot<T>>,
    /// The empty places that may be used again.
    free: Vec<usize>,
}

impl<T> Default for Slots<T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
        }
    }
}

/// The place of `id` among the values alive with it: less than the number of places used, so a
/// list can be kept by it. Two ids alive at the same time never share one.
#[must_use]
pub fn slot_of(id: usize) -> usize {
    id & INDEX_MASK
}

impl<T> Slots<T> {
    /// Keeps `value` and returns its id.
    pub fn insert(&mut self, value: T) -> usize {
        let at = self.free.pop().unwrap_or_else(|| {
            self.slots.push(Slot {
                generation: 0,
                value: None,
            });
            self.slots.len() - 1
        });
        match self.slots.get_mut(at) {
            // No place has the last index: its ids could not be told from an invalid one.
            Some(slot) if at < INDEX_MASK => {
                slot.value = Some(value);
                (slot.generation << INDEX_BITS) | at
            }
            _ => usize::MAX,
        }
    }

    /// Takes the value of `id` out; `None` when it names nothing (never given, or removed).
    pub fn remove(&mut self, id: usize) -> Option<T> {
        let slot = self.slots.get_mut(slot_of(id))?;
        if slot.generation != id >> INDEX_BITS {
            return None;
        }
        let value = slot.value.take()?;
        if slot.generation < LAST_GENERATION {
            slot.generation += 1;
            self.free.push(slot_of(id));
        }
        Some(value)
    }

    /// The value of `id`.
    #[must_use]
    pub fn get(&self, id: usize) -> Option<&T> {
        let slot = self.slots.get(slot_of(id))?;
        slot.value
            .as_ref()
            .filter(|_| slot.generation == id >> INDEX_BITS)
    }

    /// The value of `id`, to change.
    pub fn get_mut(&mut self, id: usize) -> Option<&mut T> {
        let slot = self.slots.get_mut(slot_of(id))?;
        slot.value
            .as_mut()
            .filter(|_| slot.generation == id >> INDEX_BITS)
    }

    /// Whether `id` names a value.
    #[must_use]
    pub fn contains(&self, id: usize) -> bool {
        self.get(id).is_some()
    }

    /// How many values there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.iter().filter(|s| s.value.is_some()).count()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The values and their ids, by place (the order of the inserts while nothing was removed).
    pub fn iter(&self) -> impl Iterator<Item = (usize, &T)> {
        self.slots.iter().enumerate().filter_map(|(at, slot)| {
            let value = slot.value.as_ref()?;
            Some(((slot.generation << INDEX_BITS) | at, value))
        })
    }

    /// The values, to change, by place.
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.slots.iter_mut().filter_map(|s| s.value.as_mut())
    }
}

#[cfg(test)]
mod tests {
    use super::{slot_of, Slots, INDEX_BITS, LAST_GENERATION};

    #[test]
    fn the_first_ids_are_dense_and_a_removed_one_names_nothing_again() {
        let mut slots = Slots::default();
        assert_eq!([slots.insert('a'), slots.insert('b')], [0, 1]);
        assert_eq!(slots.remove(0), Some('a'));
        assert_eq!((slots.remove(0), slots.len()), (None, 1));
        let c = slots.insert('c');
        assert_eq!((slot_of(c), c >> INDEX_BITS), (0, 1), "the place again");
        assert_eq!(slots.get(0), None);
        assert_eq!(slots.get_mut(0), None);
        assert_eq!(slots.get(c), Some(&'c'));
        assert_eq!(slots.iter().collect::<Vec<_>>(), [(c, &'c'), (1, &'b')]);
        for unknown in [2, c + 1, usize::MAX] {
            assert!(!slots.contains(unknown), "{unknown}");
        }
    }

    #[test]
    fn a_place_with_no_generation_left_is_not_used_again() {
        let mut slots = Slots::default();
        slots.insert(1);
        slots.slots[0].generation = LAST_GENERATION;
        let last = LAST_GENERATION << INDEX_BITS;
        assert_eq!(slots.remove(last), Some(1));
        assert_eq!(slots.insert(2), 1);
        assert!(!slots.contains(last));
    }
}
