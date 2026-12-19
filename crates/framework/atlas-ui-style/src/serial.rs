//! Themes as `.atl` documents of type `theme`, read strictly.
//!
//! ```text
//! //! atlas theme 1
//! {
//!   name: "Midnight",
//!   base: "dark",
//!   colors: {
//!     accent: "#e8a33d",
//!     bg_app: "#101418",
//!   },
//! }
//! ```
//!
//! `base` names the built-in theme whose colours fill every role the document leaves out, so a
//! theme can be a few lines. Everything else is refused with a coded `AtlasError` (the `UIS` registry in [`crate::errors`]): an unknown field,
//! an unknown colour token, a colour that is not `#rrggbb` (or `#rrggbbaa` for `scrim`), a
//! translucent colour on any other role, a wrong document type or version. The writer always
//! emits every role in declaration order, so the text of a theme is canonical.

use atlas_core::{err, AtlasError};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_reflect::Value;

use crate::color::Rgba;
use crate::errors::{
    BAD_NAME, INVALID_COLOUR, MISSING_FIELD, NOT_A_STRUCT, UNKNOWN_BASE, UNKNOWN_FIELD,
    UNKNOWN_TOKEN, UNSUPPORTED_VERSION, WRONG_DOCUMENT_TYPE, WRONG_FIELD_TYPE,
};
use crate::theme::{ColorRole, Theme, ThemeKind};

/// A theme with the name it was saved under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedTheme {
    /// Display name, 1 to 64 characters without control characters.
    pub name: String,
    /// The colours.
    pub theme: Theme,
}

/// The document type of theme files.
pub const DOC_TYPE: &str = "theme";

/// The version of the theme document schema.
// fixed: the schema version written to and required from theme documents
pub const VERSION: u32 = 1;

/// Longest theme name in characters.
// fixed: keeps names usable in menus and in the document header line
pub const MAX_NAME: usize = 64;

fn limits() -> Limits {
    // fixed: a theme is a few dozen short lines; these bounds are far above that and far below
    // anything that costs memory
    Limits {
        max_bytes: 64 << 10,
        max_depth: 4,
        max_items: 256,
        max_string: 256,
        max_number: 16,
        max_name: 64,
    }
}

fn check_name(name: &str) -> Result<(), AtlasError> {
    let length = name.chars().count();
    if length == 0 || length > MAX_NAME || name.chars().any(char::is_control) {
        return Err(err!(
            BAD_NAME,
            name = name.escape_debug().to_string(),
            max = MAX_NAME
        ));
    }
    Ok(())
}

/// The canonical text of a theme.
///
/// # Errors
/// `ATL-UIS-0008` (`BAD_NAME`) when the name cannot be stored, or the error of the document writer
/// (`ATL-FORMAT-*`), passed through unchanged.
pub fn theme_to_text(named: &NamedTheme) -> Result<String, AtlasError> {
    check_name(&named.name)?;
    let colors = ColorRole::ALL
        .iter()
        .map(|role| {
            (
                role.name().to_string(),
                Value::Str(named.theme.color(*role).to_string()),
            )
        })
        .collect();
    let value = Value::Struct(vec![
        ("name".to_string(), Value::Str(named.name.clone())),
        (
            "base".to_string(),
            Value::Str(named.theme.kind.name().to_string()),
        ),
        ("colors".to_string(), Value::Struct(colors)),
    ]);
    to_text(&Document::new(DOC_TYPE, VERSION, value))
}

fn colour(token: &str, value: &Value, role: ColorRole) -> Result<Rgba, AtlasError> {
    let invalid = |text: &str| {
        err!(
            INVALID_COLOUR,
            token = token,
            text = text.escape_debug().to_string()
        )
    };
    let Value::Str(text) = value else {
        return Err(invalid(""));
    };
    let parsed = Rgba::parse_hex(text).ok_or_else(|| invalid(text))?;
    if parsed.a != 255 && role != ColorRole::Scrim {
        return Err(invalid(text));
    }
    Ok(parsed)
}

fn string<'a>(field: &'static str, value: &'a Value) -> Result<&'a str, AtlasError> {
    match value {
        Value::Str(s) => Ok(s),
        _ => Err(err!(WRONG_FIELD_TYPE, name = field)),
    }
}

/// Reads a theme document. `file` names the document in error messages.
///
/// # Errors
/// The first problem found, as a coded error: `ATL-UIS-0001` to `ATL-UIS-0010` (see
/// [`crate::errors`]) for the content of a theme, or the error of the document reader
/// (`ATL-FORMAT-*`) passed through unchanged when the text is not a valid document.
pub fn theme_from_text(file: &str, text: &str) -> Result<NamedTheme, AtlasError> {
    let document = parse(file, text, &limits())?;
    if document.header.doc_type != DOC_TYPE {
        return Err(err!(WRONG_DOCUMENT_TYPE, found = document.header.doc_type));
    }
    if document.header.version != VERSION {
        return Err(err!(
            UNSUPPORTED_VERSION,
            found = document.header.version,
            expected = VERSION
        ));
    }
    let Value::Struct(fields) = &document.value else {
        return Err(err!(NOT_A_STRUCT));
    };
    let (mut name, mut base, mut colors) = (None, None, None);
    for (key, value) in fields {
        match key.as_str() {
            "name" => name = Some(string("name", value)?),
            "base" => base = Some(string("base", value)?),
            "colors" => match value {
                Value::Struct(entries) => colors = Some(entries),
                _ => return Err(err!(WRONG_FIELD_TYPE, name = "colors")),
            },
            other => return Err(err!(UNKNOWN_FIELD, name = other)),
        }
    }
    let name = name.ok_or(err!(MISSING_FIELD, name = "name"))?;
    check_name(name)?;
    let base = base.ok_or(err!(MISSING_FIELD, name = "base"))?;
    let kind = ThemeKind::from_name(base).ok_or_else(|| err!(UNKNOWN_BASE, name = base))?;
    let mut theme = Theme::builtin(kind);
    for (token, value) in colors.map_or(&[][..], Vec::as_slice) {
        let role = ColorRole::from_name(token).ok_or_else(|| err!(UNKNOWN_TOKEN, name = token))?;
        theme = theme.with(role, colour(token, value, role)?);
    }
    Ok(NamedTheme {
        name: name.to_string(),
        theme,
    })
}
