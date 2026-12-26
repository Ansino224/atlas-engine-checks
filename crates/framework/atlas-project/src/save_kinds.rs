//! The save kinds of a project (chosen-saves design, sections 2, 3 and 6): what each kind of save
//! of the game keeps, as an `.atl` document (type `save_kinds`) named by the setting `saves.kinds`
//! (default `saves.atl`). A project without one has no kinds.
//!
//! ```text
//! //! atlas save_kinds 1
//! {
//!   values: [ { name: "bag.coins", start: 0.0 }, { name: "bag.red_key", start: false } ],
//!   kinds: [
//!     { name: "checkpoint", load: "restart",
//!       entities: [ { id: "ent_first", keep: ["LocalTransform", "Health.now"] } ],
//!       values: ["bag.*"] },
//!   ],
//! }
//! ```
//!
//! The reader checks what the document says by itself; whether an entity, a component, a field or
//! the name of a value is good is the run's to say, which has the scene and the types. A key this
//! build does not know is refused, and one that is planned is refused with the package it comes
//! with, so none is ignored in silence.

use std::collections::BTreeSet;

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, Limits};
use atlas_reflect::Value;

use crate::errors::{BAD_SAVE_KINDS, BAD_SETTING};
use crate::settings::parse_settings;

/// The save kinds document of a project whose settings do not name one.
pub const SAVE_KINDS_FILE: &str = "saves.atl"; // fixed: the default name of the document
/// The version of the document this build reads; a newer file is refused.
pub const SAVE_KINDS_VERSION: u32 = 1; // fixed: the schema; a change is a format upgrade

/// The most MiB one save may have in a project that does not set `saves.max_mib`: the default
/// ceiling of `atlas-save` (SG-3).
pub const DEFAULT_SAVE_MIB: u64 = 64; // fixed: SG-3
/// The most `saves.max_mib` may be. A save is written and read whole in memory, so a larger one
/// takes several times its size of memory.
pub const MAX_SAVE_MIB: u64 = 4096; // fixed: L-save-17, about two million bodies at 2.1 KB each
/// The setting that names the save kinds document.
pub(crate) const SAVES_KINDS: &str = "saves.kinds"; // fixed: the settings key
/// The setting of the size ceiling of a save.
pub(crate) const SAVES_MAX_MIB: &str = "saves.max_mib"; // fixed: the settings key

/// The document type in the header.
const SAVE_KINDS_TYPE: &str = "save_kinds"; // fixed: the format name of formats.toml
/// The longest name of a kind, in bytes: that of a slot.
const MAX_KIND_NAME: usize = 32; // fixed: the rule of a slot name
/// The kind that stands for the save of the whole run (chosen-saves design, section 10).
const RUN_KIND: &str = "run"; // fixed: reserved for the autosave of the run
/// What a kind without `load` is told: there is no default, since both words fit some game.
const LOAD: &str = "it says what a load does with the rest of the game, and has no default: \
    \"restart\" (the run starts again and the save is put in) or \"merge\" (the save is written over \
    the game as it stands, which comes with SV-9)"; // fixed: message text

/// The save kinds of a project and the game values it declares.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SaveKinds {
    /// The declared values, in the order of the document, each name once.
    pub values: Vec<StartValue>,
    /// The kinds, in the order of the document, each name once.
    pub kinds: Vec<SaveKind>,
}

/// A game value the project declares.
#[derive(Clone, Debug, PartialEq)]
pub struct StartValue {
    /// Its name.
    pub name: String,
    /// What it is before the first tick, which is also its type.
    pub start: Start,
}

/// The start of a declared game value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Start {
    /// A number.
    Number(f64),
    /// True or false.
    Flag(bool),
}

/// One kind of save: what it keeps. A load of it starts the run again and puts the save in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SaveKind {
    /// The name `save_slot_as` takes.
    pub name: String,
    /// The rules, whose order means nothing: an entity keeps the sum of those that name it.
    pub entities: Vec<KeepRule>,
    /// The game values it keeps: a declared name, or `name.*` for every value under the name.
    pub values: Vec<String>,
}

/// What a kind keeps of one entity of the entry scene.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeepRule {
    /// The scene id of the entity.
    pub id: String,
    /// Components (`Health`) and fields of one (`Health.now`).
    pub keep: Vec<String>,
}

impl SaveKind {
    /// Whether the kind keeps the game value `name`.
    #[must_use]
    pub fn keeps_value(&self, name: &str) -> bool {
        self.values.iter().any(|listed| match under(listed) {
            Some(prefix) => name
                .strip_prefix(prefix)
                .is_some_and(|r| r.starts_with('.')),
            None => listed == name,
        })
    }
}

/// The name a pattern `name.*` takes every value under.
fn under(listed: &str) -> Option<&str> {
    listed.strip_suffix(".*")
}

/// The error of the place `key` of the save kinds document `file`; the run gives it too, for what
/// only it can check.
#[must_use]
pub fn bad_save_kinds(file: &str, key: &str, reason: &str) -> AtlasError {
    err!(BAD_SAVE_KINDS, file = file, key = key, reason = reason)
}

/// One struct of the document and where it is, for messages.
struct At<'a> {
    file: &'a str,
    key: String,
    value: &'a Value,
}

impl<'a> At<'a> {
    fn place(&self, field: &str) -> String {
        if self.key.is_empty() {
            field.to_owned()
        } else {
            format!("{}.{field}", self.key)
        }
    }

    fn bad(&self, field: &str, reason: &str) -> AtlasError {
        bad_save_kinds(self.file, &self.place(field), reason)
    }

    /// Refuses a value that is not a struct of the fields `known`; one of `planned` is refused
    /// with the package that brings it.
    fn only(&self, known: &[&str], planned: &[(&str, &str)]) -> Result<()> {
        let Value::Struct(fields) = self.value else {
            return Err(bad_save_kinds(self.file, &self.key, "it must be a struct"));
        };
        for (name, _) in fields {
            if let Some((_, package)) = planned.iter().find(|(key, _)| key == name) {
                let reason = format!("this build cannot do it yet; it comes with {package}");
                return Err(self.bad(name, &reason));
            }
            if !known.contains(&name.as_str()) {
                let reason = format!("it is not a key here; the keys are {}", known.join(", "));
                return Err(self.bad(name, &reason));
            }
        }
        Ok(())
    }

    fn text(&self, field: &str) -> Result<&'a str> {
        match self.value.field(field) {
            Some(Value::Str(text)) if !text.is_empty() => Ok(text),
            _ => Err(self.bad(field, "it must be text, and not empty")),
        }
    }

    /// The items of the list `field` with the place of each; none when it is left out.
    fn items(&self, field: &str) -> Result<Vec<At<'a>>> {
        let items = match self.value.field(field) {
            Some(Value::List(items)) => items,
            None => return Ok(Vec::new()),
            Some(_) => return Err(self.bad(field, "it must be a list")),
        };
        let place = self.place(field);
        let at = |(i, value)| At {
            file: self.file,
            key: format!("{place}[{i}]"),
            value,
        };
        Ok(items.iter().enumerate().map(at).collect())
    }

    /// The texts of the list `field`, each once.
    fn texts(&self, field: &str) -> Result<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for item in self.items(field)? {
            let bad = |reason: &str| Err(bad_save_kinds(self.file, &item.key, reason));
            match item.value {
                Value::Str(text) if text.is_empty() => return bad("it is empty"),
                Value::Str(text) if out.contains(text) => return bad("the list has it twice"),
                Value::Str(text) => out.push(text.clone()),
                _ => return bad("it must be text"),
            }
        }
        Ok(out)
    }
}

fn start_value(at: &At<'_>) -> Result<StartValue> {
    at.only(&["name", "start"], &[])?;
    let start = match at.value.field("start") {
        Some(Value::Float(n)) => Start::Number(*n),
        Some(Value::Int(n)) => Start::Number(*n as f64),
        Some(Value::UInt(n)) => Start::Number(*n as f64),
        Some(Value::Bool(flag)) => Start::Flag(*flag),
        _ => return Err(at.bad("start", "it must be a number, or true or false")),
    };
    Ok(StartValue {
        name: at.text("name")?.to_owned(),
        start,
    })
}

fn keep_rule(at: &At<'_>) -> Result<KeepRule> {
    let planned = ["with", "under", "made", "every", "leave"].map(|key| (key, "SV-10"));
    at.only(&["id", "keep"], &planned)?;
    if matches!(at.value.field("keep"), Some(Value::Str(_))) {
        let reason = "it must be a list of components and fields; \"all\" comes with SV-10";
        return Err(at.bad("keep", reason));
    }
    let keep = at.texts("keep")?;
    if keep.is_empty() {
        return Err(at.bad("keep", "it must name a component or a field to keep"));
    }
    Ok(KeepRule {
        id: at.text("id")?.to_owned(),
        keep,
    })
}

fn is_kind_name(name: &str) -> bool {
    name.len() <= MAX_KIND_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

fn save_kind(at: &At<'_>, declared: &BTreeSet<&str>) -> Result<SaveKind> {
    let planned = [
        ("stays", "SV-9"),
        ("scripts", "SV-11"),
        ("resources", "SV-11"),
        ("autosave", "SV-14"),
        ("info", "SV-14"),
    ];
    at.only(&["name", "load", "entities", "values"], &planned)?;
    let name = at.text("name")?;
    if name == RUN_KIND {
        return Err(at.bad("name", "`run` stands for the save of the whole run"));
    }
    if !is_kind_name(name) {
        let reason = "a kind's name is 1 to 32 lowercase letters, digits, `_` or `-`";
        return Err(at.bad("name", reason));
    }
    match at.value.field("load") {
        Some(Value::Str(word)) if word == "restart" => {}
        _ => return Err(at.bad("load", LOAD)),
    }
    let entities = at.items("entities")?;
    let entities = entities.iter().map(keep_rule).collect::<Result<_>>()?;
    let values = at.texts("values")?;
    for (i, value) in values.iter().enumerate() {
        let fits = match under(value) {
            Some(prefix) => !prefix.is_empty() && !prefix.contains('*'),
            None => declared.contains(value.as_str()),
        };
        if !fits {
            let reason =
                "it is neither a value declared in `values` at the top of the document nor \
                `name.*` for every value under a name";
            return Err(at.bad(&format!("values[{i}]"), reason));
        }
    }
    Ok(SaveKind {
        name: name.to_owned(),
        entities,
        values,
    })
}

/// Reads the save kinds document `text` (read from `file`).
///
/// # Errors
/// The parse error of the document; `ATL-PROJECT-0054` with the place (`kinds[0].load`) for one
/// that is not a save kinds document, a key that is unknown or planned, a field of the wrong kind,
/// a name twice, a kind without `load`, or a kind that keeps a value nobody declares.
pub fn save_kinds_of(file: &str, text: &str) -> Result<SaveKinds> {
    let document = parse(file, text, &Limits::default())?;
    document.expect_version(file, SAVE_KINDS_VERSION)?;
    if document.header.doc_type != SAVE_KINDS_TYPE {
        let reason = "the document is not a list of save kinds (`//! atlas save_kinds 1`)";
        return Err(bad_save_kinds(file, "header", reason));
    }
    let root = At {
        file,
        key: String::new(),
        value: &document.value,
    };
    root.only(&["values", "kinds"], &[("renamed", "SV-13")])?;
    let mut out = SaveKinds::default();
    let mut names = BTreeSet::new();
    let values = root.items("values")?;
    for at in &values {
        let value = start_value(at)?;
        if !names.insert(at.text("name")?) {
            return Err(at.bad("name", "the document declares this value twice"));
        }
        out.values.push(value);
    }
    for at in &root.items("kinds")? {
        let kind = save_kind(at, &names)?;
        if out.kinds.iter().any(|k| k.name == kind.name) {
            return Err(at.bad("name", "the document has this kind twice"));
        }
        out.kinds.push(kind);
    }
    Ok(out)
}

/// The section `saves` of the settings text `text` (read from `file`), if it has one.
fn saves_section(file: &str, text: &str) -> Result<Option<Value>> {
    match parse_settings(file, text)?.value.field("saves") {
        None => Ok(None),
        Some(section @ Value::Struct(_)) => Ok(Some(section.clone())),
        Some(_) => Err(bad_save_kinds(
            file,
            "saves",
            "it must be a struct of settings",
        )),
    }
}

/// The save kinds document the settings text `text` (read from `file`) names (`saves.kinds`), if
/// any: what a run reads instead of [`SAVE_KINDS_FILE`].
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0054` when `saves` is not a struct or
/// `saves.kinds` is not a path.
pub fn save_kinds_file_of(file: &str, text: &str) -> Result<Option<String>> {
    match saves_section(file, text)?
        .as_ref()
        .and_then(|s| s.field("kinds"))
    {
        None => Ok(None),
        Some(Value::Str(path)) if !path.is_empty() => Ok(Some(path.clone())),
        Some(_) => {
            let reason = "it must be the path of the save kinds document";
            Err(bad_save_kinds(file, SAVES_KINDS, reason))
        }
    }
}

/// The most bytes one save of the project may have, from the settings text `text` (read from
/// `file`): `saves.max_mib` MiB, 1 to [`MAX_SAVE_MIB`], or [`DEFAULT_SAVE_MIB`].
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0054` when `saves` is not a struct;
/// `ATL-PROJECT-0022` when `saves.max_mib` is not a whole number in its range.
pub fn save_ceiling_of(file: &str, text: &str) -> Result<u64> {
    let section = saves_section(file, text)?;
    let mib = match section.as_ref().and_then(|s| s.field("max_mib")) {
        None => DEFAULT_SAVE_MIB,
        Some(Value::UInt(mib)) if (1..=MAX_SAVE_MIB).contains(mib) => *mib,
        Some(_) => {
            let reason = format!("it must be a whole number of MiB from 1 to {MAX_SAVE_MIB}");
            return Err(err!(
                BAD_SETTING,
                key = SAVES_MAX_MIB,
                file = file,
                reason = reason
            ));
        }
    };
    Ok(mib << 20)
}
