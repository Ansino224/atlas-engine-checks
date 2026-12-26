//! The scripts of a data project in `atlas check` and `atlas build`: they are compiled by the
//! one load `atlas run` and `atlas test` use (`atlas_runtime::run_project`, which compiles every
//! `.as`, `.ats` and `.lua` script against the run's components and refuses the project at the first
//! that does not compile), so a script with a syntax error fails the check instead of the first
//! run. The load runs only when the documents passed (a document error would refuse it first)
//! and the project has scripts; a project with its own crate registers its components in its
//! own binary, so its scripts are compiled there, not here. Nothing is written.

use std::path::Path;

use atlas_project::{ats_files, lua_files, script_files, Manifest, MANIFEST_FILE, SCRIPTS_DIR};

use crate::native::is_native;
use crate::tasks::Summary;

/// Compiles the scripts of the data project in `dir` when `summary` has no failure, and adds the
/// refusal of a script, under the script's path, to `summary`. A refusal of the load that names
/// no script is left to `atlas run`, which reports it with the whole load.
pub(crate) fn check_scripts(dir: &Path, summary: &mut Summary) {
    if !summary.ok() || is_native(dir) {
        return;
    }
    let scripts = match scripts_of(dir) {
        Ok(scripts) if scripts.is_empty() => return,
        Ok(scripts) => scripts,
        Err(error) => {
            summary.fail_with(SCRIPTS_DIR, &error);
            return;
        }
    };
    let Err(error) = atlas_runtime::run_project(dir, |_| {}) else {
        return;
    };
    let diagnostic = error.to_diagnostic();
    let named = diagnostic
        .span
        .as_ref()
        .map(|span| span.file.replace('\\', "/"))
        .filter(|file| scripts.contains(file))
        .or_else(|| {
            let message = error.to_string();
            scripts
                .iter()
                .find(|s| message.contains(s.as_str()))
                .cloned()
        });
    if let Some(script) = named {
        summary.fail_with(&script, &error);
    }
}

/// The scripts the run of the project in `dir` loads, as project paths; none when the manifest
/// cannot be read (the document check reports that).
///
/// # Errors
/// A folder of scripts that cannot be read or has two files for one module.
fn scripts_of(dir: &Path) -> atlas_core::Result<Vec<String>> {
    let Some(manifest) = std::fs::read_to_string(dir.join(MANIFEST_FILE))
        .ok()
        .and_then(|text| Manifest::parse(MANIFEST_FILE, &text).ok())
    else {
        return Ok(Vec::new());
    };
    let mut scripts = script_files(dir, &manifest)?;
    scripts.extend(ats_files(dir, &manifest)?);
    scripts.extend(lua_files(dir, &manifest)?);
    Ok(scripts)
}
