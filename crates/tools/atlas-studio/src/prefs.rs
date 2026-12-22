//! The person's editor preferences: theme, accent and interface scale (CU-2, studio-ux-v2
//! section 7). Like the recent projects list they belong to the person, not to a project: one
//! versioned `.atl` document in the user's state folder (`//! atlas prefs 1`), read at start and
//! written at each change as edits of the text on disk, so what a person wrote there stays. A missing file is the defaults; a damaged one is the defaults
//! and a coded problem, never a stop. A field left out takes its default.

use std::path::Path;

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_reflect::Value;
use atlas_ui_style::{Accent, Theme};

use crate::errors::PREFS_DAMAGED;
use crate::session::ThemeChoice;

/// The version of the preferences document.
pub const PREFS_VERSION: u32 = 1; // fixed: the preferences schema; a change is a format upgrade
/// The file of the preferences in the user's state folder.
pub const PREFS_FILE: &str = "studio-prefs.atl"; // fixed: one file per concern in `state/`
/// The interface scale of a person who chose none, in percent.
pub const SCALE_DEFAULT: u32 = 100; // fixed: the screen's own scale
/// The smallest interface scale, in percent.
pub const SCALE_MIN: u32 = 100; // fixed: studio-ux-v2 section 7, 100 to 200 percent
/// The largest interface scale, in percent.
pub const SCALE_MAX: u32 = 200; // fixed: studio-ux-v2 section 7, 100 to 200 percent
/// What one zoom key changes the scale by, in percent.
pub const SCALE_STEP: u32 = 10; // fixed: eleven steps from 100 to 200
/// The document type of the header.
const DOC_TYPE: &str = "prefs"; // fixed: the header word of the format

/// A zoom key: View > Zoom in, out, or back to 100 percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zoom {
    /// One step larger.
    In,
    /// One step smaller.
    Out,
    /// Back to the default.
    Reset,
}

/// The person's preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
    /// The theme.
    pub theme: ThemeChoice,
    /// The accent colour.
    pub accent: Accent,
    /// The interface scale on top of the screen's, in percent ([`SCALE_MIN`] to [`SCALE_MAX`]).
    pub ui_scale: u32,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::Dark,
            accent: Accent::Blue,
            ui_scale: SCALE_DEFAULT,
        }
    }
}

fn damaged(file: &str, place: &str, reason: &str) -> AtlasError {
    err!(PREFS_DAMAGED, file = file, place = place, reason = reason)
}

fn theme_name(theme: ThemeChoice) -> &'static str {
    match theme {
        ThemeChoice::Dark => "dark",
        ThemeChoice::Light => "light",
    }
}

fn theme_of(name: &str) -> Option<ThemeChoice> {
    [ThemeChoice::Dark, ThemeChoice::Light]
        .into_iter()
        .find(|t| theme_name(*t) == name)
}

impl Prefs {
    /// Reads the document `text` (read from `file`).
    ///
    /// # Errors
    /// The parse error of the document (`ATL-FORMAT-0007` for a newer version);
    /// `ATL-STUDIO-0013` naming the place when it is not a preferences document or a field is
    /// of the wrong kind or out of range.
    pub fn parse(file: &str, text: &str) -> Result<Self> {
        let document = parse(file, text, &Limits::default())?;
        document.expect_version(file, PREFS_VERSION)?;
        if document.header.doc_type != DOC_TYPE {
            return Err(damaged(
                file,
                "header",
                "it is not a preferences document (`//! atlas prefs 1`)",
            ));
        }
        let mut prefs = Self::default();
        let value = &document.value;
        if let Some(v) = value.field("theme") {
            prefs.theme = match v {
                Value::Str(s) => theme_of(s),
                _ => None,
            }
            .ok_or_else(|| damaged(file, "theme", "it must be \"dark\" or \"light\""))?;
        }
        if let Some(v) = value.field("accent") {
            prefs.accent = match v {
                Value::Str(s) => Accent::from_name(s),
                _ => None,
            }
            .ok_or_else(|| {
                damaged(
                    file,
                    "accent",
                    "it must be \"blue\", \"violet\", \"teal\" or \"orange\"",
                )
            })?;
        }
        if let Some(v) = value.field("ui_scale") {
            let percent = match v {
                Value::UInt(n) => u32::try_from(*n).ok(),
                Value::Int(n) => u32::try_from(*n).ok(),
                _ => None,
            };
            prefs.ui_scale = percent
                .filter(|p| (SCALE_MIN..=SCALE_MAX).contains(p))
                .ok_or_else(|| {
                    damaged(
                        file,
                        "ui_scale",
                        "it must be a whole percent from 100 to 200",
                    )
                })?;
        }
        Ok(prefs)
    }

    /// The canonical text of the preferences.
    ///
    /// # Errors
    /// `ATL-FORMAT-0008` (a bug: the field names are fixed).
    pub fn to_text(&self) -> Result<String> {
        to_text(&self.document())
    }

    fn document(self) -> Document {
        let value = Value::Struct(vec![
            ("theme".into(), Value::Str(theme_name(self.theme).into())),
            ("accent".into(), Value::Str(self.accent.name().into())),
            ("ui_scale".into(), Value::UInt(u64::from(self.ui_scale))),
        ]);
        Document::new(DOC_TYPE, PREFS_VERSION, value)
    }

    /// The preferences in `file`: a missing file is the defaults with no problem; a file that
    /// cannot be read is the defaults and its coded problem (the Studio still starts).
    #[must_use]
    pub fn load(file: &Path) -> (Self, Option<AtlasError>) {
        let name = file.display().to_string();
        match std::fs::read_to_string(file) {
            Ok(text) => match Self::parse(&name, &text) {
                Ok(prefs) => (prefs, None),
                Err(e) => (Self::default(), Some(e)),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Err(e) => (
                Self::default(),
                Some(damaged(&name, "file", &e.kind().to_string())),
            ),
        }
    }

    /// Writes the preferences to `file` the way the recent list is written: as edits of the
    /// text on disk, so comments and order a person wrote stay (L-format-07).
    ///
    /// # Errors
    /// `ATL-PROJECT-0005` naming the file when it cannot be written.
    pub fn save(&self, file: &Path) -> Result<()> {
        let reads = |t: &str| Self::parse(&file.display().to_string(), t).is_ok();
        crate::start::recent::write_over(file, &self.document(), reads)
    }

    /// Applies a zoom key; `true` when the scale changed (it stays from [`SCALE_MIN`] to
    /// [`SCALE_MAX`]).
    pub fn zoom(&mut self, zoom: Zoom) -> bool {
        let before = self.ui_scale;
        self.ui_scale = match zoom {
            Zoom::In => before.saturating_add(SCALE_STEP).min(SCALE_MAX),
            Zoom::Out => before.saturating_sub(SCALE_STEP).max(SCALE_MIN),
            Zoom::Reset => SCALE_DEFAULT,
        };
        self.ui_scale != before
    }

    /// The interface scale as a factor of the screen's (1.0 to 2.0).
    #[must_use]
    pub fn factor(&self) -> f64 {
        f64::from(self.ui_scale) / 100.0
    }

    /// The theme these preferences show: the chosen theme in the chosen accent.
    #[must_use]
    pub fn look(&self) -> Theme {
        self.theme.theme().with_accent(self.accent)
    }
}
