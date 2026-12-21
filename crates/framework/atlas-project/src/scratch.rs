//! Whether a project folder is a scratch copy no person made (`hub.md` section 11.3): the one
//! home of the rule the Studio's recent list and the feedback check of MF-1 both use.

use std::path::{Component, Path, PathBuf};

/// Whether the project folder `dir` is a scratch copy: its folder is under the system temporary
/// folder `temp` (when given) or under the `target/` folder of an engine repository.
#[must_use]
pub fn is_scratch_folder(dir: &Path, temp: Option<&Path>) -> bool {
    temp.is_some_and(|temp| under(&plain(dir), &plain(temp))) || in_engine_folder(dir, "target")
}

/// Whether `dir` is under the folder `name` at the top of an engine repository (a folder holding
/// a `Cargo.toml` file and a `crates/` folder): `target` for build copies, `samples` for the
/// engine's own samples.
#[must_use]
pub fn in_engine_folder(dir: &Path, name: &str) -> bool {
    plain(dir).ancestors().skip(1).any(|folder| {
        folder.file_name().is_some_and(|n| n == name)
            && folder.parent().is_some_and(|repository| {
                repository.join("Cargo.toml").is_file() && repository.join("crates").is_dir()
            })
    })
}

/// One spelling per folder: the canonical path without the Windows verbatim prefix. Of a folder that
/// is gone, the nearest parent that is still there is made canonical, so a short Windows name or a
/// link above it is spelled as the folder it is compared with.
fn plain(path: &Path) -> PathBuf {
    if let Some(real) = canonical(path) {
        return real;
    }
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for part in full.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    let found = out.ancestors().skip(1).find_map(|there| {
        let rest = out.strip_prefix(there).ok()?;
        Some(canonical(there)?.join(rest))
    });
    found.unwrap_or(out)
}

/// The canonical path of a folder that exists, without the Windows verbatim prefix.
fn canonical(path: &Path) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).ok()?;
    let disk = real
        .to_string_lossy()
        .strip_prefix(r"\\?\")
        .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
        .map(PathBuf::from);
    Some(disk.unwrap_or(real))
}

/// Whether `path` is `folder` or inside it, by whole names (letter case ignored on Windows).
fn under(path: &Path, folder: &Path) -> bool {
    let fold = |c: Component<'_>| {
        let text = c.as_os_str().to_string_lossy().into_owned();
        if cfg!(windows) {
            text.to_lowercase()
        } else {
            text
        }
    };
    let mut inside = path.components().map(fold);
    folder
        .components()
        .map(fold)
        .all(|part| inside.next().is_some_and(|p| p == part))
}
