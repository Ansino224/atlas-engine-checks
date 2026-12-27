//! The module variables of a machine outside it: kept between ticks, carried to the next version
//! of the script, put back from a saved game. They go by value, a text by its characters: a
//! handle means something only inside its machine.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Result};
use atlas_lang::{Text, Type, Value};

use crate::arith::settled;
use crate::heap::Heap;
use crate::machine::{internal, Machine};
use crate::program::Program;

/// The module variables of a machine, taken out to keep them between calls when the machine
/// cannot live that long (a script system keeps them from tick to tick).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Globals {
    /// The slot of each variable, 0 for a text.
    bits: Vec<u64>,
    /// The texts that are not empty, by the index of their variable, in order.
    texts: Vec<(usize, Text)>,
}

impl Globals {
    /// The module variables of `program`, the one these were taken from, by name and in its
    /// order.
    pub fn values<'a>(&'a self, program: &'a Program) -> impl Iterator<Item = (&'a str, Value)> {
        let slots = program.globals.iter().zip(&self.bits).enumerate();
        slots.map(|(i, (slot, bits))| (slot.name.as_str(), self.value(i, slot.ty, *bits)))
    }

    /// The bytes of its texts.
    #[must_use]
    pub fn text_bytes(&self) -> usize {
        self.texts.iter().map(|(_, text)| text.len()).sum()
    }

    fn text(&self, index: usize) -> Text {
        let at = self.texts.binary_search_by_key(&index, |(i, _)| *i);
        let found = at.ok().and_then(|at| self.texts.get(at));
        found.map_or(Text::EMPTY, |(_, text)| text.clone())
    }

    fn value(&self, index: usize, ty: Type, bits: u64) -> Value {
        match ty {
            Type::Str => Value::Str(self.text(index)),
            _ => Value::from_bits(ty, bits),
        }
    }

    /// Checks that there is one value for each module variable of `program`.
    fn fits(&self, program: &Program) -> Result<()> {
        if self.bits.len() == program.globals.len() {
            return Ok(());
        }
        Err(AtlasError::InvalidArgument(format!(
            "{} module variables given, the program has {}",
            self.bits.len(),
            program.globals.len()
        )))
    }
}

/// A module variable that holds a number or a flag, found once by name ([`Program::slot`]), for a
/// caller that gives it another value before each call and reads it after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    index: usize,
    ty: Type,
}

impl Slot {
    /// The type of the variable.
    #[must_use]
    pub fn ty(self) -> Type {
        self.ty
    }
}

/// A module variable that holds a text, as [`Slot`] is one that holds a number
/// ([`Program::text_slot`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSlot {
    index: usize,
}

impl Program {
    /// The module variable `name` that holds a text; `None` when there is none, and for a number.
    #[must_use]
    pub fn text_slot(&self, name: &str) -> Option<TextSlot> {
        let index = self.globals.iter().position(|g| g.name == name)?;
        self.text_globals
            .contains(&index)
            .then_some(TextSlot { index })
    }

    /// The module variable `name`; `None` when there is none, and for a text.
    #[must_use]
    pub fn slot(&self, name: &str) -> Option<Slot> {
        let index = self.globals.iter().position(|g| g.name == name)?;
        let ty = self.globals.get(index)?.ty;
        (ty != Type::Str).then_some(Slot { index, ty })
    }
}

/// What [`Machine::keep_globals`] did with each module variable, by name, in the order of the
/// programs (the rows of the state migration table, script-debugger-and-hot-reload 6.3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlobalCarry {
    /// Same name and type in both programs: the old value is kept.
    pub kept: Vec<String>,
    /// Same name, another type: the new program's initial value.
    pub reset: Vec<String>,
    /// Only in the new program: its initial value.
    pub added: Vec<String>,
    /// Only in the old program: dropped.
    pub dropped: Vec<String>,
}

/// The slot of `value` in a machine with `heap`; `None` when no place is left for a text.
fn slot(heap: &mut Heap, value: Value) -> Option<u64> {
    match value {
        Value::Str(text) => heap.keep(text),
        other => Some(other.to_bits()),
    }
}

impl<'p> Machine<'p> {
    /// A machine of `program` with the module variables a machine of the same program left
    /// ([`Machine::into_globals`]); the initialiser does not run again.
    ///
    /// # Errors
    /// `InvalidArgument` when `globals` does not have one value per module variable of `program`.
    pub fn with_globals(program: &'p Program, globals: Globals) -> Result<Self> {
        globals.fits(program)?;
        let mut bits = globals.bits;
        let mut heap = Heap::default();
        for (index, text) in globals.texts {
            let holds = program
                .globals
                .get(index)
                .is_some_and(|g| g.ty == Type::Str);
            if let Some(bits) = bits.get_mut(index).filter(|_| holds) {
                *bits = heap.keep(text).ok_or_else(|| internal("places"))?;
            }
        }
        let mut machine = Self::holding(program, bits);
        machine.heap = heap;
        Ok(machine)
    }

    /// The module variables, to give to [`Machine::with_globals`] later.
    #[must_use]
    pub fn into_globals(self) -> Globals {
        let mut bits = self.globals;
        let mut texts = Vec::new();
        for &index in &self.program.text_globals {
            let Some(bits) = bits.get_mut(index) else {
                continue;
            };
            let handle = std::mem::take(bits);
            let text = self.heap.get(&self.program.texts, handle);
            if let Some(text) = text.filter(|t| !t.is_empty()) {
                texts.push((index, text.clone()));
            }
        }
        Globals { bits, texts }
    }

    /// Live reload (slice S4b): gives each module variable of this machine's program that the
    /// `old` program also has, under the same name and with the same type, the value `globals`
    /// (taken from a machine of `old`) holds; the others keep the value this machine's
    /// initialiser gave them. Says what happened to each name.
    ///
    /// # Errors
    /// `InvalidArgument` when `globals` does not have one value per module variable of `old`;
    /// nothing changes.
    pub fn keep_globals(&mut self, old: &Program, globals: &Globals) -> Result<GlobalCarry> {
        globals.fits(old)?;
        let before = globals.values(old);
        let before = before.map(|(name, value)| (name.to_owned(), value));
        Ok(self.restore_globals(&before.collect(), &BTreeSet::new()))
    }

    /// A load (SV-2): gives each module variable the value `saved` has under its name, when it
    /// has the same type; the others keep the value this machine's initialiser gave them. The
    /// variables in `constants` are code: they are not touched, and a saved value under such a
    /// name is dropped. Says what happened to each name, as [`Machine::keep_globals`].
    pub fn restore_globals(
        &mut self,
        saved: &BTreeMap<String, Value>,
        constants: &BTreeSet<String>,
    ) -> GlobalCarry {
        let mut carry = GlobalCarry::default();
        let mut names = BTreeSet::new();
        for (global, bits) in self.program.globals.iter().zip(&mut self.globals) {
            if constants.contains(&global.name) {
                continue;
            }
            names.insert(&global.name);
            let before = saved.get(&global.name);
            let same = before.filter(|value| value.ty() == global.ty);
            let list = if let Some(kept) = same.and_then(|v| slot(&mut self.heap, v.clone())) {
                *bits = kept;
                &mut carry.kept
            } else if before.is_some() {
                &mut carry.reset
            } else {
                &mut carry.added
            };
            list.push(global.name.clone());
        }
        let gone = saved.keys().filter(|name| !names.contains(name));
        carry.dropped = gone.cloned().collect();
        carry
    }

    /// Gives the module variable `slot` of this program the value `bits`, as
    /// [`number`](Self::number) or [`Value::to_bits`] gives it.
    #[inline]
    pub fn put_number(&mut self, slot: Slot, bits: u64) {
        if let Some(place) = self.globals.get_mut(slot.index) {
            *place = bits;
        }
    }

    /// The value of the module variable `slot` of this program, with the one `NaN` of its type.
    #[inline]
    #[must_use]
    pub fn number(&self, slot: Slot) -> Option<u64> {
        let bits = self.globals.get(slot.index)?;
        Some(settled(Value::from_bits(slot.ty, *bits)).to_bits())
    }

    /// Gives the module variable `slot` of this program the text `text`, which counts for the
    /// memory of the next call as one the script made.
    ///
    /// # Errors
    /// `Internal` when no place is left to number.
    pub fn put_text(&mut self, slot: TextSlot, text: &Text) -> Result<()> {
        let kept = self.heap.keep(text.clone());
        let kept = kept.ok_or_else(|| internal("places"))?;
        if let Some(place) = self.globals.get_mut(slot.index) {
            *place = kept;
        }
        Ok(())
    }

    /// The text of the module variable `slot` of this program.
    #[must_use]
    pub fn text(&self, slot: TextSlot) -> Option<&Text> {
        let handle = *self.globals.get(slot.index)?;
        self.heap.get(&self.program.texts, handle)
    }

    /// The current value of the module variable `name`.
    #[must_use]
    pub fn global(&self, name: &str) -> Option<Value> {
        let index = self.program.globals.iter().position(|g| g.name == name)?;
        let slot = self.program.globals.get(index)?;
        self.value(slot.ty, *self.globals.get(index)?)
    }
}
