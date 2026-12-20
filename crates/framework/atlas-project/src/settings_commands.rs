//! The settings commands (CN-2, console-commands section 2): `settings.list`, `settings.get` and
//! `settings.explain` read the project's settings over the one catalogue
//! ([`settings_catalogue`]); `settings.set` and `settings.reset` change one key of the project's
//! settings document, and nothing else, as one undo step.
//!
//! The document is not held by the session: every reader of it (a run, an export, the Studio)
//! reads the file, so a change goes to the file at once, as text edited in place (comments and
//! layout stay). Undo puts the old bytes back while the file is the one the command wrote;
//! after another change it takes back only its own part, or is refused with
//! `ATL-PROJECT-0015` when that part was edited since.

use std::sync::Arc;

use atlas_command::{CommandSpec, Done, Field, Registry, Schema, Tier};
use atlas_config::errors::{READ_ONLY, TYPE_MISMATCH, UNKNOWN_KEY};
use atlas_config::{Config, Layer, Spec, Value as Param};
use atlas_core::{err, Result};
use atlas_format::{to_text, Document, Editor, Step};
use atlas_reflect::Value;

use crate::commands::{shown, ProjectHost};
use crate::errors::{NOT_OPEN, PERSONS_KEY, UNDO_CONFLICT};
use crate::session::{io_error, Session};
use crate::settings::{
    check_section, document_keys, format_limits, parse_settings, read_settings, retired_setting,
    settings_catalogue, SETTINGS_VERSION,
};
use crate::splice::Splice;

/// The key spaces a person keeps for themselves, never a project.
const PERSONS: [&str; 2] = ["editor.", "studio."]; // fixed: studio-settings-and-new-project section 2
/// The one setting that is a switch and a section at once: `contact: false`, or a section with
/// an optional `on`.
const SWITCH: &str = "render.shadow.contact"; // fixed: the key render_settings.rs reads in both forms
/// The switch inside the section of [`SWITCH`].
const ON: &str = "on"; // fixed: the field render_settings.rs reads
/// The key of the muted codes, which `settings.mute` adds to (LOG-5).
const MUTE: &str = "log.mute"; // fixed: the log settings' key (log-levels section 5.2)
/// Where a change is written before it replaces the settings file.
const TEMP: &str = ".atlas/settings.tmp"; // fixed: the session's state folder, on the project's own volume

/// The values of one setting by the layer that gives them, the one that decides first.
type Layers = Vec<(&'static str, Value)>;

fn text(s: impl Into<String>) -> Value {
    Value::Str(s.into())
}

fn arg<'a>(args: &'a Value, name: &str) -> &'a str {
    match args.field(name) {
        Some(Value::Str(s)) => s,
        _ => "",
    }
}

fn session(host: &ProjectHost) -> Result<&Session> {
    host.session.as_ref().ok_or_else(|| err!(NOT_OPEN))
}

/// The declaration of `key`.
///
/// # Errors
/// `ATL-PROJECT-0046` for a person's key, `ATL-PROJECT-0047` for a retired one, `ATL-CFG-0001`
/// for one nothing declares.
fn declared<'a>(catalogue: &'a Config, key: &str) -> Result<&'a Spec> {
    if PERSONS.iter().any(|space| key.starts_with(space)) {
        return Err(err!(PERSONS_KEY, key = key));
    }
    if let Some(retired) = retired_setting(key) {
        return Err(retired);
    }
    catalogue
        .spec(key)
        .ok_or_else(|| err!(UNKNOWN_KEY, key = key))
}

/// The scalar `value` as a parameter.
fn param(value: &Value) -> Option<Param> {
    match value {
        Value::Bool(b) => Some(Param::Bool(*b)),
        Value::Int(n) => Some(Param::Int(*n)),
        Value::UInt(n) => i64::try_from(*n).ok().map(Param::Int),
        Value::Float(x) => Some(Param::Float(*x)),
        Value::Str(s) => Some(Param::Text(s.clone())),
        _ => None,
    }
}

fn plain(value: &Param) -> Value {
    match value {
        Param::Bool(b) => Value::Bool(*b),
        Param::Int(n) => Value::Int(*n),
        Param::Float(x) => Value::Float(*x),
        Param::Text(s) => text(s.as_str()),
    }
}

/// `value` as the document may hold it for `key`: a scalar is checked against its declaration
/// (and a whole number for a float key becomes a float); what is not one scalar is left to the
/// reader of its section.
///
/// # Errors
/// The errors of [`declared`] and those of the declaration (`ATL-CFG-*`).
fn checked(catalogue: &Config, key: &str, value: &Value) -> Result<Value> {
    let spec = declared(catalogue, key)?;
    if document_keys().iter().any(|d| d.key == key) {
        return Ok(value.clone());
    }
    let given = param(value).ok_or_else(|| {
        err!(
            TYPE_MISMATCH,
            key = key,
            expected = spec.default_value().type_name(),
            got = "another kind of value"
        )
    })?;
    let mut trial = Config::new(vec![spec.clone()])?;
    trial.set(Layer::Project, key, given)?;
    Ok(trial.get(key).map_or(Value::Null, plain))
}

/// What is at `parts` of the document.
fn at<'a>(document: &'a Value, parts: &[&str]) -> Option<&'a Value> {
    parts
        .iter()
        .try_fold(document, |value, part| value.field(part))
}

/// What the document holds for `key`, if anything.
fn stored(document: &Value, key: &str) -> Option<Value> {
    let parts: Vec<&str> = key.split('.').collect();
    let found = at(document, &parts)?;
    if key == SWITCH && matches!(found, Value::Struct(_)) {
        return Some(found.field(ON).cloned().unwrap_or(Value::Bool(true)));
    }
    Some(found.clone())
}

/// The layers that give `key` a value: the project's document when it sets it, and the default.
fn layers(catalogue: &Config, document: &Value, key: &str) -> Result<Layers> {
    let spec = declared(catalogue, key)?;
    let default = document_keys()
        .into_iter()
        .find(|d| d.key == key)
        .map_or_else(|| plain(spec.default_value()), |d| d.default);
    let mut out = Vec::new();
    if let Some(value) = stored(document, key) {
        out.push(("project", checked(catalogue, key, &value)?));
    }
    out.push(("default", default));
    Ok(out)
}

/// `{ key, value, layer }` of `key`, with the fields `more` after them.
fn row(key: &str, layers: &Layers, more: Vec<(String, Value)>) -> Value {
    let (layer, value) = layers.first().cloned().unwrap_or(("default", Value::Null));
    let mut fields = vec![
        ("key".to_owned(), text(key)),
        ("value".to_owned(), value),
        ("layer".to_owned(), text(layer)),
    ];
    fields.extend(more);
    Value::Struct(fields)
}

fn row_fields() -> Vec<Field> {
    vec![
        Field::required("key", Schema::Str),
        Field::required("value", Schema::Any),
        Field::required("layer", Schema::Str),
    ]
}

/// The settings text with `key` set to `value`, or without it when `value` is `None`.
///
/// # Errors
/// The refusals of the declaration (`ATL-CFG-*`), a person's key (`ATL-PROJECT-0046`), a
/// value for a retired key (`ATL-PROJECT-0047`; one can be taken out), and the error of the
/// reader of the section when the result would not run: a fault this change made or
/// left in `key`, not one that was elsewhere in the section before (which also hides what its
/// reader would say after it, until it is repaired).
pub(crate) fn changed(
    catalogue: &Config,
    file: &str,
    before: &str,
    key: &str,
    value: Option<&Value>,
) -> Result<String> {
    if value.is_none() && retired_setting(key).is_some() {
        let document = parse_settings(file, before)?.value;
        return without_key(file, before, &document, key);
    }
    if declared(catalogue, key)?.is_read_only() {
        return Err(err!(READ_ONLY, key = key));
    }
    let document = parse_settings(file, before)?.value;
    let after = match value {
        Some(value) => {
            let value = checked(catalogue, key, value)?;
            with_key(file, before, &document, key, &value)?
        }
        None => without_key(file, before, &document, key)?,
    };
    if let Err(fault) = check_section(file, &after, key) {
        // A reader names the first fault only: one that names another key of a section that was
        // damaged before is not this change's.
        let names_key = fault.to_string().contains(&format!("`{key}`"));
        if names_key || check_section(file, before, key).is_ok() {
            return Err(fault);
        }
    }
    Ok(after)
}

/// The names that lead to `key` in `document`: its parts, and the switch inside when [`SWITCH`]
/// is written as a section.
fn parts<'a>(document: &Value, key: &'a str) -> Vec<&'a str> {
    let mut parts: Vec<&str> = key.split('.').collect();
    if key == SWITCH && matches!(at(document, &parts), Some(Value::Struct(_))) {
        parts.push(ON);
    }
    parts
}

fn steps(parts: &[&str]) -> Vec<Step> {
    parts
        .iter()
        .map(|part| Step::Field((*part).to_owned()))
        .collect()
}

/// `value` inside one struct per name of `parts`.
fn nested(parts: &[&str], value: &Value) -> Value {
    parts.iter().rev().fold(value.clone(), |inner, part| {
        Value::Struct(vec![((*part).to_owned(), inner)])
    })
}

fn with_key(
    file: &str,
    before: &str,
    document: &Value,
    key: &str,
    value: &Value,
) -> Result<String> {
    let parts = parts(document, key);
    let editor = Editor::new(file);
    if at(document, &parts).is_some() {
        return editor.set(before, &steps(&parts), value);
    }
    // The longest part of the way that is there, and the names still to make.
    let there = (0..parts.len())
        .rev()
        .find(|n| at(document, &parts[..*n]).is_some())
        .unwrap_or(0);
    let (way, rest) = parts.split_at(there);
    let held = at(document, way);
    if let (Some(Value::Struct(_)), Some((name, inner))) = (held, rest.split_first()) {
        return editor.insert_field(before, &steps(way), name, &nested(inner, value));
    }
    // A value stands where a section goes: the section takes its place, and keeps a switch.
    let mut section = nested(rest, value);
    if let (Some(Value::Bool(on)), Value::Struct(fields)) = (held, &mut section) {
        if way.join(".") == SWITCH {
            fields.insert(0, (ON.to_owned(), Value::Bool(*on)));
        }
    }
    editor.set(before, &steps(way), &section)
}

fn without_key(file: &str, before: &str, document: &Value, key: &str) -> Result<String> {
    let parts = parts(document, key);
    if at(document, &parts).is_none() {
        return Ok(before.to_owned());
    }
    Editor::new(file).remove_field(before, &steps(&parts))
}

/// What a change of one key does: the text the file has (`None` when there is no file) and the
/// text it gets.
struct Plan {
    before: Option<String>,
    after: String,
    /// Whether there is anything to write.
    changes: bool,
}

fn plan(host: &ProjectHost, key: &str, value: Option<&Value>) -> Result<Plan> {
    let session = session(host)?;
    let before = read_settings(session.root(), session.manifest())?;
    let start = match &before {
        Some(text) => text.clone(),
        None => to_text(&Document::new(
            "settings",
            SETTINGS_VERSION,
            Value::Struct(Vec::new()),
        ))?,
    };
    let file = &session.manifest().settings;
    let after = changed(&settings_catalogue()?, file, &start, key, value)?;
    Ok(Plan {
        before,
        changes: after != start,
        after,
    })
}

/// Writes the settings file (removes it for `None`): a temporary file renamed over it, so a
/// failure leaves the old one whole. The session's document limits follow the new text.
fn write(session: &mut Session, text: Option<&str>) -> Result<()> {
    let target = session.root().join(&session.manifest().settings);
    if let Some(text) = text {
        if let Some(folder) = target.parent() {
            std::fs::create_dir_all(folder).map_err(|e| io_error("create", folder, &e))?;
        }
        let temp = session.root().join(TEMP);
        let written = session
            .fs
            .write(&temp, text.as_bytes())
            .and_then(|()| session.fs.rename(&temp, &target));
        if let Err(error) = written {
            let _ = std::fs::remove_file(&temp);
            return Err(io_error("write", &target, &error));
        }
    } else {
        std::fs::remove_file(&target).map_err(|e| io_error("remove", &target, &e))?;
    }
    // A fault in the `format` section is told by what reads it next, not by this key's change.
    if let Ok(limits) = format_limits(session.root(), session.manifest()) {
        session.limits = limits;
    }
    Ok(())
}

/// The settings text that takes `done` back, `None` for no file.
///
/// # Errors
/// `ATL-PROJECT-0015` when the place the command changed was edited afterwards.
fn taken_back(host: &ProjectHost, done: &Plan) -> Result<Option<String>> {
    let session = session(host)?;
    let now = read_settings(session.root(), session.manifest())?;
    if now.as_deref() == Some(done.after.as_str()) {
        return Ok(done.before.clone());
    }
    now.zip(done.before.as_deref())
        .and_then(|(now, before)| Splice::between(before, &done.after).undo(&now))
        .map(Some)
        .ok_or_else(|| err!(UNDO_CONFLICT, scene = session.manifest().settings))
}

/// Changes one key and gives its new row with the inverse.
fn change(host: &mut ProjectHost, key: &str, value: Option<&Value>) -> Result<Done<ProjectHost>> {
    let plan = plan(host, key, value)?;
    let session = host.session.as_mut().ok_or_else(|| err!(NOT_OPEN))?;
    let document = parse_settings(&session.manifest().settings, &plan.after)?;
    // A retired key taken out has no value and no declaration left: its row is empty.
    let layers = match retired_setting(key) {
        Some(_) => Vec::new(),
        None => layers(&settings_catalogue()?, &document.value, key)?,
    };
    let value = row(key, &layers, Vec::new());
    if !plan.changes {
        return Ok(Done::with_inverse(value, |_| Ok(())));
    }
    write(session, Some(&plan.after))?;
    let plan = Arc::new(plan);
    let probed = Arc::clone(&plan);
    Ok(Done::with_checked_inverse(
        value,
        move |host| taken_back(host, &probed).map(drop),
        move |host| {
            let text = taken_back(host, &plan)?;
            let session = host.session.as_mut().ok_or_else(|| err!(NOT_OPEN))?;
            write(session, text.as_deref())
        },
    ))
}

/// The refusals of a dry run of a settings command: those of the real call.
///
/// # Errors
/// As the command.
pub(crate) fn check(host: &ProjectHost, spec: &CommandSpec, args: &Value) -> Result<()> {
    let key = arg(args, "key");
    match spec.id.as_str() {
        "settings.set" => plan(host, key, args.field("value")).map(drop),
        "settings.reset" => plan(host, key, None).map(drop),
        "settings.list" => list(host, arg(args, "prefix")).map(drop),
        _ => explain(host, key).map(drop),
    }
}

/// The settings document of the open project; an empty one when there is no file.
fn document(host: &ProjectHost) -> Result<Value> {
    let session = session(host)?;
    match read_settings(session.root(), session.manifest())? {
        Some(text) => Ok(parse_settings(&session.manifest().settings, &text)?.value),
        None => Ok(Value::Struct(Vec::new())),
    }
}

fn kind_name(spec: &Spec) -> &'static str {
    if let Some(d) = document_keys().iter().find(|d| d.key == spec.key()) {
        return d.kind;
    }
    match spec.default_value() {
        Param::Bool(_) => "bool",
        Param::Int(_) => "integer",
        Param::Float(_) => "float",
        Param::Text(_) => "text",
    }
}

fn explain(host: &ProjectHost, key: &str) -> Result<Value> {
    let document = document(host)?;
    let catalogue = settings_catalogue()?;
    let spec = declared(&catalogue, key)?;
    let layers = layers(&catalogue, &document, key)?;
    let chain = layers
        .iter()
        .map(|(layer, value)| {
            Value::Struct(vec![
                ("layer".to_owned(), text(*layer)),
                ("value".to_owned(), value.clone()),
            ])
        })
        .collect();
    let range = spec.range_of().map_or(Value::Null, |(min, max)| {
        Value::List(vec![Value::Float(min), Value::Float(max)])
    });
    let choices = spec.choices_of().iter().map(text).collect();
    let more = [
        ("type", text(kind_name(spec))),
        ("unit", text(spec.unit_name())),
        ("scope", text(spec.scope_of().name())),
        ("range", range),
        ("choices", Value::List(choices)),
        ("applies", text(spec.apply_of().name())),
        ("read_only", Value::Bool(spec.is_read_only())),
        ("doc", text(spec.description())),
        ("layers", Value::List(chain)),
    ];
    let more = more.map(|(name, value)| (name.to_owned(), value)).to_vec();
    Ok(row(key, &layers, more))
}

fn list(host: &ProjectHost, prefix: &str) -> Result<Value> {
    let document = document(host)?;
    let catalogue = settings_catalogue()?;
    let rows = catalogue
        .specs()
        .filter(|spec| spec.key().starts_with(prefix))
        .map(|spec| {
            let layers = layers(&catalogue, &document, spec.key())?;
            Ok(row(spec.key(), &layers, Vec::new()))
        })
        .collect::<Result<Vec<_>>>()?;
    let rows = Value::List(rows);
    Ok(Value::Struct(vec![("settings".to_owned(), rows)]))
}

fn key_args() -> Schema {
    Schema::Object(vec![Field::required("key", Schema::Str)])
}

fn key_example() -> Value {
    Value::Struct(vec![("key".to_owned(), text("physics.gravity"))])
}

fn explained_fields() -> Vec<Field> {
    let layer = Schema::Object(vec![
        Field::required("layer", Schema::Str),
        Field::required("value", Schema::Any),
    ]);
    let mut fields = row_fields();
    fields.extend([
        Field::required("type", Schema::Str),
        Field::required("unit", Schema::Str),
        Field::required("scope", Schema::Str),
        Field::required("range", Schema::Any),
        Field::required("choices", Schema::List(Box::new(Schema::Str))),
        Field::required("applies", Schema::Str),
        Field::required("read_only", Schema::Bool),
        Field::required("doc", Schema::Str),
        Field::required("layers", Schema::List(Box::new(layer))),
    ]);
    fields
}

/// Registers the settings commands.
///
/// # Errors
/// A registry error (a duplicate id when registered twice).
pub(crate) fn register(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let rows = Schema::List(Box::new(Schema::Object(row_fields())));
    let list_spec = CommandSpec::new(
        "settings.list",
        "List the project's settings with their values and the layer that decides each",
        Tier::Read,
        Schema::Object(vec![Field::optional("prefix", Schema::Str)]),
        Schema::Object(vec![Field::required("settings", rows)]),
        Value::Struct(vec![("prefix".to_owned(), text("physics."))]),
    );
    registry.register(shown(list_spec).remote(), |host, args| {
        Ok(Done::new(list(host, arg(args, "prefix"))?))
    })?;
    let get = CommandSpec::new(
        "settings.get",
        "Read one setting of the project and the layer that decides it",
        Tier::Read,
        key_args(),
        Schema::Object(row_fields()),
        key_example(),
    );
    registry.register(shown(get).remote(), |host, args| {
        let key = arg(args, "key");
        let layers = layers(&settings_catalogue()?, &document(host)?, key)?;
        Ok(Done::new(row(key, &layers, Vec::new())))
    })?;
    let explain_spec = CommandSpec::new(
        "settings.explain",
        "Explain one setting: what it does, its type, unit and scope, and its value in each layer",
        Tier::Read,
        key_args(),
        Schema::Object(explained_fields()),
        key_example(),
    );
    registry.register(shown(explain_spec).remote(), |host, args| {
        Ok(Done::new(explain(host, arg(args, "key"))?))
    })?;
    let gravity = [0.0, -1.62, 0.0].map(Value::Float).to_vec();
    let set = CommandSpec::new(
        "settings.set",
        "Set one setting in the project's settings file",
        Tier::Edit,
        Schema::Object(vec![
            Field::required("key", Schema::Str),
            Field::required("value", Schema::Any),
        ]),
        Schema::Object(row_fields()),
        Value::Struct(vec![
            ("key".to_owned(), text("physics.gravity")),
            ("value".to_owned(), Value::List(gravity)),
        ]),
    );
    registry.register(shown(set).remote().undoable(), |host, args| {
        let value = args.field("value").cloned().unwrap_or(Value::Null);
        change(host, arg(args, "key"), Some(&value))
    })?;
    let reset = CommandSpec::new(
        "settings.reset",
        "Take one setting out of the project's settings file, so its default decides",
        Tier::Edit,
        key_args(),
        Schema::Object(row_fields()),
        key_example(),
    );
    registry.register(shown(reset).remote().undoable(), |host, args| {
        change(host, arg(args, "key"), None)
    })?;
    let mute = CommandSpec::new(
        "settings.mute",
        "Mute one code in the project's log: its lines below error are no longer printed",
        Tier::Edit,
        Schema::Object(vec![Field::required("code", Schema::Str)]),
        Schema::Object(row_fields()),
        Value::Struct(vec![("code".to_owned(), text("ATL-PROJECT-0036"))]),
    );
    registry.register(shown(mute).remote().undoable(), |host, args| {
        let muted = muted_with(&document(host)?, arg(args, "code"));
        change(host, MUTE, Some(&muted))
    })
}

/// The project's muted codes with `code` after them (once): the reader of the section judges
/// the code when the list is written.
fn muted_with(document: &Value, code: &str) -> Value {
    let mut list = match stored(document, MUTE) {
        Some(Value::List(items)) => items,
        _ => Vec::new(),
    };
    let code = text(code.trim());
    if !list.contains(&code) {
        list.push(code);
    }
    Value::List(list)
}
