//! The heap of texts of a machine (script-vm-and-runtime section 15.1): a table of places, each
//! with a generation, that is emptied only **between calls**, when no register is live and the
//! module variables are the only roots. A script that makes no text allocates nothing here.
//!
//! A slot of type `str` holds a handle: 0 is the empty text, a number with the top bit set is a
//! text of the program, and any other is a place of this heap. Handles are never seen outside the
//! machine: a text goes in and out as a [`Text`].

use atlas_lang::Text;

use crate::machine::Limits;
use crate::text::TextTrap;

/// The bytes a text costs besides its characters: its place, its count and its header.
pub(crate) const TEXT_BYTES: u64 = 48; // fixed: so many short texts reach the limit too
/// The bit of a handle that says it is a text of the program.
const OF_PROGRAM: u64 = 1 << 63; // fixed: the generations stay below it
/// The generations a place counts before it starts again.
const GENERATIONS: u32 = i32::MAX as u32; // fixed: the bits between the place and `OF_PROGRAM`

/// The handle of the program's text at `index`.
pub(crate) fn of_program(index: u32) -> u64 {
    OF_PROGRAM + u64::from(index)
}

#[derive(Clone, Debug, Default)]
struct Place {
    generation: u32,
    /// Found from a root by the collection under way.
    reached: bool,
    text: Option<Text>,
}

/// The texts the calls of a machine made and still hold.
#[derive(Clone, Debug, Default)]
pub(crate) struct Heap {
    places: Vec<Place>,
    /// The empty places; the last one is taken first, so a place depends only on the history of
    /// the program.
    free: Vec<u32>,
    used: u64,
}

/// What a text of `length` bytes costs.
fn cost(length: usize) -> u64 {
    TEXT_BYTES + length as u64
}

impl Heap {
    /// Whether it holds no text.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.places.len() == self.free.len()
    }

    /// Whether a text of `length` bytes may be made, asked before it is.
    pub(crate) fn room(&self, length: usize, limits: &Limits) -> Result<(), TextTrap> {
        if length as u64 > limits.text_limit() {
            return Err(TextTrap::Long(length as u64));
        }
        if length > 0 && self.used.saturating_add(cost(length)) > limits.heap {
            return Err(TextTrap::Full);
        }
        Ok(())
    }

    /// Takes `text` in and gives its handle.
    pub(crate) fn add(&mut self, text: Text, limits: &Limits) -> Result<u64, TextTrap> {
        self.room(text.len(), limits)?;
        self.keep(text).ok_or(TextTrap::Full)
    }

    /// Takes in a text that a module variable already held, whatever the limits of the next call.
    /// `None` when there is no place left to number.
    pub(crate) fn keep(&mut self, text: Text) -> Option<u64> {
        if text.is_empty() {
            return Some(0);
        }
        let index = if let Some(index) = self.free.pop() {
            index
        } else {
            let index = u32::try_from(self.places.len()).ok()?;
            self.places.push(Place::default());
            index
        };
        let place = self.places.get_mut(index as usize)?;
        self.used += cost(text.len());
        place.text = Some(text);
        // The place counts from 1, so no handle of this heap is 0.
        Some((u64::from(place.generation) << 32) + u64::from(index) + 1)
    }

    /// The text of `handle`; `None` when it names none, which verified code cannot reach.
    pub(crate) fn get<'a>(&'a self, program: &'a [Text], handle: u64) -> Option<&'a Text> {
        static EMPTY: Text = Text::EMPTY;
        if handle == 0 {
            return Some(&EMPTY);
        }
        let low = handle as u32;
        if handle & OF_PROGRAM != 0 {
            return program.get(low as usize);
        }
        let place = self.places.get(low.checked_sub(1)? as usize)?;
        let same = u64::from(place.generation) == handle >> 32;
        place.text.as_ref().filter(|_| same)
    }

    /// Frees every text that none of `roots` names.
    pub(crate) fn collect(&mut self, roots: impl Iterator<Item = u64>) {
        for handle in roots.filter(|h| h & OF_PROGRAM == 0) {
            let index = (handle as u32).checked_sub(1);
            if let Some(place) = index.and_then(|i| self.places.get_mut(i as usize)) {
                place.reached = true;
            }
        }
        for (index, place) in (0_u32..).zip(&mut self.places) {
            if std::mem::take(&mut place.reached) {
                continue;
            }
            if let Some(text) = place.text.take() {
                self.used -= cost(text.len());
                place.generation = (place.generation + 1) % GENERATIONS;
                self.free.push(index);
            }
        }
    }

    /// The texts held and what they cost, for tests.
    #[cfg(test)]
    pub(crate) fn held(&self) -> (usize, u64) {
        (self.places.len() - self.free.len(), self.used)
    }

    /// The places it has room for, for tests.
    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.places.capacity()
    }
}
