//! The font manifest: which fonts a project or the engine ships, with the licence of each and
//! the hash of its bytes, in a deterministic line-based text form.
//!
//! ```text
//! atlas-fonts 1
//! font <hash 16 hex digits> <weight> <stretch percent> <normal|italic> <licence id> <family>
//! ```

use std::fmt::Write as _;

use atlas_core::{err, AtlasError, Result};

use crate::errors::{FONT_LICENCE_MISSING, FONT_MANIFEST_DAMAGED};

const VERSION: u32 = 1; // fixed: the first version of the manifest text
const MAX_ENTRIES: usize = 4096; // fixed: bound on untrusted manifest text
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325; // fixed: FNV-1a 64-bit offset basis
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3; // fixed: FNV-1a 64-bit prime

/// The hash of font bytes recorded in a manifest (FNV-1a, 64 bits: it names the bytes, it is
/// not a security measure).
pub fn source_hash(bytes: &[u8]) -> u64 {
    let mut h = FNV_OFFSET;
    for b in bytes {
        h = (h ^ u64::from(*b)).wrapping_mul(FNV_PRIME);
    }
    h
}

/// One font of a manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestEntry {
    /// Family name.
    pub family: String,
    /// Weight, 1 to 1000 (400 regular, 700 bold).
    pub weight: u16,
    /// Stretch in percent of normal (100 normal, 75 condensed).
    pub stretch: u16,
    /// Italic or oblique.
    pub italic: bool,
    /// SPDX licence id of the font.
    pub licence: String,
    /// Hash of the font bytes, see [`source_hash`].
    pub source_hash: u64,
}

/// The fonts a set of bytes is allowed to contain.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontManifest {
    /// The entries in the order they were added.
    pub entries: Vec<ManifestEntry>,
}

fn damaged(line: usize, reason: &str) -> AtlasError {
    err!(FONT_MANIFEST_DAMAGED, line = line, reason = reason)
}

impl FontManifest {
    /// The manifest of the fonts the crate bundles: the default font with the Cargo feature
    /// `default-font` (the lead chose Noto Sans under the SIL Open Font License 1.1, 2026-11-30),
    /// none without it. The engine never ships a font it has no licence for.
    pub fn bundled() -> Self {
        #[cfg(feature = "default-font")]
        {
            Self {
                entries: vec![ManifestEntry {
                    family: crate::DEFAULT_FONT_FAMILY.to_owned(),
                    weight: 400,
                    stretch: 100,
                    italic: false,
                    licence: crate::DEFAULT_FONT_LICENCE.to_owned(),
                    source_hash: source_hash(crate::default_font()),
                }],
            }
        }
        #[cfg(not(feature = "default-font"))]
        Self::default()
    }

    /// Writes the manifest text.
    pub fn to_text(&self) -> String {
        let mut out = format!("atlas-fonts {VERSION}\n");
        for e in &self.entries {
            let style = if e.italic { "italic" } else { "normal" };
            let _ = writeln!(
                out,
                "font {:016x} {} {} {} {} {}",
                e.source_hash, e.weight, e.stretch, style, e.licence, e.family
            );
        }
        out
    }

    /// Reads the manifest text. Damaged text, an unknown version, a missing licence and too
    /// many entries are errors; nothing is half-read.
    pub fn from_text(text: &str) -> Result<Self> {
        let mut lines = text.lines().enumerate();
        let head = lines.next().map_or("", |l| l.1);
        let version = head
            .strip_prefix("atlas-fonts ")
            .and_then(|v| v.parse::<u32>().ok())
            .ok_or_else(|| damaged(1, "the first line must be `atlas-fonts <version>`"))?;
        if version != VERSION {
            return Err(damaged(1, "unknown manifest version"));
        }
        let mut entries = Vec::new();
        for (i, line) in lines {
            let n = i + 1;
            if line.trim().is_empty() {
                continue;
            }
            if entries.len() >= MAX_ENTRIES {
                return Err(damaged(n, "too many entries"));
            }
            let mut f = line.splitn(7, ' ');
            if f.next() != Some("font") {
                return Err(damaged(n, "a line must start with `font`"));
            }
            let mut field = |what: &str| f.next().ok_or_else(|| damaged(n, what));
            let hash = u64::from_str_radix(field("missing hash")?, 16)
                .map_err(|_| damaged(n, "the hash is not hexadecimal"))?;
            let weight: u16 = field("missing weight")?
                .parse()
                .map_err(|_| damaged(n, "the weight is not a number"))?;
            let stretch: u16 = field("missing stretch")?
                .parse()
                .map_err(|_| damaged(n, "the stretch is not a number"))?;
            let italic = match field("missing style")? {
                "normal" => false,
                "italic" => true,
                _ => return Err(damaged(n, "the style is `normal` or `italic`")),
            };
            let licence = field("missing licence")?.to_owned();
            let family = field("missing family")?.to_owned();
            if !(1..=1000).contains(&weight) || stretch == 0 || stretch > 1000 {
                return Err(damaged(n, "weight or stretch out of range"));
            }
            if family.chars().any(char::is_control) || family.is_empty() {
                return Err(damaged(
                    n,
                    "the family name is empty or has a control character",
                ));
            }
            entries.push(ManifestEntry {
                family,
                weight,
                stretch,
                italic,
                licence,
                source_hash: hash,
            });
        }
        Ok(Self { entries })
    }

    /// Checks that every entry names a licence.
    pub fn check_licences(&self) -> Result<()> {
        match self.entries.iter().find(|e| e.licence.trim().is_empty()) {
            Some(e) => Err(err!(FONT_LICENCE_MISSING, family = e.family)),
            None => Ok(()),
        }
    }
}
