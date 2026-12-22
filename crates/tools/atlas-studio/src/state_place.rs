//! Where the Hub and the Studio keep the person's state on Windows (L-install-19): `state\` of
//! the install folder for an installed program, so that an uninstall that removes settings
//! removes it and the leftover scan sees it; `%LOCALAPPDATA%\Atlas Engine\state` for a
//! development build. What the folder of betas 1 to 5, `%LOCALAPPDATA%\Atlas\state`, held is
//! copied once; that folder may hold another program's data and is never changed.

use std::path::{Path, PathBuf};

use atlas_install::{engine_home, STATE_DIR};

use crate::prefs::PREFS_FILE;
use crate::start::recent::RECENT_FILE;

/// The person's files the Studio keeps in its state folder and copies from the old one.
const CARRIED: [&str; 2] = [RECENT_FILE, PREFS_FILE]; // fixed: the files of `state/` a person made

/// The state folder of the program `exe`, with `local` the person's `%LOCALAPPDATA%`.
#[must_use]
pub fn state_folder(local: Option<&Path>, exe: Option<&Path>) -> Option<PathBuf> {
    engine_home(local, exe).map(|home| home.join(STATE_DIR))
}

/// Copies each of the person's files of `old` that `new` does not have yet, and returns those
/// copied. Nothing of `old` changes, and nothing happens when both are the same folder. A file
/// that cannot be copied is left: the Studio starts with an empty one, as on a first run.
#[must_use]
pub fn carry_over(old: &Path, new: &Path) -> Vec<PathBuf> {
    if old == new {
        return Vec::new();
    }
    let mut copied = Vec::new();
    for name in CARRIED {
        let (from, to) = (old.join(name), new.join(name));
        if !from.is_file() || to.exists() {
            continue;
        }
        let made = std::fs::create_dir_all(new).and_then(|()| std::fs::copy(&from, &to));
        if made.is_ok() {
            copied.push(to);
        }
    }
    copied
}
