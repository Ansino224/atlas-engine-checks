//! The section of a chosen save (chosen-saves design, section 8): only what a save kind of the
//! game lists, by the scene id of each entity, never the world. The bytes are the canonical
//! `atlas-wire` encoding in name order, so the same things always give the same bytes.
//!
//! ```text
//! { version: 1, kind: "checkpoint", scene: "scenes/main.atl",
//!   entities: [ { id: "ent_first", keep: { "LocalTransform": { .. }, "Health.now": 80.0 },
//!                 disabled: [ "LocalTransform" ] } ],
//!   values: { "bag.coins": 12.0, "bag.red_key": true } }
//! ```
//!
//! `disabled` names the components kept whole that were disabled, and is left out when there are
//! none. A save is untrusted input: [`Chosen::decode`] reads with limits and builds nothing by
//! name; what the names mean is checked by the run that loads it.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;
use atlas_wire::Limits;

use crate::errors::{BAD_WORLD, VERSION};

/// The name of the section in a save.
pub const CHOSEN_SECTION: &str = "chosen"; // fixed: chosen-saves design, section 8
/// The version of the section this build writes, and the newest it reads.
pub const CHOSEN_STATE_VERSION: u32 = 1; // fixed: the schema version of the section
/// Nesting allowed: as in the section of the world.
const MAX_DEPTH: usize = 64; // fixed: the default of atlas-wire, deep enough for nested component values

/// What a chosen save holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chosen {
    /// The save kind it was made with.
    pub kind: String,
    /// The entry scene of the run that saved.
    pub scene: String,
    /// The kept entities, by scene id.
    pub entities: BTreeMap<String, ChosenEntity>,
    /// The kept game values, by name: finite numbers and flags.
    pub values: BTreeMap<String, Value>,
}

/// What a chosen save holds of one entity.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChosenEntity {
    /// The kept values by what the kind lists: a component (`Health`) or a field (`Health.now`).
    pub keep: BTreeMap<String, Value>,
    /// The components kept whole that were disabled.
    pub disabled: BTreeSet<String>,
}

fn text(value: &str) -> Value {
    Value::Str(value.to_owned())
}

/// The fields of a struct value, in name order.
fn fields(map: &BTreeMap<String, Value>) -> Value {
    Value::Struct(map.iter().map(|(n, v)| (n.clone(), v.clone())).collect())
}

impl Chosen {
    /// The bytes of the section.
    ///
    /// # Errors
    /// `ATL-WIRE-0005` if a component value is nested too deeply to encode.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let entities = self
            .entities
            .iter()
            .map(|(id, entity)| {
                let mut out = vec![
                    ("id".to_owned(), text(id)),
                    ("keep".to_owned(), fields(&entity.keep)),
                ];
                if !entity.disabled.is_empty() {
                    let names = entity.disabled.iter().map(|n| text(n)).collect();
                    out.push(("disabled".to_owned(), Value::List(names)));
                }
                Value::Struct(out)
            })
            .collect();
        atlas_wire::encode(&Value::Struct(vec![
            (
                "version".to_owned(),
                Value::UInt(u64::from(CHOSEN_STATE_VERSION)),
            ),
            ("kind".to_owned(), text(&self.kind)),
            ("scene".to_owned(), text(&self.scene)),
            ("entities".to_owned(), Value::List(entities)),
            ("values".to_owned(), fields(&self.values)),
        ]))
    }

    /// Reads the section of the save `file`.
    ///
    /// # Errors
    /// `ATL-SAVE-0010` for bytes that are not this section, an entity or a name that is there
    /// twice, or a value that is neither a finite number nor a flag; `ATL-SAVE-0004` for another
    /// version.
    pub fn decode(file: &str, bytes: &[u8]) -> Result<Self> {
        let bad = |reason: &str| -> AtlasError { err!(BAD_WORLD, file = file, reason = reason) };
        let limits = Limits {
            max_depth: MAX_DEPTH,
            max_items: bytes.len(),
            max_str: bytes.len(),
            max_bytes: bytes.len(),
        };
        let root = atlas_wire::decode_with(bytes, &limits).map_err(|e| bad(&e.to_string()))?;
        let Some(Value::UInt(version)) = root.field("version") else {
            return Err(bad("its chosen section has no version"));
        };
        if *version != u64::from(CHOSEN_STATE_VERSION) {
            return Err(err!(
                VERSION,
                file = file,
                found = version,
                oldest = CHOSEN_STATE_VERSION,
                current = CHOSEN_STATE_VERSION
            ));
        }
        let text = |value: &Value, name: &str| match value.field(name) {
            Some(Value::Str(text)) => Ok(text.clone()),
            _ => Err(bad(&format!("`{name}` is not text"))),
        };
        let named = |value: &Value, name: &str| -> Result<BTreeMap<String, Value>> {
            let Some(Value::Struct(list)) = value.field(name) else {
                return Err(bad(&format!("`{name}` is not a struct")));
            };
            let map: BTreeMap<_, _> = list.iter().cloned().collect();
            if map.len() == list.len() {
                Ok(map)
            } else {
                Err(bad(&format!("`{name}` holds a name twice")))
            }
        };
        let Some(Value::List(list)) = root.field("entities") else {
            return Err(bad("`entities` is not a list"));
        };
        let mut entities = BTreeMap::new();
        for item in list {
            let disabled = match item.field("disabled") {
                None => BTreeSet::new(),
                Some(Value::List(marked)) => marked
                    .iter()
                    .map(|name| match name {
                        Value::Str(name) => Ok(name.clone()),
                        _ => Err(bad("`disabled` holds something else than names")),
                    })
                    .collect::<Result<_>>()?,
                Some(_) => return Err(bad("`disabled` is not a list")),
            };
            let entity = ChosenEntity {
                keep: named(item, "keep")?,
                disabled,
            };
            if entities.insert(text(item, "id")?, entity).is_some() {
                return Err(bad("an entity appears twice"));
            }
        }
        let values = named(&root, "values")?;
        let is_value = |value: &Value| match value {
            Value::Float(n) => n.is_finite(),
            other => matches!(other, Value::Bool(_)),
        };
        if !values.values().all(is_value) {
            return Err(bad(
                "a game value is neither a finite number nor true or false",
            ));
        }
        Ok(Self {
            kind: text(&root, "kind")?,
            scene: text(&root, "scene")?,
            entities,
            values,
        })
    }
}
