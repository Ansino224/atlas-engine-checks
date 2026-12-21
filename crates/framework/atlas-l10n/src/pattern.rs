//! Message patterns: literal text with `{name}` placeholders, parsed once when a table loads.

use atlas_core::{err, Result};

use crate::errors::{BAD_PLACEHOLDER, MISSING_ARGUMENT};

/// A parsed message text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    source: String,
    segments: Vec<Segment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Segment {
    Text(String),
    Argument(String),
}

impl Pattern {
    /// Parses a message text. `{{` and `}}` are literal braces; `{name}` is a placeholder.
    pub fn parse(text: &str) -> Result<Self> {
        let mut segments = Vec::new();
        let mut literal = String::new();
        let mut chars = text.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            match c {
                '{' if chars.peek().is_some_and(|&(_, next)| next == '{') => {
                    chars.next();
                    literal.push('{');
                }
                '}' if chars.peek().is_some_and(|&(_, next)| next == '}') => {
                    chars.next();
                    literal.push('}');
                }
                '{' => {
                    let mut name = String::new();
                    let mut closed = false;
                    for (_, next) in chars.by_ref() {
                        if next == '}' {
                            closed = true;
                            break;
                        }
                        name.push(next);
                    }
                    if !closed {
                        return Err(bad(text, at, "a `{` with no `}` after it"));
                    }
                    if !is_name(&name) {
                        return Err(bad(
                            text,
                            at,
                            "a placeholder name is letters, digits and underscores, starting with a letter or underscore",
                        ));
                    }
                    if !literal.is_empty() {
                        segments.push(Segment::Text(std::mem::take(&mut literal)));
                    }
                    segments.push(Segment::Argument(name));
                }
                '}' => return Err(bad(text, at, "a `}` with no `{` before it")),
                other => literal.push(other),
            }
        }
        if !literal.is_empty() {
            segments.push(Segment::Text(literal));
        }
        Ok(Self {
            source: text.to_owned(),
            segments,
        })
    }

    /// The text as written in the source.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The names of the placeholders, in the order they appear in the text.
    #[must_use]
    pub fn argument_names(&self) -> Vec<String> {
        self.segments
            .iter()
            .filter_map(|segment| match segment {
                Segment::Argument(name) => Some(name.clone()),
                Segment::Text(_) => None,
            })
            .collect()
    }

    /// The same message rendered in the pseudo-locale: letters accented and the text lengthened,
    /// placeholders kept (see [`crate::pseudo`]).
    ///
    /// # Errors
    /// `ATL-L10N-0006` if the pseudo text does not parse again (not reached for a parsed pattern).
    pub fn pseudo(&self) -> Result<Self> {
        Self::parse(&crate::pseudo::pseudo_source(&self.source))
    }

    /// The text with the named arguments put in. Argument values are copied as they are and never
    /// scanned, so braces in a value cannot change another placeholder. The first argument with a
    /// name is the one used.
    pub fn format(&self, key: &str, args: &[(&str, &str)]) -> Result<String> {
        let mut out = String::with_capacity(self.source.len());
        for segment in &self.segments {
            match segment {
                Segment::Text(text) => out.push_str(text),
                Segment::Argument(name) => {
                    let value = args
                        .iter()
                        .find(|(given, _)| *given == name.as_str())
                        .map(|(_, value)| *value)
                        .ok_or_else(|| err!(MISSING_ARGUMENT, key = key, name = name))?;
                    out.push_str(value);
                }
            }
        }
        Ok(out)
    }
}

fn bad(text: &str, at: usize, reason: &str) -> atlas_core::AtlasError {
    err!(
        BAD_PLACEHOLDER,
        text = text,
        reason = format!("{reason} (byte {at})")
    )
}

pub(crate) fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {
            chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
        _ => false,
    }
}
