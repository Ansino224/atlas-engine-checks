//! Where the Hub and the Studio keep the person's state (L-install-19): in the install folder for
//! an installed program, so that an uninstall that removes settings removes it and the leftover
//! scan sees it; in `%LOCALAPPDATA%\Atlas Engine\state` for a development build. What the old
//! `%LOCALAPPDATA%\Atlas\state` held is copied once and the old folder is never changed.

use std::fs;
use std::path::{Path, PathBuf};

use atlas_install::SENTINEL_FILE;

use crate::prefs::PREFS_FILE;
use crate::start::recent::RECENT_FILE;
use crate::state_place::{carry_over, state_folder};

/// A folder of the test's own, removed at the end.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("atlas-state-place-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn an_installed_studio_keeps_its_state_in_its_install_and_a_build_in_the_engine_folder() {
    let dir = Dir::new("folder");
    let root = dir.0.join("Programs").join("Atlas Engine");
    let exe = root.join("engines").join("0.1.0").join("atlas-studio.exe");
    put(&root.join(SENTINEL_FILE), "sentinel");
    put(&exe, "MZ");
    let local = dir.0.join("Local");
    assert_eq!(
        state_folder(Some(&local), Some(&exe)),
        Some(root.join("state"))
    );
    let build = dir.0.join("target").join("debug").join("atlas-studio.exe");
    let of_build = state_folder(Some(&local), Some(&build));
    assert_eq!(of_build, Some(local.join("Atlas Engine").join("state")));
}

#[test]
fn the_old_state_is_copied_once_and_never_changed() {
    let dir = Dir::new("carry");
    let old = dir.0.join("Local").join("Atlas").join("state");
    let new = dir.0.join("Programs").join("Atlas Engine").join("state");
    put(&old.join(RECENT_FILE), "recent of beta 5");
    put(&old.join(PREFS_FILE), "prefs of beta 5");
    put(&old.join("another-program.dat"), "not ours");

    let copied = carry_over(&old, &new);
    assert_eq!(copied.len(), 2, "{copied:?}");
    assert_eq!(
        fs::read_to_string(new.join(RECENT_FILE)).unwrap(),
        "recent of beta 5"
    );
    assert_eq!(
        fs::read_to_string(new.join(PREFS_FILE)).unwrap(),
        "prefs of beta 5"
    );
    assert!(!new.join("another-program.dat").exists());

    fs::write(new.join(RECENT_FILE), "recent of the new install").unwrap();
    fs::write(old.join(RECENT_FILE), "recent changed by an old Studio").unwrap();
    assert!(
        carry_over(&old, &new).is_empty(),
        "the new folder has its own"
    );
    let recent = fs::read_to_string(new.join(RECENT_FILE)).unwrap();
    assert_eq!(recent, "recent of the new install");
    assert_eq!(
        fs::read_to_string(old.join(PREFS_FILE)).unwrap(),
        "prefs of beta 5"
    );
    assert!(old.join("another-program.dat").exists());

    assert!(
        carry_over(&new, &new).is_empty(),
        "the same folder is left alone"
    );
    assert!(carry_over(&dir.0.join("none"), &dir.0.join("fresh")).is_empty());
    assert!(!dir.0.join("fresh").exists());
}
