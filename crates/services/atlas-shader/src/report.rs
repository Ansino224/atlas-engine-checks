//! The list of the shader variants a project has, each with the hash of what it is made from
//! (SH-5): kept in a file the project commits, it says which shaders a change alters. A change of
//! the engine or of a shader fails the check until a person accepts it.
//!
//! ```text
//! //! atlas shader_variants 1
//! 00c1a0b2c3d4e5f6 o_moss=true materials/rock.material-type.atl
//! ```

use std::collections::BTreeMap;
use std::fmt::Write as _;

use atlas_core::{AtlasError, Diagnostic, Location, Result};

use crate::errors::VARIANTS_CHANGED;
use crate::material::invalid_material;

/// Where a project keeps the list; without the file nothing is compared.
pub const VARIANTS_FILE: &str = "shaders/variants.txt"; // fixed: beside the shaders it lists
/// The version of the file.
pub const VARIANTS_VERSION: u32 = 1; // fixed: the version of the shader_variants file
/// The start of its first line, before the version.
const HEADER: &str = "//! atlas shader_variants "; // fixed: the header of the files of a project

/// The variants of a project: the type and the options of each, with the hash of its shader.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VariantList(BTreeMap<(String, String), u64>);

/// What is different between two lists: the variants by type and options.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VariantsChanged {
    /// Those whose shader is another one.
    pub changed: Vec<String>,
    /// Those the accepted list does not have.
    pub new: Vec<String>,
    /// Those only the accepted list has, which is no fault.
    pub gone: Vec<String>,
}

impl VariantList {
    /// Adds the variant `options` ([`crate::MaterialType::describe_options`]) of the type in the
    /// file `ty`, whose shader has the hash `hash`.
    pub fn add(&mut self, ty: &str, options: &str, hash: u64) {
        self.0.insert((ty.to_owned(), options.to_owned()), hash);
    }

    /// How many variants there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The file: a line per variant, by type and options.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = format!("{HEADER}{VARIANTS_VERSION}\n");
        for ((ty, options), hash) in &self.0 {
            let _ = writeln!(out, "{hash:016x} {options} {ty}");
        }
        out
    }

    /// Reads what [`VariantList::text`] wrote, with the line ends of any system.
    ///
    /// # Errors
    /// `ATL-MATERIAL-0001` with `file` and the line that is not one of the file.
    pub fn read(file: &str, text: &str) -> Result<Self> {
        let refuse = |line: usize, reason: &str| {
            let place = format!("line {}", line + 1);
            Err(invalid_material(file, &place, reason))
        };
        let mut lines = text.lines().enumerate();
        let version = lines.next().and_then(|(_, l)| l.strip_prefix(HEADER));
        if version.map(str::trim) != Some(&*VARIANTS_VERSION.to_string()) {
            let reason = format!("it must be `{HEADER}{VARIANTS_VERSION}`");
            return refuse(0, &reason);
        }
        let mut list = Self::default();
        for (number, line) in lines.filter(|(_, line)| !line.trim().is_empty()) {
            let mut parts = line.splitn(3, ' ');
            let hash = parts.next().and_then(|h| u64::from_str_radix(h, 16).ok());
            let (Some(hash), Some(options), Some(ty)) = (hash, parts.next(), parts.next()) else {
                return refuse(number, "it must be a hash, the options and the type");
            };
            list.add(ty, options, hash);
        }
        Ok(list)
    }

    /// What this list has that is not in `accepted`.
    #[must_use]
    pub fn changes(&self, accepted: &Self) -> VariantsChanged {
        let name = |(ty, options): &(String, String)| format!("{ty} ({options})");
        let mut out = VariantsChanged::default();
        for (key, hash) in &self.0 {
            match accepted.0.get(key) {
                None => out.new.push(name(key)),
                Some(before) if before != hash => out.changed.push(name(key)),
                Some(_) => {}
            }
        }
        let gone = accepted.0.keys().filter(|key| !self.0.contains_key(*key));
        out.gone = gone.map(name).collect();
        out
    }
}

impl VariantsChanged {
    /// `ATL-SHADER-0017` for the list accepted in `file`, when a shader is another one or new.
    #[must_use]
    pub fn error(&self, file: &str) -> Option<AtlasError> {
        let first = self.changed.first().or(self.new.first())?;
        let params = [
            ("path", file.to_owned()),
            ("changed", self.changed.len().to_string()),
            ("new", self.new.len().to_string()),
            ("first", first.clone()),
        ];
        let said = Diagnostic::new(&VARIANTS_CHANGED, &params);
        Some(AtlasError::coded(said.at(Location::new(file, 1, 1))))
    }
}
