//! The per-tick action input of `atlas-input` ([`TickInput`]) in a recording: one input event per
//! tick that has any action not at rest, so a replay gives the systems of every tick the same
//! input the recorded run gave them (audit 2026-11-16 AS-18).
//!
//! ```text
//! { actions: [ { name: "jump", value: 1.0, down: true, pressed: true, released: false } ],
//!   vectors: [ { name: "move", x: 0.0, y: 1.0 } ] }
//! ```

use std::collections::BTreeMap;

use atlas_core::{err, AtlasError, Result};
use atlas_input::{ActionSample, TickInput};
use atlas_reflect::Value;

use crate::errors::INVALID_RECORDING;
use crate::{Recorder, Recording};

fn invalid(tick: u64, reason: &str) -> AtlasError {
    err!(
        INVALID_RECORDING,
        reason = format!("the input of tick {tick}: {reason}")
    )
}

fn float(value: f64) -> Value {
    Value::Float(value)
}

/// The value a recording stores for `input` (its tick is the tick of the input event).
#[must_use]
pub fn tick_input_value(input: &TickInput) -> Value {
    let actions = input
        .actions
        .iter()
        .map(|(name, a)| {
            Value::Struct(vec![
                ("name".into(), Value::Str(name.clone())),
                ("value".into(), float(a.value)),
                ("down".into(), Value::Bool(a.down)),
                ("pressed".into(), Value::Bool(a.pressed)),
                ("released".into(), Value::Bool(a.released)),
            ])
        })
        .collect();
    let vectors = input
        .vectors
        .iter()
        .map(|(name, [x, y])| {
            Value::Struct(vec![
                ("name".into(), Value::Str(name.clone())),
                ("x".into(), float(*x)),
                ("y".into(), float(*y)),
            ])
        })
        .collect();
    Value::Struct(vec![
        ("actions".into(), Value::List(actions)),
        ("vectors".into(), Value::List(vectors)),
    ])
}

/// The fields of one list entry, read by name.
struct Entry<'a> {
    tick: u64,
    value: &'a Value,
}

impl Entry<'_> {
    fn name(&self) -> Result<String> {
        match self.value.field("name") {
            Some(Value::Str(name)) => Ok(name.clone()),
            _ => Err(invalid(self.tick, "an entry has no text `name`")),
        }
    }

    fn float(&self, key: &str) -> Result<f64> {
        match self.value.field(key) {
            Some(Value::Float(v)) if v.is_finite() => Ok(*v),
            _ => Err(invalid(
                self.tick,
                &format!("`{key}` must be a finite number"),
            )),
        }
    }

    fn flag(&self, key: &str) -> Result<bool> {
        match self.value.field(key) {
            Some(Value::Bool(b)) => Ok(*b),
            _ => Err(invalid(
                self.tick,
                &format!("`{key}` must be true or false"),
            )),
        }
    }
}

/// The entries of the list `key`, each with its name; a name given twice is refused.
fn entries<'a>(tick: u64, value: &'a Value, key: &str) -> Result<Vec<(String, Entry<'a>)>> {
    let Some(Value::List(items)) = value.field(key) else {
        return Err(invalid(tick, &format!("`{key}` must be a list")));
    };
    let mut out: Vec<(String, Entry<'a>)> = Vec::with_capacity(items.len());
    for item in items {
        let entry = Entry { tick, value: item };
        let name = entry.name()?;
        if out.iter().any(|(n, _)| *n == name) {
            return Err(invalid(tick, &format!("`{name}` is given twice")));
        }
        out.push((name, entry));
    }
    Ok(out)
}

/// Reads the input of `tick` back from its recorded value.
///
/// # Errors
/// `ATL-REPLAY-0004` when the value is not a tick input: `actions` or `vectors` missing or not a
/// list, an entry without a text name or with a name given twice, a value that is not a finite
/// number, or a flag that is not true or false.
pub fn tick_input_from_value(tick: u64, value: &Value) -> Result<TickInput> {
    let mut input = TickInput::new(tick);
    for (name, entry) in entries(tick, value, "actions")? {
        let sample = ActionSample {
            value: entry.float("value")?,
            down: entry.flag("down")?,
            pressed: entry.flag("pressed")?,
            released: entry.flag("released")?,
        };
        input.actions.insert(name, sample);
    }
    for (name, entry) in entries(tick, value, "vectors")? {
        let xy = [entry.float("x")?, entry.float("y")?];
        input.vectors.insert(name, xy);
    }
    Ok(input)
}

impl Recorder {
    /// Records the input of one tick, at its tick; a tick whose every action is at rest is not
    /// stored (a replay reads a tick with no entry as at rest).
    ///
    /// # Errors
    /// `ATL-REPLAY-0002` if its tick is earlier than that of the last input; `ATL-REPLAY-0004` for
    /// a value that is not a finite number, which no replay would read.
    pub fn tick_input(&mut self, input: &TickInput) -> Result<()> {
        if input.is_empty() {
            return Ok(());
        }
        let value = tick_input_value(input);
        tick_input_from_value(input.tick, &value)?;
        self.input(input.tick, value)
    }
}

impl Recording {
    /// The recorded tick inputs, by tick (the inputs [`Recorder::tick_input`] stored).
    ///
    /// # Errors
    /// `ATL-REPLAY-0004` when an input is not a tick input or two inputs share a tick.
    pub fn tick_inputs(&self) -> Result<BTreeMap<u64, TickInput>> {
        let mut out = BTreeMap::new();
        for event in &self.inputs {
            let input = tick_input_from_value(event.tick, &event.value)?;
            if out.insert(event.tick, input).is_some() {
                return Err(invalid(event.tick, "two inputs share the tick"));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "tick_input_tests.rs"]
mod tests;
