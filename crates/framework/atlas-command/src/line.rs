//! The console line (design: console commands, section 2): a typed line is split into
//! statements at `;`, each statement is classified (a built-in, a command, a lone settings key
//! or a script snippet, in that order) and the words of a command are mapped onto its argument
//! [`Schema`]. The text is untrusted: every step answers or refuses with a code, never panics,
//! and nesting is bounded by [`MAX_DEPTH`](crate::MAX_DEPTH).

use atlas_core::{AtlasError, Diagnostic, Fix, Location, Result, Span};
use atlas_reflect::Value;

use crate::errors::{BAD_WORD, UNKNOWN_LINE_ID};
use crate::line_lexer::Lexer;
use crate::schema::{Field, Schema};
use crate::spec::CommandSpec;

/// The longest command id (the registry refuses longer ones).
const MAX_ID: usize = 64; // fixed: the same limit as the registry's ids
/// The file name of a span in a console line.
const SPAN_FILE: &str = "console"; // fixed: a typed line has no file
/// The most text of one word quoted back in an error.
const SHOWN: usize = 40; // fixed: an error line stays one line

/// A typed line split into statements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The statements in order; empty ones (`;;`, blanks) are left out.
    pub statements: Vec<Statement>,
}

/// One statement of a line: its trimmed text and where it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    /// The text, without the spaces around it.
    pub text: String,
    /// Byte offset of the text in the whole line (spans and errors count from the line).
    pub start: usize,
}

impl Statement {
    /// The first word: the text up to the first space.
    #[must_use]
    pub fn first_word(&self) -> &str {
        self.text.split(char::is_whitespace).next().unwrap_or("")
    }

    /// The words after the first, read with quotes, escapes, `key=value` and `[..]`/`{..}`.
    /// A snippet is never read this way: only built-ins and commands have words.
    ///
    /// # Errors
    /// `ATL-CMD-0017` naming the byte in the line: an unclosed quote or bracket, an unknown
    /// escape, a missing value, separator or space, or nesting deeper than
    /// [`MAX_DEPTH`](crate::MAX_DEPTH).
    pub fn words(&self) -> Result<Vec<Word>> {
        let mut lexer = Lexer::new(&self.text, self.start);
        lexer.skip_first_word();
        let mut words = Vec::new();
        loop {
            lexer.skip_space();
            if lexer.peek().is_none() {
                return Ok(words);
            }
            words.push(lexer.word()?);
        }
    }
}

/// A value as it was written, before a schema gives it a type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Atom {
    /// A word or quoted text.
    Text {
        /// The text, quotes removed and escapes applied.
        text: String,
        /// Whether any part was quoted (quoted text is always text).
        quoted: bool,
    },
    /// `[a, b]`.
    List(Vec<Atom>),
    /// `{name: value, ...}` in the order written.
    Object(Vec<(String, Atom)>),
}

/// One word after the first: positional, or naming a field with `name=value`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// The field it names, if written `name=value`.
    pub name: Option<String>,
    /// The value.
    pub value: Atom,
}

/// The built-ins of the console line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    /// `help [name]`.
    Help,
    /// `get key`.
    Get,
    /// `set key value`.
    Set,
    /// `reset key`.
    Reset,
    /// `explain key`.
    Explain,
    /// `list [prefix]`.
    List,
    /// `history`.
    History,
    /// `clear`.
    Clear,
}

impl Builtin {
    /// Every built-in.
    pub const ALL: [Self; 8] = [
        Self::Help,
        Self::Get,
        Self::Set,
        Self::Reset,
        Self::Explain,
        Self::List,
        Self::History,
        Self::Clear,
    ];

    /// The word that runs it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Help => "help",
            Self::Get => "get",
            Self::Set => "set",
            Self::Reset => "reset",
            Self::Explain => "explain",
            Self::List => "list",
            Self::History => "history",
            Self::Clear => "clear",
        }
    }

    /// The built-in a word names.
    #[must_use]
    pub fn from_name(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.name() == word)
    }

    /// The names of its words and how many are required.
    fn params(self) -> (&'static [&'static str], usize) {
        match self {
            Self::Help => (&["name"], 0),
            Self::List => (&["prefix"], 0),
            Self::Get | Self::Reset | Self::Explain => (&["key"], 1),
            Self::Set => (&["key", "value"], 2),
            Self::History | Self::Clear => (&[], 0),
        }
    }

    fn check(self, words: &[Word]) -> Result<()> {
        let (params, required) = self.params();
        if let Some(name) = words.iter().find_map(|w| w.name.as_deref()) {
            return Err(bad(
                self.name(),
                name,
                "a built-in takes no `name=value` words",
            ));
        }
        if let Some(missing) = params.get(words.len()).filter(|_| words.len() < required) {
            return Err(bad(self.name(), missing, "missing"));
        }
        if let Some(extra) = words.get(params.len()) {
            let reason = format!("one word too many: {}", show(&extra.value));
            return Err(bad(self.name(), &word_label(params.len()), &reason));
        }
        Ok(())
    }
}

/// What a statement is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Class {
    /// A built-in with its words (their number already checked).
    Builtin(Builtin, Vec<Word>),
    /// A registered command id with the words after it.
    Command(String, Vec<Word>),
    /// A settings key alone: read it, the same as `get key`.
    Setting(String),
    /// Anything else: the statement's text for the script runner.
    Snippet(String),
}

/// Splits a line into statements at every `;` outside quotes and brackets. Never fails: an
/// unclosed quote or bracket keeps the rest in one statement, and its reader reports it.
#[must_use]
pub fn parse(text: &str) -> Line {
    let mut statements = Vec::new();
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    let mut begin = 0;
    for (i, c) in text.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ';' if depth == 0 => {
                push_statement(&mut statements, text, begin, i);
                begin = i + 1;
            }
            _ => {}
        }
    }
    push_statement(&mut statements, text, begin, text.len());
    Line { statements }
}

fn push_statement(out: &mut Vec<Statement>, text: &str, begin: usize, end: usize) {
    let part = text.get(begin..end).unwrap_or("");
    let trimmed = part.trim_start();
    let start = begin + (part.len() - trimmed.len());
    let trimmed = trimmed.trim_end();
    if !trimmed.is_empty() {
        out.push(Statement {
            text: trimmed.to_owned(),
            start,
        });
    }
}

/// Classifies a statement in the order of the design: a built-in, a registered command id, a
/// settings key alone, then a snippet; a first word in the command-id form that names nothing
/// is an error, never a snippet.
///
/// # Errors
/// `ATL-CMD-0015` for an unknown id (the closest id as the fix), `ATL-CMD-0016` for a built-in
/// with the wrong words or a settings key followed by words, `ATL-CMD-0017` for words that
/// cannot be read.
pub fn classify<I: AsRef<str>, K: AsRef<str>>(
    statement: &Statement,
    ids: &[I],
    keys: &[K],
) -> Result<Class> {
    let first = statement.first_word();
    if let Some(builtin) = Builtin::from_name(first) {
        let words = statement.words()?;
        builtin.check(&words)?;
        return Ok(Class::Builtin(builtin, words));
    }
    if ids.iter().any(|id| id.as_ref() == first) {
        return Ok(Class::Command(first.to_owned(), statement.words()?));
    }
    if keys.iter().any(|key| key.as_ref() == first) {
        if statement.text.len() == first.len() {
            return Ok(Class::Setting(first.to_owned()));
        }
        return Err(bad(
            first,
            "key",
            "a settings key alone reads it; `set` changes it",
        ));
    }
    if is_command_id(first) {
        return Err(unknown_id(statement, first, ids));
    }
    Ok(Class::Snippet(statement.text.clone()))
}

/// Whether a word has the form of a command id: dotted lowercase words such as `scene.save`.
fn is_command_id(word: &str) -> bool {
    word.len() <= MAX_ID
        && word.contains('.')
        && word.split('.').all(|part| {
            part.starts_with(|c: char| c.is_ascii_lowercase())
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

fn unknown_id<I: AsRef<str>>(statement: &Statement, word: &str, ids: &[I]) -> AtlasError {
    let span = Span::new(SPAN_FILE, statement.start, statement.start + word.len());
    let mut diagnostic = Diagnostic::new(&UNKNOWN_LINE_ID, &[("id", word.to_owned())])
        .at(Location::new(file!(), line!(), column!()))
        .with_span(span.clone());
    if let Some(close) = closest(word, ids.iter().map(AsRef::as_ref)) {
        let fix =
            Fix::new(&format!("Use `{close}`"), atlas_core::Applicability::Maybe).edit(span, close);
        diagnostic = diagnostic.with_fix(fix);
    }
    AtlasError::coded(diagnostic)
}

/// The id with the fewest edits from `word`, if it is within a third of the word; ties go to
/// the first id in text order.
fn closest<'a>(word: &str, ids: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let limit = (word.len() / 3).max(1);
    ids.filter(|id| id.len() <= MAX_ID)
        .map(|id| (distance(word, id), id))
        .filter(|(d, _)| *d <= limit)
        .min()
        .map(|(_, id)| id)
}

/// The edit distance between two short texts, byte by byte.
pub(crate) fn distance(a: &str, b: &str) -> usize {
    let b = b.as_bytes();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.bytes().enumerate() {
        let mut row = Vec::with_capacity(b.len() + 1);
        row.push(i + 1);
        for (j, cb) in b.iter().enumerate() {
            let replace = previous[j] + usize::from(ca != *cb);
            let remove = previous[j + 1] + 1;
            let insert = row[j] + 1;
            row.push(replace.min(remove).min(insert));
        }
        previous = row;
    }
    previous[b.len()]
}

/// Maps the words of a command onto its argument schema: positional words fill the fields
/// not named, in declared order; `name=value` names a field; a lone `{...}` word is the whole
/// arguments. A value takes the type of its field; a bare `null` leaves an optional field
/// empty. The result is in declared field order.
///
/// # Errors
/// `ATL-CMD-0016` naming the field (or the extra word) and the expected type.
pub fn args_for(spec: &CommandSpec, words: &[Word]) -> Result<Value> {
    let id = spec.id.as_str();
    match (&spec.args, words) {
        (
            Schema::Object(fields),
            [Word {
                name: None,
                value: Atom::Object(entries),
            }],
        ) => assemble(id, fields, entries_ref(entries), Vec::new(), ""),
        (Schema::Object(fields), _) => {
            let named = words
                .iter()
                .filter_map(|w| w.name.as_deref().map(|n| (n, &w.value)))
                .collect();
            let positional = words
                .iter()
                .filter(|w| w.name.is_none())
                .map(|w| &w.value)
                .collect();
            assemble(id, fields, named, positional, "")
        }
        (schema, [Word { name: None, value }]) => convert(id, schema, value, "arguments"),
        (schema, []) => Err(bad(
            id,
            "arguments",
            &format!("missing; expected {}", noun(schema)),
        )),
        (
            _,
            [Word {
                name: Some(name), ..
            }, ..],
        ) => Err(bad(
            id,
            name,
            "the arguments are one value, not named fields",
        )),
        (_, [_, extra, ..]) => Err(bad(
            id,
            &word_label(1),
            &format!("one word too many: {}", show(&extra.value)),
        )),
    }
}

fn entries_ref(entries: &[(String, Atom)]) -> Vec<(&str, &Atom)> {
    entries.iter().map(|(k, v)| (k.as_str(), v)).collect()
}

/// Builds an object from named and positional values, checking unknown, repeated and missing
/// fields; `path` is where the object sits (empty at the top).
fn assemble(
    id: &str,
    fields: &[Field],
    named: Vec<(&str, &Atom)>,
    positional: Vec<&Atom>,
    path: &str,
) -> Result<Value> {
    let mut out: Vec<Option<Value>> = vec![None; fields.len()];
    for (name, atom) in named {
        let at = join(path, name);
        let Some(i) = fields.iter().position(|f| f.name == name) else {
            return Err(bad(id, &at, &no_such(fields)));
        };
        if out[i].is_some() {
            return Err(bad(id, &at, "given twice"));
        }
        out[i] = Some(convert_field(id, &fields[i], atom, &at)?);
    }
    let free: Vec<usize> = (0..fields.len()).filter(|&i| out[i].is_none()).collect();
    for (n, atom) in positional.into_iter().enumerate() {
        let Some(&i) = free.get(n) else {
            let reason = format!("one word too many: {}", show(atom));
            return Err(bad(id, &word_label(n), &reason));
        };
        let field = &fields[i];
        out[i] = Some(convert_field(id, field, atom, &join(path, &field.name))?);
    }
    let mut result = Vec::new();
    for (field, value) in fields.iter().zip(out) {
        match value {
            Some(value) => result.push((field.name.clone(), value)),
            None if field.required => {
                let reason = format!("missing; expected {}", noun(&field.schema));
                return Err(bad(id, &join(path, &field.name), &reason));
            }
            None => {}
        }
    }
    Ok(Value::Struct(result))
}

fn convert_field(id: &str, field: &Field, atom: &Atom, path: &str) -> Result<Value> {
    if !field.required && is_null(atom) {
        return Ok(Value::Null);
    }
    convert(id, &field.schema, atom, path)
}

fn is_null(atom: &Atom) -> bool {
    matches!(atom, Atom::Text { text, quoted: false } if text == "null")
}

/// Gives a written value the type of its schema.
fn convert(id: &str, schema: &Schema, atom: &Atom, path: &str) -> Result<Value> {
    let typed = match (schema, atom) {
        (Schema::Any, _) => return any(id, atom, path),
        (Schema::Str, Atom::Text { text, .. }) if !is_null(atom) => Some(Value::Str(text.clone())),
        (
            Schema::Bool,
            Atom::Text {
                text,
                quoted: false,
            },
        ) => match text.as_str() {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => None,
        },
        (
            Schema::Int,
            Atom::Text {
                text,
                quoted: false,
            },
        ) => text.parse::<i64>().ok().map(Value::Int),
        (
            Schema::Float,
            Atom::Text {
                text,
                quoted: false,
            },
        ) => number(text),
        (Schema::List(item), Atom::List(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for (i, element) in items.iter().enumerate() {
                out.push(convert(id, item, element, &format!("{path}[{i}]"))?);
            }
            return Ok(Value::List(out));
        }
        (Schema::Object(fields), Atom::Object(entries)) => {
            return assemble(id, fields, entries_ref(entries), Vec::new(), path);
        }
        _ => None,
    };
    typed.ok_or_else(|| {
        let reason = format!("expected {}, found {}", noun(schema), show(atom));
        bad(id, path, &reason)
    })
}

/// A value without a schema: bare `null`, `true`, `false` and finite numbers are typed, every
/// other word is text; an object refuses a repeated name.
fn any(id: &str, atom: &Atom, path: &str) -> Result<Value> {
    Ok(match atom {
        Atom::Text { text, quoted: true } => Value::Str(text.clone()),
        Atom::Text {
            text,
            quoted: false,
        } => match text.as_str() {
            "null" => Value::Null,
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => number(text).unwrap_or_else(|| Value::Str(text.clone())),
        },
        Atom::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (i, element) in items.iter().enumerate() {
                out.push(any(id, element, &format!("{path}[{i}]"))?);
            }
            Value::List(out)
        }
        Atom::Object(entries) => {
            let mut out: Vec<(String, Value)> = Vec::with_capacity(entries.len());
            for (name, element) in entries {
                let at = join(path, name);
                if out.iter().any(|(k, _)| k == name) {
                    return Err(bad(id, &at, "given twice"));
                }
                out.push((name.clone(), any(id, element, &at)?));
            }
            Value::Struct(out)
        }
    })
}

/// A finite number: an integer when it reads as one (`i64`, else `u64`), else a float.
fn number(text: &str) -> Option<Value> {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if !digits.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    if let Ok(n) = text.parse::<i64>() {
        return Some(Value::Int(n));
    }
    if let Ok(n) = text.parse::<u64>() {
        return Some(Value::UInt(n));
    }
    text.parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
        .map(Value::Float)
}

fn noun(schema: &Schema) -> &'static str {
    match schema {
        Schema::Any => "anything",
        Schema::Bool => "true or false",
        Schema::Int => "an integer",
        Schema::Float => "a number",
        Schema::Str => "text",
        Schema::List(_) => "a list such as [a, b]",
        Schema::Object(_) => "an object such as {name: value}",
    }
}

/// A written value as an error shows it: the word in backticks (cut), or its kind.
fn show(atom: &Atom) -> String {
    match atom {
        Atom::Text { text, quoted } => {
            let cut: String = text.chars().take(SHOWN).collect();
            let more = if cut.len() < text.len() { "..." } else { "" };
            if *quoted {
                format!("`\"{cut}{more}\"`")
            } else {
                format!("`{cut}{more}`")
            }
        }
        Atom::List(_) => "a list".to_owned(),
        Atom::Object(_) => "an object".to_owned(),
    }
}

fn no_such(fields: &[Field]) -> String {
    if fields.is_empty() {
        return "no such field; the command takes no arguments".to_owned();
    }
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    format!("no such field; the fields are {}", names.join(", "))
}

fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}.{name}")
    }
}

/// The label of the n-th positional word after the first (0-based).
fn word_label(n: usize) -> String {
    format!("word {}", n + 1)
}

fn bad(id: &str, field: &str, reason: &str) -> AtlasError {
    atlas_core::err!(BAD_WORD, id = id, field = field, reason = reason)
}
