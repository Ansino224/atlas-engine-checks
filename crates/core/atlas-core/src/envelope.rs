// fixed-constants: version of the JSON line format
//! The diagnostic envelope ([ADR 0022](../../../docs/adr/0022-structured-diagnostics.md)): byte
//! spans, labelled secondary spans, notes, machine-applicable fixes, a versioned one-line JSON
//! form for tools, and a plain-text renderer in the style of modern compilers.
//!
//! Spans are byte ranges into a text (`.atl` documents, shaders, scripts, Rust sources); line
//! and column are derived from the text when it is shown, never stored as the truth. A fix is a
//! set of text edits with an *applicability*: `Safe` may be applied automatically, `Maybe` needs a
//! preview, `Manual` is instructions only.

use std::fmt::Write as _;

use crate::colour::{paint, severity_sgr, sgr_if, show, BOLD, HINT, NOTE};
use crate::errors::{EDIT_OVERLAP, SPAN_OUT_OF_RANGE};
use crate::{err, Diagnostic, Result, Severity};

/// Version of the one-line JSON form. It changes only when a field is removed or its meaning
/// changes; adding a field does not change it.
pub const JSON_VERSION: u32 = 1;

/// A byte range of a file, and optionally the document pointer of the thing it refers to (an
/// entity path and field of an `.atl` document, so an editor can select the node).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// File (a path, or a virtual name such as `<stdin>`).
    pub file: String,
    /// First byte.
    pub start: usize,
    /// One past the last byte.
    pub end: usize,
    /// Document pointer, if the file is a structured document.
    pub pointer: Option<String>,
}

impl Span {
    /// A span of bytes `start..end` of `file`.
    #[must_use]
    pub fn new(file: &str, start: usize, end: usize) -> Self {
        Self {
            file: file.to_owned(),
            start,
            end,
            pointer: None,
        }
    }

    /// Adds the document pointer.
    #[must_use]
    pub fn with_pointer(mut self, pointer: impl Into<String>) -> Self {
        self.pointer = Some(pointer.into());
        self
    }
}

/// A secondary span with a short text ("declared here", "used here").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    /// Where.
    pub span: Span,
    /// What it says.
    pub text: String,
}

/// How much a fix can be trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Applicability {
    /// Instructions only: a person has to do it.
    Manual,
    /// Probably right, but show a preview first.
    Maybe,
    /// Always right: tools may apply it without asking.
    Safe,
}

impl Applicability {
    /// The name used in the JSON form.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Maybe => "maybe",
            Self::Safe => "safe",
        }
    }
}

/// Replace the bytes of `span` with `replacement` (an insertion has an empty span).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// What to replace.
    pub span: Span,
    /// The new text.
    pub replacement: String,
}

/// A suggested change: a title and the edits that perform it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    /// What the fix does, in a few words.
    pub title: String,
    /// How much to trust it.
    pub applicability: Applicability,
    /// The edits (may be empty for a manual fix).
    pub edits: Vec<Edit>,
}

impl Fix {
    /// A fix with no edits yet.
    #[must_use]
    pub fn new(title: &str, applicability: Applicability) -> Self {
        Self {
            title: title.to_owned(),
            applicability,
            edits: Vec::new(),
        }
    }

    /// Adds an edit.
    #[must_use]
    pub fn edit(mut self, span: Span, replacement: &str) -> Self {
        self.edits.push(Edit {
            span,
            replacement: replacement.to_owned(),
        });
        self
    }
}

/// Applies `edits` to `source`: spans are byte ranges of `source`, must lie inside it on
/// character boundaries, and must not overlap (two insertions at the same point are refused too,
/// because their order would be a guess).
///
/// # Errors
/// `ATL-CORE-0014` for a span outside the text or inside a character, `ATL-CORE-0015` for
/// overlapping edits.
pub fn apply_edits(source: &str, edits: &[&Edit]) -> Result<String> {
    let mut sorted: Vec<&&Edit> = edits.iter().collect();
    sorted.sort_by_key(|e| (e.span.start, e.span.end));
    let mut out = String::with_capacity(source.len());
    let mut at = 0;
    let mut inserted_at = None;
    for edit in sorted {
        let (start, end) = (edit.span.start, edit.span.end);
        if start > end
            || end > source.len()
            || !source.is_char_boundary(start)
            || !source.is_char_boundary(end)
        {
            return Err(err!(
                SPAN_OUT_OF_RANGE,
                file = edit.span.file,
                start = start,
                end = end,
                length = source.len()
            ));
        }
        if start < at || (start == end && inserted_at == Some(start)) {
            return Err(err!(EDIT_OVERLAP, file = edit.span.file, at = start));
        }
        inserted_at = (start == end).then_some(start);
        out.push_str(&source[at..start]);
        out.push_str(&edit.replacement);
        at = end;
    }
    out.push_str(&source[at..]);
    Ok(out)
}

/// Line (1-based) and column (1-based, in characters) of a byte offset, and the text of the
/// line (without its newline). An offset past the end maps to the last position.
#[must_use]
pub fn line_of(source: &str, offset: usize) -> (usize, usize, &str) {
    let offset = offset.min(source.len());
    let offset = (0..=offset)
        .rev()
        .find(|o| source.is_char_boundary(*o))
        .unwrap_or(0);
    let start = source[..offset].rfind('\n').map_or(0, |i| i + 1);
    let end = source[offset..]
        .find('\n')
        .map_or(source.len(), |i| offset + i);
    let line = source[..start].matches('\n').count() + 1;
    let column = source[start..offset].chars().count() + 1;
    (line, column, source[start..end].trim_end_matches('\r'))
}

fn escape(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    escape(text, &mut out);
    out
}

fn span_json(span: &Span) -> String {
    let pointer = span
        .pointer
        .as_deref()
        .map_or_else(|| "null".to_owned(), string);
    format!(
        "{{\"file\":{},\"start\":{},\"end\":{},\"pointer\":{pointer}}}",
        string(&span.file),
        span.start,
        span.end
    )
}

fn list(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(","))
}

fn pairs(items: &[(String, String)]) -> String {
    let body: Vec<String> = items
        .iter()
        .map(|(k, v)| format!("{}:{}", string(k), string(v)))
        .collect();
    format!("{{{}}}", body.join(","))
}

impl Severity {
    /// The name used in the JSON form and in rendered output.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
            Self::Fatal => "fatal",
        }
    }
}

impl Diagnostic {
    /// The command that explains this code offline.
    #[must_use]
    pub fn explain_command(&self) -> String {
        format!("atlas explain {}", self.code)
    }

    /// One line of JSON (no line break inside) with every field of the envelope, version
    /// [`JSON_VERSION`]. Keys come in a fixed order and absent values are `null`, so lines can be
    /// compared and streamed (NDJSON) by tools, Studio and AI clients.
    #[must_use]
    pub fn to_json_line(&self) -> String {
        let location = self.location.as_ref().map_or_else(
            || "null".to_owned(),
            |l| {
                format!(
                    "{{\"file\":{},\"line\":{},\"column\":{}}}",
                    string(&l.file),
                    l.line,
                    l.column
                )
            },
        );
        let optional =
            |value: &Option<String>| value.as_deref().map_or_else(|| "null".to_owned(), string);
        format!(
            "{{\"v\":{JSON_VERSION},\"code\":{},\"severity\":{},\"kind\":{},\"message\":{},\
             \"args\":{},\"location\":{location},\"span\":{},\"subject\":{},\"labels\":{},\
             \"notes\":{},\"fixes\":{},\"causes\":{},\"hints\":{},\"context\":{},\"origin\":{},\
             \"explain\":{},\"count\":{}}}",
            string(&self.code.to_string()),
            string(self.severity.name()),
            string(&format!("{:?}", self.kind).to_lowercase()),
            string(&self.message),
            pairs(&self.args),
            self.span
                .as_ref()
                .map_or_else(|| "null".to_owned(), span_json),
            optional(&self.subject),
            list(self.labels.iter().map(|l| format!(
                "{{\"span\":{},\"text\":{}}}",
                span_json(&l.span),
                string(&l.text)
            ))),
            list(self.notes.iter().map(|n| string(n))),
            list(self.fixes.iter().map(|f| format!(
                "{{\"title\":{},\"applicability\":{},\"edits\":{}}}",
                string(&f.title),
                string(f.applicability.name()),
                list(f.edits.iter().map(|e| format!(
                    "{{\"span\":{},\"replacement\":{}}}",
                    span_json(&e.span),
                    string(&e.replacement)
                )))
            ))),
            list(self.causes.iter().map(|c| string(c))),
            list(self.hints.iter().map(|h| string(h))),
            pairs(&self.context),
            optional(&self.origin),
            string(&self.explain_command()),
            self.count
        )
    }

    /// Renders the diagnostic as text: the headline, the primary span with the line of source
    /// and an underline, the labels, notes, hints and fixes. `source_of` returns the text of a
    /// file; a file it does not know is shown by name and offsets only. Plain text, no colour,
    /// so it is safe for logs and screen readers.
    #[must_use]
    pub fn render<'a>(&self, source_of: impl Fn(&str) -> Option<&'a str>) -> String {
        self.render_text(source_of, false)
    }

    /// The renderer behind [`Diagnostic::render`] and [`Diagnostic::render_styled`]; `colour`
    /// adds the SGR sequences of [`crate::colour`] and nothing else.
    pub(crate) fn render_text<'a>(
        &self,
        source_of: impl Fn(&str) -> Option<&'a str>,
        colour: bool,
    ) -> String {
        let severity = sgr_if(colour, severity_sgr(self.severity));
        let mut out = String::new();
        paint(&mut out, severity, self.severity.name());
        out.push('[');
        paint(&mut out, sgr_if(colour, BOLD), &self.code.to_string());
        let _ = writeln!(out, "]: {}", show(&self.message));
        let mut shown = false;
        if let Some(span) = &self.span {
            shown = true;
            snippet(&mut out, span, None, &source_of, true, severity);
        } else if let Some(l) = &self.location {
            let _ = writeln!(out, "  --> {}:{}:{}", show(&l.file), l.line, l.column);
        }
        for label in &self.labels {
            let text = show(&label.text);
            snippet(
                &mut out,
                &label.span,
                Some(text.as_ref()),
                &source_of,
                !shown,
                severity,
            );
            shown = true;
        }
        for note in &self.notes {
            out.push_str("   = ");
            paint(&mut out, sgr_if(colour, NOTE), "note");
            let _ = writeln!(out, ": {}", show(note));
        }
        for cause in &self.causes {
            let _ = writeln!(out, "   = caused by: {}", show(cause));
        }
        for hint in &self.hints {
            out.push_str("   = ");
            paint(&mut out, sgr_if(colour, HINT), "help");
            let _ = writeln!(out, ": {}", show(hint));
        }
        for fix in &self.fixes {
            let _ = writeln!(
                out,
                "   = fix ({}): {}",
                fix.applicability.name(),
                show(&fix.title)
            );
        }
        let _ = writeln!(out, "   = explain: {}", self.explain_command());
        out
    }
}

fn snippet<'a>(
    out: &mut String,
    span: &Span,
    label: Option<&str>,
    source_of: &impl Fn(&str) -> Option<&'a str>,
    arrow: bool,
    marker: Option<&str>,
) {
    let Some(source) = source_of(&span.file) else {
        let _ = writeln!(
            out,
            "  --> {} (bytes {}..{})",
            show(&span.file),
            span.start,
            span.end
        );
        return;
    };
    let (line, column, text) = line_of(source, span.start);
    if arrow {
        let _ = writeln!(out, "  --> {}:{line}:{column}", show(&span.file));
    }
    let width = line.to_string().len();
    let _ = writeln!(out, "{:width$} |", "");
    let _ = writeln!(out, "{line:>width$} | {}", show(text));
    // Underline to the end of the span or, if it spans lines, to the end of this line.
    let line_end = source[..span.start.min(source.len())]
        .rfind('\n')
        .map_or(0, |i| i + 1)
        + text.len();
    let stop = span.end.min(line_end).max(span.start);
    let carets = source
        .get(span.start..stop)
        .map_or(1, |s| s.chars().count())
        .max(1);
    let _ = write!(out, "{:width$} | {}", "", " ".repeat(column - 1));
    paint(out, marker, &"^".repeat(carets));
    if let Some(label) = label {
        let _ = write!(out, " {}", show(label));
    }
    out.push('\n');
}

#[cfg(test)]
#[path = "envelope_tests.rs"]
mod tests;
