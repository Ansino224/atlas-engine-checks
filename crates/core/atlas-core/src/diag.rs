//! Stable error codes and structured diagnostics.

use std::collections::HashSet; // api-style: allow(hash) membership test only, never iterated
use std::fmt;

use crate::envelope::{Fix, Label, Span};
use crate::{AtlasError, Result};

/// Severity of a diagnostic, and the level of a log line, from the quietest to the worst.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Step-by-step detail, off unless asked for.
    Trace,
    /// Detail for whoever debugs a system.
    Debug,
    /// Informational.
    Info,
    /// Warning: something is wrong but execution can continue.
    Warning,
    /// Error: an operation failed.
    Error,
    /// Fatal: the process cannot continue.
    Fatal,
}

impl Severity {
    /// Every level, quietest first.
    pub const ALL: [Self; 6] = [
        Self::Trace,
        Self::Debug,
        Self::Info,
        Self::Warning,
        Self::Error,
        Self::Fatal,
    ];

    /// The level a [`Severity::name`] names, or `None`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.name() == name)
    }

    /// The level a filter compares: `fatal` is filtered as `error`.
    #[must_use]
    pub fn filtered(self) -> Self {
        self.min(Self::Error)
    }
}

/// Kind of error, according to who is responsible for fixing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Broken internal invariant: a bug in Atlas.
    Bug,
    /// Incorrect use of an API or configuration.
    Usage,
    /// Problem in resources, scenes, data, shaders or scripts.
    Content,
    /// Environment problem: GPU, disk, network, permissions, platform.
    Environment,
    /// Failure of an external dependency or service.
    External,
}

/// Stable code `ATL-<DOMAIN>-<NNNN>`. Never reused.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ErrorCode {
    domain: [u8; 8],
    len: u8,
    number: u16,
}

impl ErrorCode {
    /// Creates a code. In a `const` an invalid value is a compile error.
    ///
    /// # Panics
    /// If the domain is empty, has more than 8 characters or contains anything other than
    /// uppercase letters or digits, or if the number exceeds 9999.
    #[must_use]
    pub const fn new(domain: &str, number: u16) -> Self {
        let bytes = domain.as_bytes();
        assert!(
            !bytes.is_empty() && bytes.len() <= 8,
            "error domain must have 1 to 8 characters"
        );
        assert!(number <= 9999, "error number must be at most 9999");
        let mut buf = [0_u8; 8];
        let mut i = 0;
        while i < bytes.len() {
            assert!(
                bytes[i].is_ascii_uppercase() || bytes[i].is_ascii_digit(),
                "error domain must be uppercase ASCII letters or digits"
            );
            buf[i] = bytes[i];
            i += 1;
        }
        Self {
            domain: buf,
            len: bytes.len() as u8,
            number,
        }
    }

    /// Returns the domain of the code (`CORE`, `ASSET`, ...).
    #[must_use]
    pub fn domain(&self) -> &str {
        std::str::from_utf8(&self.domain[..usize::from(self.len)]).unwrap_or("")
    }

    /// Returns the number within the domain.
    #[must_use]
    pub fn number(&self) -> u16 {
        self.number
    }

    /// The log category of the code: its domain in lower case (`ATL-PHYS-0012` is `phys`).
    #[must_use]
    pub fn category(&self) -> String {
        self.domain().to_ascii_lowercase()
    }

    /// Parses a code written as `ATL-CORE-0001`.
    ///
    /// # Errors
    /// `InvalidArgument` if the text does not have that form.
    pub fn parse(text: &str) -> Result<Self> {
        let bad = || {
            AtlasError::InvalidArgument(format!("`{text}` is not an error code (ATL-DOMAIN-0000)"))
        };
        let mut parts = text.split('-');
        let (Some("ATL"), Some(domain), Some(number), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(bad());
        };
        let valid_domain = !domain.is_empty()
            && domain.len() <= 8
            && domain
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
        let valid_number =
            !number.is_empty() && number.len() <= 4 && number.bytes().all(|b| b.is_ascii_digit());
        if !valid_domain || !valid_number {
            return Err(bad());
        }
        let number = number.parse().map_err(|_| bad())?;
        Ok(Self::new(domain, number))
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ATL-{}-{:04}", self.domain(), self.number)
    }
}

impl fmt::Debug for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Error registry entry: what is known about a code before it occurs.
#[derive(Clone, Copy, Debug)]
pub struct ErrorInfo {
    /// Stable code.
    pub code: ErrorCode,
    /// Who is responsible for fixing it.
    pub kind: Kind,
    /// Default severity.
    pub severity: Severity,
    /// Message template with named `{arguments}`.
    pub message: &'static str,
    /// Hint for resolving it (empty if none).
    pub hint: &'static str,
}

/// Defines the error registry constants of a crate and the list that gathers them.
///
/// ```
/// use atlas_core::define_errors;
///
/// define_errors! {
///     REGISTRY;
///     NOT_READY = "DEMO", 1, Usage, Error, "`{what}` is not ready", "Wait for it.";
/// }
/// assert_eq!(NOT_READY.code.to_string(), "ATL-DEMO-0001");
/// assert_eq!(REGISTRY.len(), 1);
/// ```
#[macro_export]
macro_rules! define_errors {
    ($registry:ident; $($name:ident = $domain:literal, $number:literal, $kind:ident, $severity:ident, $message:literal, $hint:literal;)+) => {
        $(
            #[doc = $message]
            pub const $name: $crate::ErrorInfo = $crate::ErrorInfo {
                code: $crate::ErrorCode::new($domain, $number),
                kind: $crate::Kind::$kind,
                severity: $crate::Severity::$severity,
                message: $message,
                hint: $hint,
            };
        )+
        /// All errors in this registry.
        pub const $registry: &[$crate::ErrorInfo] = &[$($name),+];
    };
}

/// Checks a registry: unique codes and well-formed templates.
///
/// # Errors
/// A text describing the first problem found.
pub fn validate_registry(registry: &[ErrorInfo]) -> std::result::Result<(), String> {
    let mut seen = HashSet::new();
    for info in registry {
        if !seen.insert(info.code) {
            return Err(format!("{} is defined twice", info.code));
        }
        if info.message.is_empty() {
            return Err(format!("{} has an empty message", info.code));
        }
        check_template(info.message).map_err(|e| format!("{}: {e}", info.code))?;
    }
    Ok(())
}

fn check_template(template: &str) -> std::result::Result<(), String> {
    let mut chars = template.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                let name: String = chars.by_ref().take_while(|&c| c != '}').collect();
                let valid = !name.is_empty()
                    && name
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
                    && name
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
                if !valid || !template.contains(&format!("{{{name}}}")) {
                    return Err(format!("malformed placeholder `{{{name}`"));
                }
            }
            '}' => return Err("unmatched `}`".to_string()),
            _ => {}
        }
    }
    Ok(())
}

/// Origin of a diagnostic (a project file or an engine source line).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    /// File.
    pub file: String,
    /// Line (1-based).
    pub line: u32,
    /// Column (1-based).
    pub column: u32,
}

impl Location {
    /// Creates a location.
    #[must_use]
    pub fn new(file: &str, line: u32, column: u32) -> Self {
        Self {
            file: file.to_owned(),
            line,
            column,
        }
    }
}

/// An error or warning with everything needed to display it, search for it and act on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    /// Stable code.
    pub code: ErrorCode,
    /// Severity.
    pub severity: Severity,
    /// Kind of error.
    pub kind: Kind,
    /// Fully composed message.
    pub message: String,
    /// Named arguments used in the message.
    pub args: Vec<(String, String)>,
    /// Where it happened.
    pub location: Option<Location>,
    /// What it refers to (entity, resource, system, property).
    pub subject: Option<String>,
    /// Causes, from the closest to the deepest.
    pub causes: Vec<String>,
    /// Hints for resolving it.
    pub hints: Vec<String>,
    /// Context: tick, thread, system, seed, ...
    pub context: Vec<(String, String)>,
    /// Primary byte span in a text, when the problem is in one.
    pub span: Option<Span>,
    /// Secondary labelled spans ("declared here").
    pub labels: Vec<Label>,
    /// Extra context lines.
    pub notes: Vec<String>,
    /// Suggested changes, from safe to manual.
    pub fixes: Vec<Fix>,
    /// Tool and version that produced it.
    pub origin: Option<String>,
    /// Number of times it repeated (filled in by the hub).
    pub count: u32,
}

impl Diagnostic {
    /// Creates a diagnostic by composing the registry template with the arguments.
    /// A missing argument stays visible as `{name}`.
    #[must_use]
    pub fn new(info: &ErrorInfo, args: &[(&str, String)]) -> Self {
        let mut message = String::with_capacity(info.message.len());
        let mut rest = info.message;
        while let Some(start) = rest.find('{') {
            message.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let Some(end) = after.find('}') else {
                message.push_str(&rest[start..]);
                rest = "";
                break;
            };
            let name = &after[..end];
            if let Some((_, value)) = args.iter().find(|(k, _)| *k == name) {
                message.push_str(value);
            } else {
                message.push('{');
                message.push_str(name);
                message.push('}');
            }
            rest = &after[end + 1..];
        }
        message.push_str(rest);
        Self {
            code: info.code,
            severity: info.severity,
            kind: info.kind,
            message,
            args: args
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
            location: None,
            subject: None,
            causes: Vec::new(),
            hints: if info.hint.is_empty() {
                Vec::new()
            } else {
                vec![info.hint.to_owned()]
            },
            context: Vec::new(),
            span: None,
            labels: Vec::new(),
            notes: Vec::new(),
            fixes: Vec::new(),
            origin: None,
            count: 1,
        }
    }

    /// Sets where it happened.
    #[must_use]
    pub fn at(mut self, location: Location) -> Self {
        self.location = Some(location);
        self
    }

    /// Sets the primary byte span.
    #[must_use]
    pub fn with_span(mut self, span: Span) -> Self {
        self.span = Some(span);
        self
    }

    /// Adds a secondary labelled span.
    #[must_use]
    pub fn with_label(mut self, span: Span, text: impl Into<String>) -> Self {
        self.labels.push(Label {
            span,
            text: text.into(),
        });
        self
    }

    /// Adds a note.
    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }

    /// Adds a suggested fix.
    #[must_use]
    pub fn with_fix(mut self, fix: Fix) -> Self {
        self.fixes.push(fix);
        self
    }

    /// Sets the tool and version that produced it.
    #[must_use]
    pub fn with_origin(mut self, origin: impl Into<String>) -> Self {
        self.origin = Some(origin.into());
        self
    }

    /// Sets what it refers to.
    #[must_use]
    pub fn with_subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    /// Adds a cause.
    #[must_use]
    pub fn with_cause(mut self, cause: impl Into<String>) -> Self {
        self.causes.push(cause.into());
        self
    }

    /// Adds a hint.
    #[must_use]
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hints.push(hint.into());
        self
    }

    /// Adds a context entry.
    #[must_use]
    pub fn with_context(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.context.push((key.into(), value.into()));
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

/// Creates an [`AtlasError`] with a code and named arguments, recording the engine location.
///
/// ```
/// use atlas_core::{define_errors, err};
///
/// define_errors! {
///     REGISTRY;
///     NOT_READY = "DEMO", 1, Usage, Error, "`{what}` is not ready", "";
/// }
/// assert_eq!(err!(NOT_READY, what = "audio").to_string(), "ATL-DEMO-0001: `audio` is not ready");
/// ```
#[macro_export]
macro_rules! err {
    ($info:expr $(, $key:ident = $value:expr)* $(,)?) => {
        $crate::AtlasError::coded(
            $crate::Diagnostic::new(
                &$info,
                &[$((stringify!($key), ::std::string::ToString::to_string(&$value))),*],
            )
            .at($crate::Location::new(file!(), line!(), column!())),
        )
    };
}

/// Returns early from the function with a coded error (`return Err(err!(..))`).
#[macro_export]
macro_rules! bail {
    ($($tokens:tt)*) => {
        return ::std::result::Result::Err($crate::err!($($tokens)*))
    };
}

/// Returns early with a coded error if the condition does not hold.
#[macro_export]
macro_rules! ensure {
    ($condition:expr, $($tokens:tt)*) => {
        if !($condition) {
            $crate::bail!($($tokens)*);
        }
    };
}

/// Flags a broken internal invariant (an Atlas bug, not a user error).
///
/// In development builds it stops the process with a panic carrying the code; in
/// production it returns the [`AtlasError`] so it is isolated and logged as a `Bug`.
///
/// ```no_run
/// use atlas_core::{atlas_bug, define_errors, Result};
///
/// define_errors! {
///     REGISTRY;
///     RING_EMPTY = "DEMO", 9, Bug, Error, "The ring `{name}` is empty", "";
/// }
/// fn pop(len: usize) -> Result<()> {
///     if len == 0 {
///         return Err(atlas_bug!(RING_EMPTY, name = "events"));
///     }
///     Ok(())
/// }
/// ```
#[macro_export]
macro_rules! atlas_bug {
    ($($tokens:tt)*) => {{
        let error = $crate::err!($($tokens)*);
        if cfg!(debug_assertions) {
            panic!("atlas bug: {error}");
        }
        error
    }};
}

#[cfg(test)]
#[path = "diag_tests.rs"]
mod tests;
