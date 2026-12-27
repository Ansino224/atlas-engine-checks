//! The list of the variants whose pipelines are made at the start of a run (SH-6), before a
//! material asks for them: in a file the project commits, written by
//! `atlas run --record-pipelines` in the order the materials came. It is a hint: a line that
//! names nothing of the project any more is passed over, and without the file nothing is made.
//!
//! ```text
//! //! atlas shader_warm_up 1
//! o_moss=true materials/rock.material-type.atl
//! ```

use std::collections::BTreeSet;
use std::fmt::Write as _;

use atlas_core::Result;

use crate::material::invalid_material;

/// Where a project keeps the list.
pub const WARM_UP_FILE: &str = "shaders/warm-up.txt"; // fixed: beside the shaders it names
/// The version of the file.
pub const WARM_UP_VERSION: u32 = 1; // fixed: the version of the shader_warm_up file
/// The start of its first line, before the version.
const HEADER: &str = "//! atlas shader_warm_up "; // fixed: the header of the files of a project

/// Variants of material types, each once, in the order they were added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WarmUp {
    lines: Vec<(String, String)>,
    known: BTreeSet<(String, String)>,
}

impl WarmUp {
    /// Adds the variant `options` ([`crate::MaterialType::describe_options`]) of the type in the
    /// file `ty`, unless it is there.
    pub fn add(&mut self, ty: &str, options: &str) {
        let line = (ty.to_owned(), options.to_owned());
        if self.known.insert(line.clone()) {
            self.lines.push(line);
        }
    }

    /// The variants: the file of the type and the text of the options.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.lines.iter().map(|(ty, options)| (&**ty, &**options))
    }

    /// How many variants there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The file: a line per variant.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = format!("{HEADER}{WARM_UP_VERSION}\n");
        for (ty, options) in &self.lines {
            let _ = writeln!(out, "{options} {ty}");
        }
        out
    }

    /// Reads what [`WarmUp::text`] wrote, with the line ends of any system.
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
        if version.map(str::trim) != Some(&*WARM_UP_VERSION.to_string()) {
            let reason = format!("it must be `{HEADER}{WARM_UP_VERSION}`");
            return refuse(0, &reason);
        }
        let mut list = Self::default();
        for (number, line) in lines.filter(|(_, line)| !line.trim().is_empty()) {
            let Some((options, ty)) = line.split_once(' ') else {
                return refuse(number, "it must be the options and the type");
            };
            list.add(ty, options);
        }
        Ok(list)
    }
}
