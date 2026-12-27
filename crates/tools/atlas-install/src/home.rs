//! The engine's own folder (L-install-19). `%LOCALAPPDATA%\Atlas Engine` is the default install
//! folder and the home of a development build's state and build cache; a program that belongs to
//! an install keeps both in its install folder, so that an uninstall removes them by their group
//! and the leftover scan sees them. `%LOCALAPPDATA%\Atlas`, the folder of betas 1 to 5, may also
//! hold another program's data: it is only read (running locks, and the person's state copied
//! once by the Studio), never deleted nor adopted.

use std::path::{Path, PathBuf};

use crate::sentinel::SENTINEL_FILE;
use crate::uninstall::STATE_DIR;

/// The engine's folder under `%LOCALAPPDATA%`: the default install folder (section 3).
pub const ROOT_NAME: &str = "Atlas Engine"; // fixed: the layout of the beta installer, section 3
/// The folder betas 1 to 5 used under `%LOCALAPPDATA%`; only read.
pub const OLD_ROOT_NAME: &str = "Atlas"; // fixed: the layout before L-install-19
/// The build cache under the engine's home (section 3).
pub const CACHE_DIR: &str = "cache"; // fixed: the layout of the beta installer, section 3

/// The install folder the program `exe` belongs to: the nearest folder above it that holds the
/// sentinel. `None` for a program outside any install (a development build).
#[must_use]
pub fn install_root_of(exe: &Path) -> Option<PathBuf> {
    let mut above = exe.ancestors().skip(1);
    above
        .find(|folder| folder.join(SENTINEL_FILE).is_file())
        .map(Path::to_path_buf)
}

/// Where a program `exe` keeps the person's state and its build cache: its install folder, or
/// `<local>\Atlas Engine` (`local` is `%LOCALAPPDATA%`) for a development build. `None` without
/// either.
#[must_use]
pub fn engine_home(local: Option<&Path>, exe: Option<&Path>) -> Option<PathBuf> {
    exe.and_then(install_root_of)
        .or_else(|| local.map(|local| local.join(ROOT_NAME)))
}

/// The person's state folders under `local` (`%LOCALAPPDATA%`) in which a Hub or a Studio may
/// hold its running lock wherever the install is: a development build's, and the old one a Hub
/// of betas 1 to 5 still uses. The one rule of the uninstall, the update and the check an
/// uninstaller makes before its temporary copy starts; none without `local`.
#[must_use]
pub fn person_states(local: Option<&Path>) -> Vec<PathBuf> {
    let Some(local) = local else {
        return Vec::new();
    };
    [ROOT_NAME, OLD_ROOT_NAME]
        .iter()
        .map(|name| local.join(name).join(STATE_DIR))
        .collect()
}
