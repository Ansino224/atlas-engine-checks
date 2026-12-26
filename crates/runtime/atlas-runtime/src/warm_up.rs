//! What `atlas run --record-pipelines` writes at the end of a run (SH-6): the variants its
//! materials used, added to the project's list of what a run makes ready at its start.

use std::io::ErrorKind;
use std::path::Path;

use atlas_core::fs::write_atomically;
use atlas_core::Result;
use atlas_render::{WarmUp, WARM_UP_FILE};

use crate::project_main::file_error;

/// Adds `seen` to the list of the project in `dir`, in which the variants of a type that is gone
/// are left out; the line that says so. A run that used none writes no file.
///
/// # Errors
/// `ATL-PROJECT-0005` when the list cannot be read or written; `ATL-MATERIAL-0001` for one that
/// is damaged, which is left as it is.
pub(crate) fn record(dir: &Path, seen: &WarmUp) -> Result<String> {
    let path = dir.join(WARM_UP_FILE);
    let before = match std::fs::read_to_string(&path) {
        Ok(text) => WarmUp::read(WARM_UP_FILE, &text)?,
        Err(error) if error.kind() == ErrorKind::NotFound => WarmUp::default(),
        Err(error) => return Err(file_error("read", &path, &error)),
    };
    let mut list = WarmUp::default();
    let there = before.iter().filter(|(ty, _)| dir.join(ty).is_file());
    for (ty, options) in there.chain(seen.iter()) {
        list.add(ty, options);
    }
    if list != before {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| file_error("write", &path, &e))?;
        }
        write_atomically(&path, list.text().as_bytes())
            .map_err(|e| file_error("write", &path, &e))?;
    }
    Ok(format!(
        "atlas run: {WARM_UP_FILE}: {} variants",
        list.len()
    ))
}
