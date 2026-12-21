//! The golden replay document (`//! atlas golden_replay 1`): what a golden step recorded once
//! with `atlas test --bless`. Each checkpoint keeps the world hash and the world state as rows
//! (entity, field, value), so a later run that differs names the first tick, entity and field.
//!
//! ```text
//! //! atlas golden_replay 1
//! {
//!   scenario: "walk",
//!   engine: "0.1.0",
//!   reason: "first recording",
//!   every: 10,
//!   checkpoints: [
//!     { tick: 10, hash: "9f2c...", state: [
//!       { entity: "ent_player1", field: "position.x", value: 0.0 },
//!     ] },
//!   ],
//! }
//! ```

use atlas_core::Result;
use atlas_format::{to_text, Document};
use atlas_reflect::Value;

use crate::read::{self, Fields};

/// The version of the golden replay format this build reads and writes.
pub const GOLDEN_VERSION: u32 = 1; // fixed: version of the golden replay format
/// The document type of a golden replay.
pub const GOLDEN_TYPE: &str = "golden_replay"; // fixed: the header word of the format

/// One value of the world: a field of an entity.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The entity's scene id.
    pub entity: String,
    /// The field (`position.x`, `Walker.speed`).
    pub field: String,
    /// Its value.
    pub value: Value,
}

/// The world after one tick.
#[derive(Clone, Debug, PartialEq)]
pub struct GoldenCheckpoint {
    /// The tick, counted from the start of the scenario.
    pub tick: u64,
    /// The hash of the rows (hexadecimal SHA-256).
    pub hash: String,
    /// The rows, sorted by entity and field.
    pub state: Vec<Row>,
}

/// A recorded golden replay.
#[derive(Clone, Debug, PartialEq)]
pub struct GoldenReplay {
    /// The scenario that recorded it.
    pub scenario: String,
    /// The engine version that recorded it.
    pub engine: String,
    /// Why it was recorded (the `--reason` of the bless), if given.
    pub reason: Option<String>,
    /// Ticks between checkpoints.
    pub every: u64,
    /// The checkpoints, in tick order.
    pub checkpoints: Vec<GoldenCheckpoint>,
}

/// The keys of a golden replay.
const KEYS: &[&str] = &["scenario", "engine", "reason", "every", "checkpoints"]; // fixed: the format

fn row(file: &str, place: &str, value: &Value) -> Result<Row> {
    let f = Fields::of(file, place, value, &["entity", "field", "value"])?;
    Ok(Row {
        entity: f.text("entity")?,
        field: f.text("field")?,
        value: f.required("value", "a value")?.clone(),
    })
}

fn checkpoint(file: &str, index: usize, value: &Value) -> Result<GoldenCheckpoint> {
    let place = format!("checkpoint {}", index + 1);
    let f = Fields::of(file, place.clone(), value, &["tick", "hash", "state"])?;
    let state = f
        .list("state")?
        .iter()
        .enumerate()
        .map(|(i, v)| row(file, &format!("row {} of {place}", i + 1), v))
        .collect::<Result<_>>()?;
    Ok(GoldenCheckpoint {
        tick: f.whole("tick", 0)?,
        hash: f.text("hash")?,
        state,
    })
}

impl GoldenReplay {
    /// Reads a golden replay from its text.
    ///
    /// # Errors
    /// The parse error; `ATL-FORMAT-0007` for a newer version; `ATL-TEST-0001` naming what is
    /// wrong (another document type, an unknown key, a value of the wrong type).
    pub fn from_atl(file: &str, text: &str) -> Result<Self> {
        let document = read::document(file, text, GOLDEN_TYPE, GOLDEN_VERSION)?;
        let f = Fields::of(file, "the golden replay", &document.value, KEYS)?;
        let checkpoints = f
            .list("checkpoints")?
            .iter()
            .enumerate()
            .map(|(i, v)| checkpoint(f.file(), i, v))
            .collect::<Result<_>>()?;
        Ok(Self {
            scenario: f.text("scenario")?,
            engine: f.text("engine")?,
            reason: f.opt_text("reason")?,
            every: f.whole("every", 1)?,
            checkpoints,
        })
    }

    /// The golden replay as `.atl` text.
    ///
    /// # Errors
    /// The writer's error.
    pub fn to_atl(&self) -> Result<String> {
        let text = |s: &str| Value::Str(s.to_owned());
        let pair = |k: &str, v: Value| (k.to_owned(), v);
        let checkpoints = self
            .checkpoints
            .iter()
            .map(|c| {
                let state = c
                    .state
                    .iter()
                    .map(|r| {
                        Value::Struct(vec![
                            pair("entity", text(&r.entity)),
                            pair("field", text(&r.field)),
                            pair("value", r.value.clone()),
                        ])
                    })
                    .collect();
                Value::Struct(vec![
                    pair("tick", Value::UInt(c.tick)),
                    pair("hash", text(&c.hash)),
                    pair("state", Value::List(state)),
                ])
            })
            .collect();
        let mut fields = vec![
            pair("scenario", text(&self.scenario)),
            pair("engine", text(&self.engine)),
        ];
        if let Some(reason) = &self.reason {
            fields.push(pair("reason", text(reason)));
        }
        fields.push(pair("every", Value::UInt(self.every)));
        fields.push(pair("checkpoints", Value::List(checkpoints)));
        to_text(&Document::new(
            GOLDEN_TYPE,
            GOLDEN_VERSION,
            Value::Struct(fields),
        ))
    }
}

/// The first row where `actual` differs from `expected` (both sorted by entity and field): the
/// entity, the field, the expected and the actual value (`None` where a side has no such row).
#[must_use]
pub(crate) fn first_difference(
    expected: &[Row],
    actual: &[Row],
) -> Option<(String, String, Option<Value>, Option<Value>)> {
    let key = |r: &Row| (r.entity.clone(), r.field.clone());
    let (mut e, mut a) = (expected.iter().peekable(), actual.iter().peekable());
    loop {
        match (e.peek(), a.peek()) {
            (None, None) => return None,
            (Some(x), Some(y)) if key(x) == key(y) => {
                if !crate::state::same(&x.value, &y.value) {
                    return Some((
                        x.entity.clone(),
                        x.field.clone(),
                        Some(x.value.clone()),
                        Some(y.value.clone()),
                    ));
                }
                e.next();
                a.next();
            }
            (Some(x), Some(y)) if key(x) > key(y) => {
                return Some((
                    y.entity.clone(),
                    y.field.clone(),
                    None,
                    Some(y.value.clone()),
                ))
            }
            (Some(x), _) => {
                return Some((
                    x.entity.clone(),
                    x.field.clone(),
                    Some(x.value.clone()),
                    None,
                ))
            }
            (None, Some(y)) => {
                return Some((
                    y.entity.clone(),
                    y.field.clone(),
                    None,
                    Some(y.value.clone()),
                ))
            }
        }
    }
}
