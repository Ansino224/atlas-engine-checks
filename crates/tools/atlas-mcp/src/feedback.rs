//! `feedback.write`: the agent's opinion of the engine, kept in the project (skill design
//! atlas-agent-skill section 4b, L-mcp-07). Each note is one versioned `.atl` file under
//! `.atlas/feedback/`, named by a stable id (a hash of its content), with the UTC time, the
//! actor, a kind, a one-line title, a Markdown body and `sent = false`. Nothing here sends it:
//! `atlas feedback push` (atlas-cli) sends unsent notes as GitHub issues when the project allows
//! it, then sets `sent = true` and the optional `issue` number (L-mcp-12).
//!
//! ```text
//! //! atlas feedback 1
//! { id: "f-0123456789abcdef", time: "2026-11-29T10:00:00Z", actor: "agent:mcp-claude",
//!   kind: "bug", title: "...", body: "...", sent: false }
//! ```
//!
//! Before it is stored, the title and body pass a redaction: key-shaped words become `[key]` and
//! absolute paths `[path]`. Project files are never read into a note; only what the agent wrote.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use atlas_command::{CommandSpec, Done, Field, Registry, Schema, Tier};
use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_project::errors::{NOT_OPEN, PROJECT_IO};
use atlas_project::ProjectHost;
use atlas_reflect::Value;

use crate::errors::BAD_FEEDBACK;

/// The version of feedback notes this build reads; a newer one is refused.
pub const FEEDBACK_VERSION: u32 = 1; // fixed: the feedback schema; a change is a format upgrade
/// The folder of the notes, relative to the project.
pub const FEEDBACK_FOLDER: &str = ".atlas/feedback"; // fixed: the notes of the project, never committed
/// The document type of a note.
const DOC_TYPE: &str = "feedback"; // fixed: the header type of a note
/// The kinds of note.
const KINDS: [&str; 4] = ["bug", "idea", "missing", "praise"]; // fixed: the kinds the design lists
/// The longest title, in bytes.
const MAX_TITLE: usize = 120; // fixed: one line in a list of notes
/// The longest body, in bytes (design: under 6 KB).
const MAX_BODY: usize = 6 * 1024; // fixed: the size the skill design allows
/// The shortest word taken for a key.
const KEY_MIN: usize = 24; // fixed: shorter than any API key or token, longer than a word

/// One note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feedback {
    /// `f-` and 16 hexadecimal digits of the hash of kind, title and body.
    pub id: String,
    /// When it was written, UTC (`2026-11-29T10:00:00Z`).
    pub time: String,
    /// Who wrote it (`agent:mcp-claude`).
    pub actor: String,
    /// `bug`, `idea`, `missing` or `praise`.
    pub kind: String,
    /// One line.
    pub title: String,
    /// Markdown.
    pub body: String,
    /// Whether `atlas feedback push` sent it; always false when written here.
    pub sent: bool,
    /// The number of the GitHub issue it was sent as; `None` until it is sent.
    pub issue: Option<u64>,
}

fn bad(field: &str, reason: &str) -> AtlasError {
    err!(BAD_FEEDBACK, field = field, reason = reason)
}

/// Seconds since the Unix epoch now (0 before it).
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The UTC time of `unix_s` as `YYYY-MM-DDThh:mm:ssZ` (the civil calendar from days).
#[must_use]
pub fn utc_text(unix_s: u64) -> String {
    let (days, rest) = (unix_s / 86_400, unix_s % 86_400);
    // Days to a civil date (proleptic Gregorian), counted from 0000-03-01.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn is_path(word: &str) -> bool {
    let b = word.as_bytes();
    let rooted = b.len() > 1 && b[0] == b'/' && b[1].is_ascii_alphanumeric();
    let drive =
        b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\');
    rooted || drive || word.starts_with("\\\\") || word.starts_with("~/")
}

fn is_key(word: &str) -> bool {
    let core = word.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    core.len() >= KEY_MIN
        && core
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && core.bytes().any(|b| b.is_ascii_digit())
        && core.bytes().any(|b| b.is_ascii_alphabetic())
}

/// `text` with key-shaped words replaced by `[key]` and absolute paths by `[path]`, and the
/// number of words replaced. Whitespace is kept as it is.
#[must_use]
pub fn redact(text: &str) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut count = 0;
    for piece in text.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end_matches(char::is_whitespace);
        let space = &piece[word.len()..];
        let shown = if is_path(word) {
            "[path]"
        } else if is_key(word) {
            "[key]"
        } else {
            word
        };
        count += usize::from(shown != word);
        out.push_str(shown);
        out.push_str(space);
    }
    (out, count)
}

fn text_field<'a>(value: &'a Value, name: &str) -> Result<&'a str> {
    match value.field(name) {
        Some(Value::Str(s)) => Ok(s),
        _ => Err(bad(name, "it must be text")),
    }
}

/// The note in the text `text` (read from `file`).
///
/// # Errors
/// The parse error (`ATL-FORMAT-0007` for a newer note); `ATL-MCP-0012` naming the field for
/// another document type or a missing or mistyped field.
pub fn feedback_of(file: &str, text: &str) -> Result<Feedback> {
    let document = parse(file, text, &Limits::default())?;
    document.expect_version(file, FEEDBACK_VERSION)?;
    if document.header.doc_type != DOC_TYPE {
        return Err(bad("(header)", "the document type must be feedback"));
    }
    let v = &document.value;
    let Some(Value::Bool(sent)) = v.field("sent") else {
        return Err(bad("sent", "it must be true or false"));
    };
    // Optional (added 2026-11-30 without a version change): the issue a sent note became.
    let issue = match v.field("issue") {
        None => None,
        Some(Value::UInt(n)) => Some(*n),
        Some(_) => return Err(bad("issue", "it must be a whole number")),
    };
    Ok(Feedback {
        id: text_field(v, "id")?.to_owned(),
        time: text_field(v, "time")?.to_owned(),
        actor: text_field(v, "actor")?.to_owned(),
        kind: text_field(v, "kind")?.to_owned(),
        title: text_field(v, "title")?.to_owned(),
        body: text_field(v, "body")?.to_owned(),
        sent: *sent,
        issue,
    })
}

/// The canonical text of a note.
///
/// # Errors
/// The error of the writer (never for a note in practice).
pub fn feedback_text(note: &Feedback) -> Result<String> {
    let s = |text: &str| Value::Str(text.to_owned());
    let mut fields = vec![
        ("id".to_owned(), s(&note.id)),
        ("time".to_owned(), s(&note.time)),
        ("actor".to_owned(), s(&note.actor)),
        ("kind".to_owned(), s(&note.kind)),
        ("title".to_owned(), s(&note.title)),
        ("body".to_owned(), s(&note.body)),
        ("sent".to_owned(), Value::Bool(note.sent)),
    ];
    if let Some(issue) = note.issue {
        fields.push(("issue".to_owned(), Value::UInt(issue)));
    }
    let value = Value::Struct(fields);
    to_text(&Document::new(DOC_TYPE, FEEDBACK_VERSION, value))
}

/// Checks the arguments and builds the note written at `unix_s`; the second value is the number
/// of redacted words.
fn note_of(args: &Value, unix_s: u64) -> Result<(Feedback, usize)> {
    let kind = text_field(args, "kind")?;
    if !KINDS.contains(&kind) {
        return Err(bad("kind", "use bug, idea, missing or praise"));
    }
    let title = text_field(args, "title")?;
    if title.trim().is_empty() || title.len() > MAX_TITLE || title.contains(['\n', '\r']) {
        return Err(bad("title", "give one line of 1 to 120 characters"));
    }
    let body = text_field(args, "body")?;
    if body.len() > MAX_BODY {
        return Err(bad("body", "keep the body under 6 KB"));
    }
    let actor = match args.field("actor") {
        Some(Value::Str(actor)) => actor.as_str(),
        _ => "unknown",
    };
    let (title, hidden_title) = redact(title);
    let (body, hidden_body) = redact(body);
    let hash = atlas_math::fnv1a64(format!("{kind}\n{title}\n{body}").as_bytes());
    let note = Feedback {
        id: format!("f-{hash:016x}"),
        time: utc_text(unix_s),
        actor: actor.to_owned(),
        kind: kind.to_owned(),
        title,
        body,
        sent: false,
        issue: None,
    };
    Ok((note, hidden_title + hidden_body))
}

fn io(path: &Path, action: &str, error: &std::io::Error) -> AtlasError {
    err!(
        PROJECT_IO,
        action = action,
        path = path.display(),
        reason = error
    )
}

/// Writes the note of `args` under the open project; an existing note with the same id is kept.
fn write_note(host: &ProjectHost, args: &Value, unix_s: u64) -> Result<Value> {
    let session = host.session.as_ref().ok_or_else(|| err!(NOT_OPEN))?;
    let (note, redacted) = note_of(args, unix_s)?;
    let rel = format!("{FEEDBACK_FOLDER}/{}.atl", note.id);
    let path = session.root().join(&rel);
    let duplicate = path.is_file();
    if !duplicate {
        let folder = session.root().join(FEEDBACK_FOLDER);
        std::fs::create_dir_all(&folder).map_err(|e| io(&folder, "create", &e))?;
        std::fs::write(&path, feedback_text(&note)?).map_err(|e| io(&path, "write", &e))?;
    }
    Ok(Value::Struct(vec![
        ("id".to_owned(), Value::Str(note.id)),
        ("path".to_owned(), Value::Str(rel)),
        ("duplicate".to_owned(), Value::Bool(duplicate)),
        (
            "redacted".to_owned(),
            Value::Int(i64::try_from(redacted).unwrap_or(i64::MAX)),
        ),
    ]))
}

/// Registers `feedback.write` (edit tier, remote): the MCP server sets `actor` to the caller.
///
/// # Errors
/// A registry error (`ATL-CMD-0002` if it is registered already).
pub(crate) fn register(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let example = Value::Struct(vec![
        ("kind".to_owned(), Value::Str("idea".to_owned())),
        (
            "title".to_owned(),
            Value::Str("A command to list prefabs".to_owned()),
        ),
        (
            "body".to_owned(),
            Value::Str("I listed the folder by hand.".to_owned()),
        ),
    ]);
    let spec = CommandSpec::new(
        "feedback.write",
        "Store your opinion of the engine in the project (bug, idea, missing or praise); sent as a GitHub issue unless the project turns feedback.upload off",
        Tier::Edit,
        Schema::Object(vec![
            Field::required("kind", Schema::Str),
            Field::required("title", Schema::Str),
            Field::required("body", Schema::Str),
            Field::optional("actor", Schema::Str),
        ]),
        Schema::Object(vec![
            Field::required("id", Schema::Str),
            Field::required("path", Schema::Str),
            Field::required("duplicate", Schema::Bool),
            Field::required("redacted", Schema::Int),
        ]),
        example,
    )
    .title("cmd.feedback.write")
    .category("feedback")
    .remote();
    registry.register(spec, |host, args| {
        write_note(host, args, now()).map(Done::new)
    })
}
