//! The fields that a Lua behaviour exports (IN-4, inspector-scripts section 4.2).
//!
//! The host gives the script the table `export` before its file runs. [`declared`] reads the
//! statements `export.name = value` at the top level of the text, in order, with the `---` lines
//! right above each: words for the tooltip, and `---@tag` lines for the rest. `---@behaviour`
//! right above `tick` makes the script a component. What a field starts with, and so its type, is
//! what the table holds once the file ran ([`Fields::of`]).
//!
//! In a call the table has the values of the entity ([`Fields::put`]), and what the call left in it
//! is read back ([`Fields::take`]). Between runs it has the first values again, so nothing of an
//! entity stays in the script.

use std::collections::BTreeSet;
use std::sync::Arc;

use atlas_core::{AtlasError, Diagnostic, ErrorInfo, Result};
use atlas_lang::{Type, Value as Given};
use atlas_reflect::{FieldRange, FieldSchema, Value as Data};
use atlas_script::{one_nan, Exports, ENTRY};
use mlua::{Lua, LuaString, Table, Value};

use crate::errors::{
    BAD_ANNOTATION, BAD_FIELD, BAD_VALUE, NOT_BEHAVIOUR, NO_FIELD, UNKNOWN_ANNOTATION,
};
use crate::locals::{tokens, Token};
use crate::sandbox::raise;
use crate::scan::{line_end, long_close, long_open};
use crate::system::run::{expected, found, from_lua};

/// The name of the table of the fields.
pub(crate) const EXPORT: &str = "export"; // fixed: inspector-scripts section 4.2
/// Bytes that a text of a field may have.
const TEXT_BYTES: usize = 65_536; // fixed: each entity keeps its own, outside the memory limit of the script
/// Characters of a name that a refusal shows.
const SHOWN: usize = 40; // fixed: a message is one line

/// The annotations of a field, and the one of `tick`.
const TAGS: [&str; 8] = [
    "range", "step", "unit", "group", "hidden", "advanced", "was", BEHAVIOUR,
]; // fixed: inspector-scripts section 4.2 (later: type, enum, multiline)
/// The annotation that makes a script a component.
const BEHAVIOUR: &str = "behaviour"; // fixed: inspector-scripts section 4.2

/// A `---` line on a line of its own.
#[derive(Clone, Copy)]
struct Note<'t> {
    at: usize,
    /// Without the three dashes.
    text: &'t str,
}

impl<'t> Note<'t> {
    /// The tag of an annotation and what follows it.
    fn tag(&self) -> Option<(&'t str, &'t str)> {
        let rest = self.text.trim_start().strip_prefix('@')?;
        let (tag, rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        Some((tag.trim(), rest.trim()))
    }
}

/// What the text of a script declares.
#[derive(Default)]
pub(crate) struct Declared {
    /// The exported fields in the order of the file, each with its place in the text.
    fields: Vec<(FieldSchema, usize)>,
    /// `tick` carries `---@behaviour`.
    behaviour: bool,
    /// The first fault of a field, which counts only in a behaviour: another script may have a
    /// table of its own with that name, and annotations of its own.
    fault: Option<AtlasError>,
}

/// Reads the text of a script.
struct Reader<'t> {
    file: &'t str,
    text: &'t str,
    out: Declared,
    group: Option<String>,
}

fn fault(
    info: &ErrorInfo,
    (file, text, at): (&str, &str, usize),
    args: &[(&str, String)],
) -> AtlasError {
    let mut all = vec![("script", file.to_owned())];
    all.extend(args.iter().cloned());
    let before = text.as_bytes().iter().take(at);
    let line = before.filter(|b| **b == b'\n').count() + 1;
    AtlasError::coded(Diagnostic::new(info, &all).with_context("line", line.to_string()))
}

/// The comments of `text` between `from` and `to`, where no token is: the `---` lines right above
/// `to`, and the others. `first` says that nothing comes before `from`.
fn notes(text: &str, (from, to): (usize, usize), first: bool) -> (Vec<Note<'_>>, Vec<Note<'_>>) {
    let bytes = text.as_bytes();
    let (mut above, mut others) = (Vec::new(), Vec::new());
    // Ends of lines since the last comment, or since the token before.
    let (mut lines, mut own_line) = (0, first);
    let mut i = from;
    while i < to {
        if bytes.get(i..i + 2) != Some(b"--") {
            if bytes.get(i) == Some(&b'\n') {
                (lines, own_line) = (lines + 1, true);
            }
            i += 1;
            continue;
        }
        let start = i;
        let long = long_open(bytes, i + 2);
        i = match long {
            Some((open, level)) => long_close(bytes, i + 2 + open, level),
            None => line_end(bytes, i),
        };
        let comment = text.get(start..i).unwrap_or_default();
        let words = comment.strip_prefix("---").filter(|t| !t.starts_with('-'));
        // Only lines one right below the other are of one statement.
        if lines != 1 || words.is_none() || !own_line {
            others.append(&mut above);
        }
        if let (Some(text), None) = (words, long) {
            let note = Note { at: start, text };
            if own_line { &mut above } else { &mut others }.push(note);
        }
        (lines, own_line) = (0, false);
    }
    if lines != 1 {
        others.append(&mut above);
    }
    (above, others)
}

/// Whether `text` is a name a field may have had.
fn is_name(text: &str) -> bool {
    !text.starts_with(|c: char| c.is_ascii_digit())
        && !text.is_empty()
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// What the annotation `tag` with `rest` says of the field `schema`.
fn annotate(
    schema: &mut FieldSchema,
    group: &mut Option<String>,
    tag: &str,
    rest: &str,
) -> std::result::Result<(), String> {
    let number = |text: &str| text.parse::<f64>().ok().filter(|n| n.is_finite());
    match tag {
        "range" => {
            let numbers: Vec<Option<f64>> = rest.split_whitespace().map(number).collect();
            let [Some(min), Some(max)] = numbers[..] else {
                return Err("takes two numbers, as in `---@range 0 20`".to_owned());
            };
            if min > max {
                return Err(format!("has the minimum {min} above the maximum {max}"));
            }
            schema.range = Some(FieldRange { min, max });
        }
        "step" => {
            let step = number(rest).filter(|step| *step > 0.0);
            schema.step = Some(step.ok_or("takes one number above zero")?);
        }
        "unit" if rest.is_empty() => return Err("takes a text, as in `---@unit m/s`".to_owned()),
        "unit" => schema.unit = Some(rest.to_owned()),
        "group" => *group = (!rest.is_empty()).then(|| rest.to_owned()),
        "was" if is_name(rest) => schema.was.push(rest.to_owned()),
        "was" => return Err("takes one earlier name of the field".to_owned()),
        BEHAVIOUR => return Err(format!("belongs right above `function {ENTRY}(e)`")),
        _ if !rest.is_empty() => return Err("takes nothing after it".to_owned()),
        "hidden" => schema.hidden = true,
        _ => schema.advanced = true,
    }
    Ok(())
}

impl Reader<'_> {
    fn wrong(&mut self, at: usize, info: &ErrorInfo, args: &[(&str, String)]) {
        if self.out.fault.is_none() {
            self.out.fault = Some(fault(info, (self.file, self.text, at), args));
        }
    }

    fn annotation(&mut self, note: Note<'_>, tag: &str, reason: String) {
        let args = [("name", tag.to_owned()), ("reason", reason)];
        self.wrong(note.at, &BAD_ANNOTATION, &args);
    }

    /// The field `name` at `at` with the `notes` right above it.
    fn field(&mut self, name: &str, at: usize, notes: &[Note<'_>]) {
        let mut schema = FieldSchema::new(name, "");
        let (mut docs, mut seen) = (Vec::new(), BTreeSet::new());
        for note in notes {
            let Some((tag, rest)) = note.tag() else {
                let line = note.text.strip_prefix(' ').unwrap_or(note.text);
                docs.push(line.trim_end());
                continue;
            };
            if !TAGS.contains(&tag) {
                let shown = tag.chars().take(SHOWN).collect();
                self.wrong(note.at, &UNKNOWN_ANNOTATION, &[("name", shown)]);
            } else if tag != "was" && !seen.insert(tag) {
                self.annotation(*note, tag, "is there twice".to_owned());
            } else if let Err(why) = annotate(&mut schema, &mut self.group, tag, rest) {
                self.annotation(*note, tag, why);
            }
        }
        schema.doc = (!docs.is_empty()).then(|| docs.join("\n"));
        schema.group.clone_from(&self.group);
        if self.out.fields.iter().any(|(field, _)| field.name == name) {
            let reason = "its top level sets it twice".to_owned();
            let args = [("name", name.to_owned()), ("reason", reason)];
            self.wrong(at, &BAD_FIELD, &args);
        }
        self.out.fields.push((schema, at));
    }

    /// The annotations of `notes`, which are right above `tick`, or above nothing they are for.
    fn others(&mut self, notes: &[Note<'_>], tick: bool) -> Result<()> {
        for note in notes {
            let Some((tag, rest)) = note.tag() else {
                continue;
            };
            let place = (self.file, self.text, note.at);
            if tick && tag == BEHAVIOUR && rest.is_empty() && !self.out.behaviour {
                self.out.behaviour = true;
            } else if tag == BEHAVIOUR {
                let reason = format!("belongs once, and alone, right above `function {ENTRY}(e)`");
                let args = [("name", tag.to_owned()), ("reason", reason)];
                return Err(fault(&BAD_ANNOTATION, place, &args));
            } else if tick && tag.to_ascii_lowercase().starts_with("behav") {
                // One that is almost right would make a system of the script.
                let shown = tag.chars().take(SHOWN).collect();
                return Err(fault(&UNKNOWN_ANNOTATION, place, &[("name", shown)]));
            } else if TAGS.contains(&tag) {
                let reason = "is not right above a field, `export.name = value`".to_owned();
                self.annotation(*note, tag, reason);
            }
        }
        Ok(())
    }
}

/// Reads what the text of `file` declares; one that Lua refuses gives any answer.
///
/// # Errors
/// `ATL-LUA-0013` for a `---@behaviour` that is not right above `tick`, `ATL-LUA-0012` for one
/// written almost so; and for a behaviour, the first annotation the engine does not know
/// (`ATL-LUA-0012`) or cannot read (`ATL-LUA-0013`) and the first field set twice
/// (`ATL-LUA-0014`), each with its line.
pub(crate) fn declared(file: &str, text: &str) -> Result<Declared> {
    let mut reader = Reader {
        file,
        text,
        out: Declared::default(),
        group: None,
    };
    let tokens = tokens(text.as_bytes());
    let token = |at: usize| tokens.get(at).map(|(token, ..)| *token);
    let (mut depth, mut end) = (0_usize, 0);
    for (at, &(here, start, after)) in tokens.iter().enumerate() {
        let (above, others) = notes(text, (end, start), at == 0);
        end = after;
        reader.others(&others, false)?;
        let before = at.checked_sub(1).and_then(token);
        let inside = matches!(
            before,
            Some(Token::Mark("." | ":" | ",") | Token::Word("local"))
        );
        let next = [at + 1, at + 2, at + 3].map(token);
        match (here, next) {
            _ if depth > 0 || inside => reader.others(&above, false)?,
            (
                Token::Name(EXPORT),
                [Some(Token::Mark(".")), Some(Token::Name(name)), Some(Token::Mark("="))],
            ) => reader.field(name, start, &above),
            (Token::Word("function"), [Some(Token::Name(ENTRY)), Some(Token::Mark("(")), _])
            | (Token::Name(ENTRY), [Some(Token::Mark("=")), ..]) => reader.others(&above, true)?,
            _ => reader.others(&above, false)?,
        }
        match here {
            Token::Word("function" | "do" | "if" | "repeat") | Token::Mark("(" | "[" | "{") => {
                depth += 1;
            }
            Token::Word("end" | "until") | Token::Mark(")" | "]" | "}") => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    let (above, others) = notes(text, (end, text.len()), tokens.is_empty());
    reader.others(&others, false)?;
    reader.others(&above, false)?;
    let mut out = reader.out;
    match out.fault.take() {
        Some(fault) if out.behaviour => Err(fault),
        _ => Ok(out),
    }
}

/// A key of the table as a refusal shows it.
fn shown(key: &Value) -> String {
    match key {
        Value::String(text) => text.to_string_lossy().chars().take(SHOWN).collect(),
        other => found(other),
    }
}

/// The value a field starts with and the Rust name of its type.
fn first(value: &Value) -> std::result::Result<(Given, &'static str), String> {
    Ok(match value {
        Value::Boolean(b) => (Given::Bool(*b), "bool"),
        Value::Integer(i) => (Given::I64(*i), "i64"),
        Value::Number(f) => (Given::F64(one_nan(*f)), "f64"),
        Value::String(text) => {
            let text = text.to_str().map_err(|_| "its text is not UTF-8")?;
            if text.len() > TEXT_BYTES {
                return Err(format!("its text has more than {TEXT_BYTES} bytes"));
            }
            (Given::Str((&*text).into()), "String")
        }
        other => {
            let kind = found(other);
            return Err(format!("{kind} is no number, boolean or text"));
        }
    })
}

/// `value` as the inspector resets a field to it.
fn data(value: &Given) -> Data {
    match value {
        Given::Bool(b) => Data::Bool(*b),
        Given::I64(i) => Data::Int(*i),
        Given::F64(f) => Data::Float(*f),
        Given::Str(text) => Data::Str(text.to_string()),
        // `first` makes no other.
        _ => Data::Null,
    }
}

/// The bytes of the texts among `values`.
pub(crate) fn text_bytes<'v>(values: impl Iterator<Item = &'v Given>) -> usize {
    let bytes = values.map(|value| match value {
        Given::Str(text) => text.len(),
        _ => 0,
    });
    bytes.sum()
}

/// The fields of a behaviour and the table a script sees them in.
pub(crate) struct Fields {
    pub(crate) exports: Arc<Exports>,
    table: Table,
    /// The name of the table among the globals.
    export: LuaString,
    /// The name of each field, and what it starts with.
    each: Vec<(LuaString, Given)>,
}

impl Fields {
    /// The fields of the script `file`, whose top level ran in `lua` and left them in `table`.
    /// `None` for a system, whose global `export` is nothing of the engine.
    pub(crate) fn of(
        lua: &Lua,
        (file, text): (&str, &str),
        declared: Declared,
        table: Table,
    ) -> Result<Option<Self>> {
        let mut keys = Vec::new();
        let read = |e: mlua::Error| {
            let reason = format!("the table cannot be read: {e}");
            let args = [("name", EXPORT.to_owned()), ("reason", reason)];
            fault(&BAD_FIELD, (file, text, 0), &args)
        };
        let listed = table.for_each::<Value, Value>(|key, _| {
            keys.push(key);
            Ok(())
        });
        listed.map_err(read)?;
        let globals = lua.globals();
        let held = globals.raw_get::<Value>(EXPORT).map_err(read)?;
        let ours = held.as_table() == Some(&table);
        let at = declared.fields.first().map_or(0, |(_, at)| *at);
        if !declared.behaviour {
            if let Some(key) = keys.first() {
                let args = [("name", shown(key))];
                return Err(fault(&NOT_BEHAVIOUR, (file, text, at), &args));
            }
            if ours {
                globals.raw_set(EXPORT, Value::Nil).map_err(read)?;
            }
            return Ok(None);
        }
        let refuse = |name: String, at: usize, reason: &str| {
            let args = [("name", name), ("reason", reason.to_owned())];
            Err(fault(&BAD_FIELD, (file, text, at), &args))
        };
        if !ours {
            return refuse(EXPORT.to_owned(), at, ANOTHER);
        }
        let known = |key: &Value| {
            let name = key.as_string().map(|name| name.as_bytes().to_vec());
            let mut fields = declared.fields.iter();
            fields.any(|(field, _)| Some(field.name.as_bytes()) == name.as_deref())
        };
        if let Some(key) = keys.iter().find(|key| !known(key)) {
            let reason = "a field is a statement of its own at the top level of the file, \
                          `export.name = value`";
            return refuse(shown(key), 0, reason);
        }
        let (mut each, mut all) = (Vec::new(), Vec::new());
        for (mut schema, at) in declared.fields {
            let name = lua.create_string(&schema.name).map_err(read)?;
            let value: Value = table.raw_get(&name).map_err(read)?;
            let (value, ty) = match first(&value) {
                Ok(first) => first,
                Err(why) => return refuse(schema.name, at, &why),
            };
            ty.clone_into(&mut schema.type_name);
            schema.default = Some(data(&value));
            each.push((name, value.clone()));
            all.push((schema, value));
        }
        let fields = Self {
            exports: Arc::new(Exports::new(file, all)),
            table,
            export: lua.create_string(EXPORT).map_err(read)?,
            each,
        };
        fields.seal(lua, file).map_err(read)?;
        Ok(Some(fields))
    }

    /// From here on the table takes and gives only the names of the fields.
    fn seal(&self, lua: &Lua, file: &str) -> mlua::Result<()> {
        let names = self.exports.fields().map(|field| field.name.clone());
        let names: Arc<BTreeSet<String>> = Arc::new(names.collect());
        let file: Arc<str> = file.into();
        let check = move |key: &Value| {
            // A field that a call emptied is still one.
            let name = key.as_string().map(LuaString::to_string_lossy);
            if name.is_some_and(|name| names.contains(&name)) {
                return Ok(());
            }
            let args = [("script", file.to_string()), ("name", shown(key))];
            Err(raise(AtlasError::coded(Diagnostic::new(&NO_FIELD, &args))))
        };
        let (write, read) = (check.clone(), check);
        let meta = lua.create_table()?;
        meta.raw_set(
            "__index",
            lua.create_function(move |_, (_, key): (Value, Value)| read(&key))?,
        )?;
        meta.raw_set(
            "__newindex",
            lua.create_function(move |_, (table, key, value): (Table, Value, Value)| {
                write(&key)?;
                table.raw_set(key, value)
            })?,
        )?;
        meta.raw_set("__metatable", false)?;
        self.table.set_metatable(Some(meta))
    }

    /// Gives the script the `values` of an entity.
    pub(crate) fn put(&self, lua: &Lua, values: &[Given]) -> mlua::Result<()> {
        // A call that failed may have put something else there.
        lua.globals().raw_set(&self.export, &self.table)?;
        for ((name, _), value) in self.each.iter().zip(values) {
            self.table.raw_set(name, to_lua(lua, value)?)?;
        }
        Ok(())
    }

    /// Puts what the fields start with back.
    pub(crate) fn reset(&self, lua: &Lua) -> mlua::Result<()> {
        lua.globals().raw_set(&self.export, &self.table)?;
        for (name, first) in &self.each {
            self.table.raw_set(name, to_lua(lua, first)?)?;
        }
        Ok(())
    }

    /// What a call of the script `file` left in the fields, but for the texts that are still those
    /// of `old`, each with the place of its field. `lua_error` makes a refusal of an error of Lua.
    pub(crate) fn take(
        &self,
        (lua, file): (&Lua, &str),
        old: &[Given],
        lua_error: impl Fn(mlua::Error) -> AtlasError,
    ) -> Result<Vec<(usize, Given)>> {
        let coded = |info, args: &[(&str, String)]| {
            let mut all = vec![("script", file.to_owned())];
            all.extend(args.iter().cloned());
            AtlasError::coded(Diagnostic::new(info, &all))
        };
        let held: Value = lua.globals().raw_get(&self.export).map_err(&lua_error)?;
        if held.as_table() != Some(&self.table) {
            let args = [("name", EXPORT.to_owned()), ("reason", ANOTHER.to_owned())];
            return Err(coded(&BAD_FIELD, &args));
        }
        let mut out = Vec::with_capacity(self.each.len());
        for (place, ((name, first), old)) in self.each.iter().zip(old).enumerate() {
            let value: Value = self.table.raw_get(name).map_err(&lua_error)?;
            if let (Value::String(new), Given::Str(old)) = (&value, old) {
                if *new.as_bytes() == *old.as_bytes() {
                    continue;
                }
            }
            let ty = first.ty();
            let long = value.as_string().map(|text| text.as_bytes().len());
            let long = long.filter(|len| ty == Type::Str && *len > TEXT_BYTES);
            let given = if long.is_some() {
                None
            } else {
                from_lua(&value, ty)
            };
            out.push(match given {
                Some(Data::Bool(b)) => (place, Given::Bool(b)),
                Some(Data::Int(i)) => (place, Given::I64(i)),
                Some(Data::Float(f)) => (place, Given::F64(f)),
                Some(Data::Str(text)) => (place, Given::Str(text.into())),
                _ => {
                    let (found, expected) = match long {
                        Some(len) => (
                            format!("a text of {len} bytes"),
                            format!("a text of at most {TEXT_BYTES} bytes"),
                        ),
                        None => (found(&value), expected(ty)),
                    };
                    let field = format!("{EXPORT}.{}", name.to_string_lossy());
                    let args = [("field", field), ("found", found), ("expected", expected)];
                    return Err(coded(&BAD_VALUE, &args));
                }
            });
        }
        Ok(out)
    }

    /// Whether the table has the first value of each field and nothing else, as between runs.
    pub(crate) fn untouched(&self) -> bool {
        let mut count = 0;
        let listed = self.table.for_each::<Value, Value>(|_, _| {
            count += 1;
            Ok(())
        });
        listed.is_ok() && count == self.each.len()
    }
}

/// Why `export` itself is refused.
const ANOTHER: &str = "it put something else in the place of the table `export`"; // fixed: a part of a message

fn to_lua(lua: &Lua, value: &Given) -> mlua::Result<Value> {
    Ok(match value {
        Given::Bool(b) => Value::Boolean(*b),
        Given::I64(i) => Value::Integer(*i),
        Given::F64(f) => Value::Number(*f),
        Given::Str(text) => Value::String(lua.create_string(text.as_str())?),
        // `first` makes no other.
        _ => Value::Nil,
    })
}
