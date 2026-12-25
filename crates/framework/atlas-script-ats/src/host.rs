//! An `.ats` file as a system of the engine: the checker and the lowering behind the shared
//! runner of `atlas-script`.

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_script::{load_as, Bindings, CheckedScript, Language, ProgramLanguage, ProgramSystem};

use crate::check::check as check_tree;
use crate::{is_error, lower, parse, tree, unbuilt};

/// `AtlasScript`: the `.ats` files.
pub const LANGUAGE: Language = Language {
    name: "AtlasScript",
    extension: "ats",
    version: "1",
    sandboxed: true,
    deterministic: true,
    load: load_as::<ScriptSystem>,
}; // fixed: what the language of this crate is

/// The language, for [`ScriptSystem`].
#[derive(Debug)]
pub enum AtlasScript {}

/// A loaded `.ats` file, ready to run: one unit for each `system`, in the order of the text.
pub type ScriptSystem = ProgramSystem<AtlasScript>;

/// What [`check`](fn@crate::check) says of a file.
#[derive(Clone, Debug, Default)]
pub struct Checked {
    /// The messages in the order of the text; without an error among them the file runs.
    pub diagnostics: Vec<Diagnostic>,
    program: tree::Checked,
}

impl Checked {
    /// Whether something must be corrected before the file runs.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(is_error)
    }

    /// The program of the file, or its first error.
    ///
    /// # Errors
    /// The first error of the file (`ATL-ATS-*`).
    pub fn into_script(self) -> Result<CheckedScript> {
        if let Some(first) = self.diagnostics.into_iter().find(is_error) {
            return Err(AtlasError::coded(first));
        }
        Ok(CheckedScript {
            module: lower::module(&self.program),
            units: self.program.units,
            // A constant is part of the code: it is worked out while compiling.
            constants: std::collections::BTreeSet::new(),
            exported: Vec::new(),
            behaviour: false,
        })
    }
}

/// Checks a file: its form, that every part of the language it uses is built, and what each name
/// and value is, against the components and the calls of `bindings`.
#[must_use]
pub fn check(file: &str, text: &str, bindings: &Bindings) -> Checked {
    let parsed = parse(file, text);
    let mut diagnostics = parsed.diagnostics;
    if !diagnostics.iter().any(is_error) {
        diagnostics.extend(unbuilt(&parsed.tree));
    }
    if diagnostics.iter().any(is_error) {
        return Checked {
            diagnostics,
            ..Checked::default()
        };
    }
    let (program, found) = check_tree(file, text, &parsed.tree.root, bindings);
    diagnostics.extend(found);
    Checked {
        diagnostics,
        program,
    }
}

impl ProgramLanguage for AtlasScript {
    fn language() -> &'static Language {
        &LANGUAGE
    }

    fn check(file: &str, text: &str, bindings: &Bindings) -> Result<CheckedScript> {
        check(file, text, bindings).into_script()
    }
}
