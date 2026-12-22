//! The places of a machine from its environment variables: what `atlas install` and the setup
//! window (INS-7) write to, and what an uninstall and the leftover scan watch (sections 2.5, 3
//! and 5 of the beta installer design). Nothing here reads the environment: the caller gives the
//! variables, so a test gives its own.

use std::path::{Path, PathBuf};

use atlas_core::{err, Result};

use crate::association::{class_key, CLASSES_KEY};
use crate::errors::BAD_ROOT;
use crate::install::{Places, SHORTCUT_FILE, UNINSTALL_KEY};
use crate::scan::Watch;
use crate::uninstall::{NAME_CACHE_KEY, STATE_DIR, TASKBAR_PINS};

/// The install folder under `%LOCALAPPDATA%`.
pub const ROOT_NAME: &str = "Atlas"; // fixed: the layout of the beta installer, section 3
/// The Start menu's programs folder under `%APPDATA%`.
const START_MENU: [&str; 4] = ["Microsoft", "Windows", "Start Menu", "Programs"]; // fixed: section 5
/// The variables that name the system's folders.
const SYSTEM: [&str; 4] = [
    "SystemRoot",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramData",
]; // fixed: section 5 step 1

/// The person's state folders under `local` (`%LOCALAPPDATA%`) in which a Hub or a Studio may
/// hold its running lock wherever the install is: the one rule of the uninstall, the update and
/// the check an uninstaller makes before its temporary copy starts. None without `local`.
#[must_use]
pub fn person_states(local: Option<&Path>) -> Vec<PathBuf> {
    local
        .map(|local| local.join(ROOT_NAME).join(STATE_DIR))
        .into_iter()
        .collect()
}

fn under(base: &Path, parts: &[&str]) -> PathBuf {
    parts
        .iter()
        .fold(base.to_path_buf(), |path, part| path.join(part))
}

impl Places {
    /// The places of a machine from its variables `var`: the folder `root` (without one,
    /// `%LOCALAPPDATA%\Atlas`), the Start menu under `%APPDATA%`, the uninstall key, the
    /// person's classes, the system's folders and the person's own. An empty variable counts as not set.
    ///
    /// # Errors
    /// `ATL-INSTALL-0005` when `APPDATA` is not set, or `LOCALAPPDATA` without a `root`.
    pub fn from_variables(
        root: Option<PathBuf>,
        var: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self> {
        let folder = |name: &str| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let needs = |name: &str| err!(BAD_ROOT, reason = format!("{name} is not set"));
        let local = folder("LOCALAPPDATA");
        let app_data = folder("APPDATA").ok_or_else(|| needs("APPDATA"))?;
        let root = match (root, &local) {
            (Some(root), _) => root,
            (None, Some(local)) => local.join(ROOT_NAME),
            (None, None) => return Err(needs("LOCALAPPDATA")),
        };
        let start_menu = under(&app_data, &START_MENU);
        let person = [folder("USERPROFILE"), local, Some(app_data)];
        Ok(Self {
            root,
            start_menu,
            uninstall_key: UNINSTALL_KEY.to_owned(),
            classes_key: CLASSES_KEY.to_owned(),
            system_folders: SYSTEM.iter().filter_map(|name| folder(name)).collect(),
            user_folders: person.into_iter().flatten().collect(),
        })
    }
}

impl Watch {
    /// What lies outside the install folder of `places`: the Start menu shortcut, the uninstall
    /// key, the class of the `.atl` files, the shell's name cache and the taskbar pins under `app_data` (`%APPDATA%`).
    #[must_use]
    pub fn of(places: &Places, app_data: &Path) -> Self {
        Self {
            shortcuts: vec![places.start_menu.join(SHORTCUT_FILE)],
            owned_keys: vec![places.uninstall_key.clone(), class_key(&places.classes_key)],
            shared_keys: vec![NAME_CACHE_KEY.to_owned()],
            pin_folders: vec![under(app_data, &TASKBAR_PINS)],
        }
    }
}
