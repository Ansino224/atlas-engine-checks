//! What a preset of `export.atl` says the exported executable is: the optional `identity` of
//! version 2 (EXP-D). What it leaves out the export fills from the project.

use std::fmt;

use atlas_assets::ProjectPath;
use atlas_core::{AtlasError, Result};
use atlas_reflect::Value;

use crate::export_preset::fields;

/// The longest text of an identity field.
const MAX_TEXT: usize = 128; // fixed: a line of the properties window of an executable
/// The fields of an identity.
const FIELDS: [&str; 5] = ["icon", "company", "copyright", "product", "version"]; // fixed: the v2 fields of EXP-D

/// The version of a game: one to four numbers of at most 65535, `1.2.3`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameVersion {
    text: String,
    parts: [u16; 4],
}

impl GameVersion {
    /// The version written `text`; `None` for anything but one to four numbers with dots.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = [0; 4];
        for (i, part) in text.split('.').enumerate() {
            if !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *parts.get_mut(i)? = part.parse().ok()?;
        }
        Some(Self {
            text: text.to_owned(),
            parts,
        })
    }

    /// The four numbers, 0 for those not written.
    #[must_use]
    pub fn parts(&self) -> [u16; 4] {
        self.parts
    }
}

impl fmt::Display for GameVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// The identity of an exported executable, as a preset gives it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GameIdentity {
    /// The picture of the icon: a project path.
    pub icon: Option<String>,
    /// Who publishes the game.
    pub company: Option<String>,
    /// The copyright line.
    pub copyright: Option<String>,
    /// The name of the game as a person reads it.
    pub product: Option<String>,
    /// The version of the game.
    pub version: Option<GameVersion>,
}

/// The identity `value` at `at`; `bad` makes the error of a key and a reason.
pub(crate) fn read(
    value: &Value,
    at: &str,
    bad: &dyn Fn(&str, &str) -> AtlasError,
) -> Result<GameIdentity> {
    let fields = fields(value, &FIELDS, at, bad)?;
    let get = |n: &str| fields.iter().find(|(k, _)| k == n).map(|(_, v)| v);
    let text = |n: &str| match get(n) {
        None => Ok(None),
        Some(Value::Str(text))
            if !text.is_empty()
                && text.chars().count() <= MAX_TEXT
                && !text.chars().any(char::is_control) =>
        {
            Ok(Some(text.clone()))
        }
        Some(_) => Err(bad(
            &format!("{at}.{n}"),
            "it must be a text of 1 to 128 characters",
        )),
    };
    let icon = match get("icon") {
        None => None,
        Some(Value::Str(path)) if ProjectPath::new(path).is_ok() => Some(path.clone()),
        Some(_) => {
            return Err(bad(
                &format!("{at}.icon"),
                "the icon is the project path of a picture",
            ))
        }
    };
    let version = match text("version")? {
        None => None,
        Some(version) => Some(GameVersion::parse(&version).ok_or_else(|| {
            bad(
                &format!("{at}.version"),
                "a version is one to four numbers of at most 65535, as in 1.2.3",
            )
        })?),
    };
    Ok(GameIdentity {
        icon,
        company: text("company")?,
        copyright: text("copyright")?,
        product: text("product")?,
        version,
    })
}

/// The identity as a value; `None` when it says nothing.
pub(crate) fn value(identity: &GameIdentity) -> Option<Value> {
    let version = identity.version.as_ref().map(ToString::to_string);
    let texts = [
        &identity.icon,
        &identity.company,
        &identity.copyright,
        &identity.product,
        &version,
    ];
    let fields: Vec<(String, Value)> = FIELDS
        .iter()
        .zip(texts)
        .filter_map(|(name, text)| Some(((*name).to_owned(), Value::Str(text.clone()?))))
        .collect();
    (!fields.is_empty()).then_some(Value::Struct(fields))
}
