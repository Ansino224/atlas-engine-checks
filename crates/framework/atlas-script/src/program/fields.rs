//! The fields of a component in the program: before a call the run puts the values of the entity
//! in the module variables of the script, and takes back after it those the script may write.

use std::any::TypeId;
use std::sync::Arc;

use atlas_core::{AtlasError, Result};
use atlas_ecs::World;
use atlas_lang::{Text, Value as Number};
use atlas_reflect::FieldSchema;
use atlas_vm::{Machine, Program, Slot, TextSlot};

use super::behaviour::{all_set, behaviour_name, Behaviours, Exports, OwnValues};
use super::host::internal;
use super::own::Touches;
use super::{refuse, Unit};
use crate::errors::DOES_NOT_FIT;

/// Bytes that a text of a field may have.
const TEXT_BYTES: usize = 65_536; // fixed: that of a Lua field; each entity keeps its own

/// A component that a checked script is: what [`ProgramSystem`](super::ProgramSystem) makes its
/// [`Exports`] of.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnComponent {
    /// Its name.
    pub name: String,
    /// The components an entity must have for the script to run for it, when the script says so.
    pub uses: Vec<String>,
    /// What each entity has of its own, in order.
    pub fields: Vec<OwnField>,
}

/// A field that each entity has its own value of, in a script with declared types.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnField {
    /// What it is. A private one that is `hidden` is nobody's: no message names it.
    pub schema: FieldSchema,
    /// The module variable that has the value of the entity in a call.
    pub variable: String,
    /// The scene sets it and the inspector shows it. A private one is only state.
    pub shown: bool,
    /// The whole numbers it takes when its type has more: the first, and how many after it.
    pub range: Option<(i64, u64)>,
}

impl OwnComponent {
    /// The behaviour script `file`, a component named by its file, whose module variables
    /// `exported` are its fields.
    #[must_use]
    pub fn of_file(file: &str, exported: Vec<FieldSchema>) -> Self {
        let field = |schema: FieldSchema| OwnField {
            variable: schema.name.clone(),
            schema,
            shown: true,
            range: None,
        };
        Self {
            name: behaviour_name(file).to_owned(),
            uses: Vec::new(),
            fields: exported.into_iter().map(field).collect(),
        }
    }
}

/// The module variable of a field.
#[derive(Clone, Copy, Debug)]
enum Place {
    Number(Slot),
    Text(TextSlot),
}

/// A component of a loaded script, and the module variables of its fields.
#[derive(Clone, Debug)]
pub(super) struct Behaviour {
    pub(super) exports: Arc<Exports>,
    /// The name and the slot of each, in the order of the fields.
    variables: Vec<(String, Place)>,
}

impl Behaviour {
    /// The component `own` of `program`; `machine` has run its initialiser, so the variables have
    /// the first values.
    pub(super) fn link(
        own: OwnComponent,
        program: &Program,
        machine: &Machine<'_>,
    ) -> Result<Self> {
        let mut variables = Vec::with_capacity(own.fields.len());
        let mut fields = Vec::with_capacity(own.fields.len());
        for field in own.fields {
            let name = field.variable.clone();
            let found = if let Some(slot) = program.slot(&name) {
                let first = machine.number(slot).unwrap_or(0);
                Some((Place::Number(slot), Number::from_bits(slot.ty(), first)))
            } else {
                program.text_slot(&name).map(|slot| {
                    let first = machine.text(slot).cloned().unwrap_or(Text::EMPTY);
                    (Place::Text(slot), Number::Str(first))
                })
            };
            let (place, first) =
                found.ok_or_else(|| internal(format!("the field {name} is no variable")))?;
            variables.push((name, place));
            fields.push((field, first));
        }
        Ok(Self {
            exports: Arc::new(Exports::of(&own.name, own.uses, fields)),
            variables,
        })
    }

    /// Whether `name` is the module variable of one of its fields.
    pub(super) fn owns(&self, name: &str) -> bool {
        self.variables.iter().any(|(own, _)| own == name)
    }

    /// Which fields `unit`, which `touches` these variables, needs, by their place.
    pub(super) fn needs(&self, unit: &Unit, touches: &Touches<'_>) -> Needs {
        let mut needs = Needs::default();
        for (at, (name, place)) in self.variables.iter().enumerate() {
            if unit.once.contains(name) {
                needs.once.push(at);
            }
            let written = touches.written.contains(name.as_str());
            if !written && !touches.read.contains(name.as_str()) {
                continue;
            }
            match *place {
                Place::Number(slot) => {
                    needs.there.push((at, slot));
                    needs.back.extend(written.then_some((at, slot)));
                }
                Place::Text(slot) => {
                    needs.texts_there.push((at, slot));
                    needs.texts_back.extend(written.then_some((at, slot)));
                }
            }
        }
        needs
    }

    /// Puts the first values back, so that nothing of an entity stays in the script.
    pub(super) fn reset(&self, machine: &mut Machine<'_>) -> Result<()> {
        for ((_, place), first) in self.variables.iter().zip(self.exports.first()) {
            match (place, &first) {
                (Place::Text(slot), Number::Str(text)) => machine.put_text(*slot, text)?,
                (Place::Number(slot), first) => machine.put_number(*slot, first.to_bits()),
                (Place::Text(_), _) => {}
            }
        }
        Ok(())
    }
}

/// The fields a unit reads or writes: the others stay with the entity, which most fields that are
/// settings do on the way back.
#[derive(Clone, Debug, Default)]
pub(super) struct Needs {
    /// Those it reads or writes, which go to the script before a call.
    there: Vec<(usize, Slot)>,
    /// Those it may write, which come back after it.
    back: Vec<(usize, Slot)>,
    /// The same of the texts.
    texts_there: Vec<(usize, TextSlot)>,
    texts_back: Vec<(usize, TextSlot)>,
    /// The flags of what happens once ([`Unit::once`]).
    once: Vec<usize>,
}

impl Needs {
    /// Whether a call may change a value of its entity.
    pub(super) fn writes(&self) -> bool {
        !self.back.is_empty() || !self.texts_back.is_empty()
    }

    /// Whether an entity of `world` may have a call of the unit: every one that carries `exports`,
    /// or, for a unit that runs once for each, one that had none.
    pub(super) fn has_work(&self, world: &World, exports: &Arc<Exports>) -> bool {
        if self.once.is_empty() {
            return true;
        }
        let id = TypeId::of::<Behaviours>();
        world.chunk_views().any(|chunk| {
            let rows = chunk.column(id).and_then(|c| c.downcast_ref());
            rows.is_some_and(|rows: &Vec<Behaviours>| {
                rows.iter().any(|row| row.waits(exports, &self.once))
            })
        })
    }

    /// Puts the values `own` of an entity in the variables of `machine`; `false` when the entity
    /// had its one call.
    #[inline]
    pub(super) fn put(&self, machine: &mut Machine<'_>, own: &mut OwnValues<'_>) -> bool {
        let bits = own.bits();
        if !self.once.is_empty() && all_set(bits, &self.once) {
            return false;
        }
        for (place, slot) in &self.there {
            if let Some(bits) = bits.get(*place) {
                machine.put_number(*slot, *bits);
            }
        }
        if !self.texts_there.is_empty() {
            return self.put_texts(machine, own);
        }
        true
    }

    fn put_texts(&self, machine: &mut Machine<'_>, own: &mut OwnValues<'_>) -> bool {
        self.texts_there.iter().all(|(place, slot)| {
            let text = own.text(*place);
            text.is_some_and(|text| machine.put_text(*slot, text).is_ok())
        })
    }

    /// Reads them back; whether one is another now.
    #[inline]
    pub(super) fn take(&self, machine: &Machine<'_>, own: &mut OwnValues<'_>) -> bool {
        let mut changed = false;
        let bits = own.bits();
        for (place, slot) in &self.back {
            if let (Some(bits), Some(now)) = (bits.get_mut(*place), machine.number(*slot)) {
                changed |= *bits != now;
                *bits = now;
            }
        }
        for (place, slot) in &self.texts_back {
            if let (Some(old), Some(now)) = (own.text(*place), machine.text(*slot)) {
                if old != now {
                    old.clone_from(now);
                    changed = true;
                }
            }
        }
        changed
    }

    /// Refuses the end of a call that leaves a text longer than an entity keeps.
    #[inline]
    pub(super) fn fits(&self, machine: &Machine<'_>, exports: &Exports) -> Result<()> {
        for (place, slot) in &self.texts_back {
            let long = machine.text(*slot).map_or(0, |text| text.len());
            if long > TEXT_BYTES {
                return Err(too_long(exports, *place, long));
            }
        }
        Ok(())
    }
}

#[cold]
fn too_long(exports: &Exports, place: usize, length: usize) -> AtlasError {
    let name = exports.name(place).unwrap_or_default();
    let what = format!("`{name}`, which keeps {TEXT_BYTES} bytes");
    let value = format!("A text of {length} bytes");
    refuse(&DOES_NOT_FIT, &[("what", what), ("value", value)])
}
