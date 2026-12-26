//! The input map of a project: its actions and bindings as an `.atl` document (type `input`),
//! named by the setting `input.map` (default `input.atl`); a project without one gets
//! [`InputMap::defaults`]. Bindings are text (see `atlas_input::binding_text`).
//!
//! ```text
//! //! atlas input 1
//! {
//!   contexts: [
//!     { name: "gameplay", active: true, blocks_lower: false, actions: [
//!       { name: "jump", bindings: ["key:Space", "pad:South"], deadzone: 0.0, threshold: 0.5 },
//!     ] },
//!   ],
//!   vectors: [ { name: "move", x: "move_x", y: "move_y", deadzone: 0.0 } ],
//! }
//! ```
//!
//! A context is active and does not block by default; an action has dead zone 0 and threshold
//! 0.5 by default; `vectors` may be left out.

use std::path::Path;

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, Limits};
use atlas_input::{ActionMap, Binding, ContextDef, InputMap, VectorDef};
use atlas_reflect::Value;

use crate::errors::{BAD_INPUT_MAP, PROJECT_IO};
use crate::manifest::Manifest;
use crate::settings::{parse_settings, read_settings};

/// The input map file of a project whose settings do not name one.
pub const INPUT_MAP_FILE: &str = "input.atl"; // fixed: the default name of the input map document

/// The input map the native template writes: [`InputMap::defaults`] as a document.
pub const DEFAULT_INPUT_MAP: &str = "//! atlas input 1
{
  contexts: [
    { name: \"gameplay\", active: true, blocks_lower: false, actions: [
      { name: \"jump\", bindings: [\"key:Space\", \"pad:South\"] },
      { name: \"move_x\", bindings: [\"keys:A/D\", \"pad_axis:LeftX\"], deadzone: 0.15 },
      { name: \"move_y\", bindings: [\"keys:S/W\", \"pad_axis:LeftY\"], deadzone: 0.15 },
    ] },
  ],
  vectors: [ { name: \"move\", x: \"move_x\", y: \"move_y\" } ],
}
"; // fixed: the template's input map

/// The version of input map documents this build reads (`//! atlas input 1`); a newer file is
/// refused.
pub const INPUT_VERSION: u32 = 1; // fixed: the input map schema; a change is a format upgrade

/// The context that holds the interface's default actions.
pub const UI_CONTEXT: &str = "ui"; // fixed: the name of the context `with_ui_actions` adds

/// The interface's default actions and their bindings (focus moves, accept and back of the
/// game interface, ui-and-hud section 6): every input map has them unless the project defines
/// an action of the same name, which then replaces that default. The stick binds by half axes
/// (`pad_axis:LeftY+`), so a stick that springs back past the centre after a flick does not
/// press the opposite direction (L-ui-runtime-11).
pub const UI_ACTIONS: [(&str, &[&str]); 6] = [
    ("ui_up", &["key:Up", "pad:DPadUp", "pad_axis:LeftY+"]),
    ("ui_down", &["key:Down", "pad:DPadDown", "pad_axis:LeftY-"]),
    ("ui_left", &["key:Left", "pad:DPadLeft", "pad_axis:LeftX-"]),
    (
        "ui_right",
        &["key:Right", "pad:DPadRight", "pad_axis:LeftX+"],
    ),
    ("ui_accept", &["key:Enter", "pad:South"]),
    ("ui_back", &["key:Escape", "pad:East"]),
]; // fixed: the interface actions of GUI1-2; a project remaps them in its own map

/// The dead zone of the interface's actions (it only acts on the stick).
const UI_DEADZONE: f64 = 0.15; // fixed: the stick dead zone of the default `move_x` and `move_y`

/// The context that holds the engine's actions (reserved-input section 4.1).
pub const ENGINE_CONTEXT: &str = "engine"; // fixed: the name of the context `with_engine_actions` adds
/// The engine action that lets a held pointer go; passed through, so the game reads its keys too.
pub const POINTER_RELEASE_ACTION: &str = "pointer_release"; // fixed: the name a project binds
/// The engine action that switches the window between windowed and borderless (RK-3).
pub const FULLSCREEN_ACTION: &str = "fullscreen_toggle"; // fixed: the name a project binds
/// The engine action that opens the game console (CN-6b).
pub const CONSOLE_ACTION: &str = "console"; // fixed: the name a project binds
/// The engine action that shows and hides the debug overlay (Performance).
pub const DEBUG_OVERLAY_ACTION: &str = "debug_overlay"; // fixed: the name a project binds

/// The engine's actions and their default bindings (reserved-input section 4.1): every input map
/// has them unless the project defines an action of the same name, which then replaces that
/// default; defined with no binding, the action has no key. `pointer_release` has no key by
/// default: Escape is a plain key of the game. The console's key is the one left of 1, which
/// the window names `Backquote`.
pub const ENGINE_ACTIONS: [(&str, &[&str]); 4] = [
    (POINTER_RELEASE_ACTION, &[]),
    (FULLSCREEN_ACTION, &["key:F11"]),
    (CONSOLE_ACTION, &["key:Backquote"]),
    (DEBUG_OVERLAY_ACTION, &["key:F3"]),
]; // fixed: the engine keys of reserved-input 4.1; a project remaps them in its own map

/// `map` with the actions of `table` that no context of it defines, in an active context `name`
/// on top that blocks nothing; a map that defines them all is returned as it is.
fn with_actions(
    mut map: InputMap,
    name: &str,
    table: &[(&str, &[&str])],
    deadzone: f64,
) -> Result<InputMap> {
    let mut actions = ActionMap::new();
    let mut any = false;
    for (action, bindings) in table {
        if map.contexts.iter().any(|c| c.actions.get(action).is_some()) {
            continue;
        }
        any = true;
        actions = actions.deadzone(action, deadzone);
        for text in *bindings {
            actions = actions.bind(action, Binding::parse(text)?);
        }
    }
    if any {
        map.contexts.push(ContextDef {
            name: name.to_owned(),
            blocks_lower: false,
            active: true,
            actions,
        });
    }
    Ok(map)
}

/// `map` with the interface's default actions ([`UI_ACTIONS`]) that no context of it defines,
/// in an active context [`UI_CONTEXT`] on top that blocks nothing; a map that defines them all
/// is returned as it is.
///
/// # Errors
/// None in practice: the default bindings are valid binding text (the error of
/// `Binding::parse` would be a bug of the table).
pub fn with_ui_actions(map: InputMap) -> Result<InputMap> {
    with_actions(map, UI_CONTEXT, &UI_ACTIONS, UI_DEADZONE)
}

/// `map` with the engine's actions ([`ENGINE_ACTIONS`]) that no context of it defines, in an
/// active context [`ENGINE_CONTEXT`] on top that blocks nothing; a map that defines them all is
/// returned as it is.
///
/// # Errors
/// None in practice, as [`with_ui_actions`].
pub fn with_engine_actions(map: InputMap) -> Result<InputMap> {
    with_actions(map, ENGINE_CONTEXT, &ENGINE_ACTIONS, 0.0)
}

/// The bindings of `action` in every context of `map`, in order; `None` when no context defines
/// it (an action defined with no binding gives an empty list: it has no key).
#[must_use]
pub fn engine_bindings(map: &InputMap, action: &str) -> Option<Vec<Binding>> {
    let mut defs = map
        .contexts
        .iter()
        .filter_map(|c| c.actions.get(action))
        .peekable();
    defs.peek()?;
    Some(defs.flat_map(|a| a.bindings.iter().copied()).collect())
}

/// The settings section and key that name the input map document.
const SECTION: &str = "input"; // fixed: the settings key prefix of the input map
const MAP: &str = "map"; // fixed: the settings key of the input map document

fn bad(file: &str, key: &str, reason: &str) -> AtlasError {
    err!(BAD_INPUT_MAP, file = file, key = key, reason = reason)
}

/// One struct of the document and where it is, for messages.
struct At<'a> {
    file: &'a str,
    key: String,
    value: &'a Value,
}

impl<'a> At<'a> {
    fn bad(&self, field: &str, reason: &str) -> AtlasError {
        let key = if field.is_empty() {
            self.key.clone()
        } else if self.key.is_empty() {
            field.to_owned()
        } else {
            format!("{}.{field}", self.key)
        };
        bad(self.file, &key, reason)
    }

    fn text(&self, field: &str) -> Result<&'a str> {
        match self.value.field(field) {
            Some(Value::Str(text)) => Ok(text),
            _ => Err(self.bad(field, "it must be text")),
        }
    }

    fn flag(&self, field: &str, default: bool) -> Result<bool> {
        match self.value.field(field) {
            None => Ok(default),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(self.bad(field, "it must be true or false")),
        }
    }

    /// A number in `range` (or the default when the field is left out).
    fn number(
        &self,
        field: &str,
        default: f64,
        ok: impl Fn(f64) -> bool,
        reason: &str,
    ) -> Result<f64> {
        let n = match self.value.field(field) {
            None => return Ok(default),
            Some(Value::Float(n)) => *n,
            Some(Value::UInt(n)) => *n as f64,
            Some(Value::Int(n)) => *n as f64,
            Some(_) => return Err(self.bad(field, reason)),
        };
        if ok(n) {
            Ok(n)
        } else {
            Err(self.bad(field, reason))
        }
    }

    /// The structs of the list `field`.
    fn list(&self, field: &str, required: bool) -> Result<Vec<At<'a>>> {
        let items = match self.value.field(field) {
            Some(Value::List(items)) => items,
            None if !required => return Ok(Vec::new()),
            _ => return Err(self.bad(field, "it must be a list")),
        };
        let prefix = if self.key.is_empty() {
            field.to_owned()
        } else {
            format!("{}.{field}", self.key)
        };
        items
            .iter()
            .enumerate()
            .map(|(i, value)| {
                let at = At {
                    file: self.file,
                    key: format!("{prefix}[{i}]"),
                    value,
                };
                if matches!(value, Value::Struct(_)) {
                    Ok(at)
                } else {
                    Err(at.bad("", "it must be a struct"))
                }
            })
            .collect()
    }
}

const DEADZONE: &str = "it must be a number from 0 up to, not including, 1"; // fixed: message text

fn context(at: &At<'_>) -> Result<ContextDef> {
    let name = at.text("name")?.to_owned();
    let blocks_lower = at.flag("blocks_lower", false)?;
    let active = at.flag("active", true)?;
    let mut actions = ActionMap::new();
    for action in at.list("actions", true)? {
        let name = action.text("name")?;
        if actions.get(name).is_some() {
            return Err(action.bad("name", "the context defines this action twice"));
        }
        let deadzone = action.number("deadzone", 0.0, |n| (0.0..1.0).contains(&n), DEADZONE)?;
        let threshold = action.number(
            "threshold",
            0.5,
            |n| n > 0.0 && n.is_finite(),
            "it must be a number above 0",
        )?;
        actions = actions.deadzone(name, deadzone).threshold(name, threshold);
        let Some(Value::List(bindings)) = action.value.field("bindings") else {
            return Err(action.bad("bindings", "it must be a list of bindings"));
        };
        for (i, binding) in bindings.iter().enumerate() {
            let key = format!("bindings[{i}]");
            let Value::Str(text) = binding else {
                return Err(action.bad(&key, "a binding is text such as \"key:W\""));
            };
            let binding = Binding::parse(text).map_err(|e| action.bad(&key, &e.to_string()))?;
            actions = actions.bind(name, binding);
        }
    }
    Ok(ContextDef {
        name,
        blocks_lower,
        active,
        actions,
    })
}

/// Reads the input map document `text` (read from `file`).
///
/// # Errors
/// The parse error of the document; `ATL-PROJECT-0024` naming the place (`contexts[0].name`)
/// when it is not an input document, a field is missing or of the wrong kind, a binding is
/// not one, an action is defined twice in a context, or a dead zone or threshold is out of range.
pub fn input_map_of(file: &str, text: &str) -> Result<InputMap> {
    let document = parse(file, text, &Limits::default())?;
    document.expect_version(file, INPUT_VERSION)?;
    if document.header.doc_type != SECTION {
        return Err(bad(
            file,
            "header",
            "the document is not an input map (`//! atlas input 1`)",
        ));
    }
    let root = At {
        file,
        key: String::new(),
        value: &document.value,
    };
    let contexts = root
        .list("contexts", true)?
        .iter()
        .map(context)
        .collect::<Result<Vec<_>>>()?;
    let vectors = root
        .list("vectors", false)?
        .iter()
        .map(|at| {
            Ok(VectorDef {
                name: at.text("name")?.to_owned(),
                x: at.text("x")?.to_owned(),
                y: at.text("y")?.to_owned(),
                deadzone: at.number("deadzone", 0.0, |n| (0.0..1.0).contains(&n), DEADZONE)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(InputMap { contexts, vectors })
}

/// The input map document the settings text `text` (read from `file`) names (`input.map`), if
/// any: what [`input_map`] reads instead of [`INPUT_MAP_FILE`], for a reader of the project's
/// files that is not a folder (a pack).
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0024` when `input` is not a struct or
/// `input.map` is not a non-empty path.
pub fn named_file(file: &str, text: &str) -> Result<Option<String>> {
    let document = parse_settings(file, text)?;
    let Some(section) = document.value.field(SECTION) else {
        return Ok(None);
    };
    if !matches!(section, Value::Struct(_)) {
        return Err(bad(file, SECTION, "it must be a struct of settings"));
    }
    match section.field(MAP) {
        None => Ok(None),
        Some(Value::Str(path)) if !path.is_empty() => Ok(Some(path.clone())),
        Some(_) => Err(bad(
            file,
            &format!("{SECTION}.{MAP}"),
            "it must be the path of the input map document",
        )),
    }
}

/// The input map of the project in `dir`: the document the setting `input.map` names, else
/// `input.atl` when it exists, else [`InputMap::defaults`]; with the interface's and the
/// engine's default actions it does not define ([`with_ui_actions`], [`with_engine_actions`]).
///
/// # Errors
/// `ATL-PROJECT-0005` when the document cannot be read (or the one the setting names does not
/// exist); `ATL-PROJECT-0024` for a bad setting or document; the parse errors of either.
pub fn input_map(dir: &Path, manifest: &Manifest) -> Result<InputMap> {
    with_engine_actions(with_ui_actions(project_map(dir, manifest)?)?)
}

/// The input map of the project in `dir` as its files give it.
fn project_map(dir: &Path, manifest: &Manifest) -> Result<InputMap> {
    let named = match read_settings(dir, manifest)? {
        Some(text) => named_file(&manifest.settings, &text)?,
        None => None,
    };
    let relative = named.as_deref().unwrap_or(INPUT_MAP_FILE);
    let path = dir.join(relative);
    match std::fs::read_to_string(&path) {
        Ok(text) => input_map_of(relative, &text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && named.is_none() => {
            Ok(InputMap::defaults())
        }
        Err(e) => Err(err!(
            PROJECT_IO,
            action = "read",
            path = path.display(),
            reason = e
        )),
    }
}
