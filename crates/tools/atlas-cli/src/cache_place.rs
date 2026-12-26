//! Where the build cache of every project is (build-system design section 6.1 item 2,
//! L-install-19): the install folder's `cache\` for a program of an install, so that an uninstall
//! removes it by its group and the leftover scan sees it; `%LOCALAPPDATA%\Atlas Engine\cache` for
//! a development build on Windows; `$XDG_CACHE_HOME/atlas/cache` or `$HOME/.cache/atlas/cache`
//! elsewhere.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use atlas_core::{err, Result};
use atlas_install::{engine_home, CACHE_DIR};

use crate::errors::NO_CACHE_FOLDER;

/// The folder of the build cache under a Unix cache folder.
const CACHE_UNDER_XDG: &str = "atlas/cache"; // fixed: the XDG naming of the same folder

/// The folder of every project's build cache of the program `exe`, from the environment `var`.
///
/// # Errors
/// `ATL-EXPORT-0009` when `exe` is in no install and none of `LOCALAPPDATA`, `XDG_CACHE_HOME`
/// and `HOME` is set.
pub fn cache_base_of(
    exe: Option<&Path>,
    var: impl Fn(&str) -> Option<OsString>,
) -> Result<PathBuf> {
    let set = |k: &str| var(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let local = set("LOCALAPPDATA");
    if let Some(home) = engine_home(local.as_deref(), exe) {
        return Ok(home.join(CACHE_DIR));
    }
    if let Some(xdg) = set("XDG_CACHE_HOME") {
        return Ok(xdg.join(CACHE_UNDER_XDG));
    }
    match set("HOME") {
        Some(home) => Ok(home.join(".cache").join(CACHE_UNDER_XDG)),
        None => Err(err!(
            NO_CACHE_FOLDER,
            reason = "none of LOCALAPPDATA, XDG_CACHE_HOME and HOME is set"
        )),
    }
}

/// [`cache_base_of`] a program in no install.
///
/// # Errors
/// The errors of [`cache_base_of`].
pub fn cache_base_from(var: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf> {
    cache_base_of(None, var)
}

/// The only place that reads the build cache's variables of the process environment
/// ([`cache_base_of`] this program over it); the library entries take the folder as a value.
///
/// # Errors
/// The errors of [`cache_base_of`].
pub fn process_cache_base() -> Result<PathBuf> {
    let exe = std::env::current_exe().ok();
    cache_base_of(exe.as_deref(), |k| std::env::var_os(k))
}
