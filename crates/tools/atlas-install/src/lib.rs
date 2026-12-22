//! The beta installer's library (INS-1 of `docs/design/distribution/beta-installer.md`): the
//! files that say what an install owns, and the uninstall plan and leftover scan built from them.
//!
//! - **Sentinel** (`.atlas-root`, [`Sentinel`]): marks a folder Atlas may remove as a whole;
//!   [`check_root`] refuses a drive root, a folder holding a project and a folder without a
//!   sentinel written for it.
//! - **Installed state** (`installed.atl`, [`InstalledState`]): the releases, the default one,
//!   the Hub's version and the sources.
//! - **Install manifest** (`install-manifest.atl`, [`Manifest`]): per [`Group`], the files (path,
//!   size, SHA-256), folders, registrations outside the folder and derived roots.
//! - **Uninstall plan** ([`plan`]): for the groups not kept, what is removed and in which order,
//!   what is left (a file nobody installed) and the `--dry-run` text; it only reads the disk.
//! - **Leftover scan** ([`scan`]): compares a manifest (or none, after a full uninstall) with the
//!   folder, the shortcuts and a [`Registry`] (an in-memory one in tests, [`MemoryRegistry`]).
//!
//! - **Payload** (INS-2, feature `payload`): the release as one zip, written with stored entries
//!   by our own [`ZipWriter`] and read, stored or deflated, by [`ZipReader`], which refuses a
//!   hostile zip with a coded error before writing anything; [`write_payload`] and
//!   [`extract_payload`] check every file against its size and SHA-256 in `release.atl`
//!   ([`Release`]).
//!
//! - **Channel and setup** (INS-6, feature `payload`): `channel.atl` ([`Channel`]), the newest
//!   release of each channel beside its payload, and the one-file setup's layout
//!   ([`write_setup`], [`SetupTrailer`]): the setup executable, the payload, then a trailer with
//!   the payload's length and SHA-256.
//!   [`SetupPayload`] finds and checks the payload at the end of a setup, and an install takes the
//!   setup as it takes the zip (INS-7). [`install_reporting`] and [`uninstall_reporting`] say how
//!   far they are ([`Progress`]); [`Places::from_variables`] and [`Watch::of`] are the places of a
//!   machine.
//!
//! - **Shortcut** (INS-3, [`Shortcut`]): our own `.lnk` writer and reader (target, working
//!   folder, icon and the `AppUserModelID` property), safe Rust.
//! - **System registry** (INS-3, feature `system`, [`SystemRegistry`]): the current user's
//!   registry behind the [`Registry`] trait, through `atlas-platform-glue` (`HKCU` only).
//!
//! - **Install** (INS-4, feature `payload`, [`install`]): one release from a payload zip or a
//!   release folder into the install folder ([`Places`], every place given by the caller), the
//!   Hub's copy, the Start menu shortcut and the uninstall key, each recorded in the manifest
//!   before it is made; a bad payload installs nothing and a killed install finishes when run
//!   again.
//!
//! - **Uninstall** (INS-5, [`uninstall`]): the plan carried out after the running check
//!   ([`RunningLock`], [`running`]: every Hub and Studio holds a lock file under `state/running`),
//!   with the traces Windows wrote by itself (the shell's name cache, taskbar pins); a file that
//!   cannot be removed is named and the manifest stays, so a second run finishes. The temporary
//!   copy the uninstaller runs from ([`copy_to_temp`]) and its detached clean-up
//!   ([`clean_up_later`], a system command).
//!
//! - **Association** (INS-10, [`association_owner`]): the person's `.atl` files show the document
//!   icon and open with the Hub; `.atl` stays with another program that has it unless the person
//!   says otherwise, and the uninstall removes only what still says what the install wrote.
//!
//! - **Update check** (INS-8, feature `payload`): the sources of `config/sources.atl`
//!   ([`Sources`]: folders and GitHub repositories) asked in order through [`Fetch`] for a newer
//!   release ([`check_for_updates`]), only when a person asks. The GitHub token comes from the
//!   person's own `gh` ([`GhCli`]), stays in memory and goes to the API host only.
//!
//! Every path a plan names is the install folder joined with a checked relative path the
//! manifest recorded ([`RelPath`]), or a recorded registration.

pub mod errors;

mod association;
#[cfg(feature = "payload")]
mod channel;
mod doc;
#[cfg(feature = "payload")]
mod download;
#[cfg(feature = "payload")]
mod fetch;
mod flush;
mod home;
#[cfg(feature = "payload")]
mod hub;
#[cfg(feature = "payload")]
mod install;
#[cfg(feature = "payload")]
mod install_source;
mod installed;
#[cfg(feature = "payload")]
mod journal;
#[cfg(feature = "payload")]
mod json;
mod manifest;
#[cfg(feature = "payload")]
mod overlay;
#[cfg(feature = "payload")]
mod places;
mod plan;
mod progress;
#[cfg(feature = "payload")]
mod release;
mod running;
mod scan;
mod sentinel;
mod shortcut;
#[cfg(feature = "payload")]
mod source;
#[cfg(feature = "system")]
mod system_registry;
mod uninstall;
#[cfg(feature = "payload")]
mod update;
#[cfg(feature = "payload")]
mod zip;

#[cfg(test)]
#[cfg(feature = "payload")]
mod association_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
mod channel_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
mod download_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
mod fetch_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
mod home_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
#[cfg(windows)]
mod hub_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
mod install_tests;
#[cfg(test)]
mod installed_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
mod journal_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
mod json_tests;
#[cfg(test)]
mod manifest_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
mod overlay_tests;
#[cfg(test)]
mod plan_props_tests;
#[cfg(test)]
mod plan_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
#[cfg(windows)]
mod power_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
mod progress_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
mod release_tests;
#[cfg(test)]
mod running_tests;
#[cfg(test)]
mod scan_tests;
#[cfg(test)]
mod sentinel_tests;
#[cfg(test)]
mod shortcut_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
mod source_tests;
#[cfg(test)]
#[cfg(feature = "system")]
mod system_registry_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
#[cfg(feature = "payload")]
mod uninstall_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
#[cfg(windows)]
mod update_tests;
#[cfg(test)]
#[cfg(feature = "payload")]
mod zip_tests;

pub use association::{association_owner, CLASSES_KEY, DOCUMENT_CLASS};
#[cfg(feature = "payload")]
pub use channel::{Channel, ChannelEntry, CHANNEL_FILE, CHANNEL_VERSION};
#[cfg(feature = "payload")]
#[cfg(feature = "system")]
pub use fetch::WebFetch;
#[cfg(feature = "payload")]
pub use fetch::{
    authorization, Fetch, FetchError, FetchRequest, Fetched, FolderFetch, GhCli, SignIn, Token,
    GITHUB_API,
};
#[cfg(feature = "payload")]
#[cfg(feature = "payload")]
pub use hub::put_back_hub;
#[cfg(feature = "payload")]
pub use install::{
    date_of, folders_to_adopt, install, install_reporting, read_release, InstallRequest, Installed,
    Places, HUB_EXE, SHORTCUT_FILE, UNINSTALL_KEY,
};
pub use installed::{InstalledRelease, InstalledState, INSTALLED_FILE, INSTALLED_VERSION};
pub use manifest::{
    FileEntry, Group, GroupEntries, Keep, Manifest, RegKind, Registration, RelPath, MANIFEST_FILE,
    MANIFEST_VERSION,
};
#[cfg(feature = "payload")]
pub use overlay::{
    write_setup, SetupPayload, SetupTrailer, SETUP_MAGIC, SETUP_VERSION, TRAILER_LEN,
};
pub use home::{
    engine_home, install_root_of, person_states, CACHE_DIR, OLD_ROOT_NAME, ROOT_NAME,
};
pub use plan::{plan, Action, Plan};
pub use progress::Progress;
#[cfg(feature = "payload")]
pub use release::{extract_payload, write_payload, Release, RELEASE_FILE, RELEASE_VERSION};
pub use running::{refuse_if_running, refuse_running, running, Running, RunningLock, RUNNING_DIR};
pub use scan::{scan, Finding, MemoryRegistry, RegValue, Registry, Watch};
pub use sentinel::{
    check_root, new_install_id, write_atomic, Sentinel, PROJECT_MANIFEST, SENTINEL_FILE,
    SENTINEL_VERSION,
};
pub use shortcut::Shortcut;
#[cfg(feature = "payload")]
pub use source::{
    check_for_updates, Available, Source, Sources, UpdateCheck, DEFAULT_CHANNEL, MAX_SOURCES,
    SOURCES_FILE, SOURCES_VERSION,
};
#[cfg(feature = "system")]
pub use system_registry::SystemRegistry;
pub use uninstall::{
    clean_up_later, copy_to_temp, group_sizes, read_manifest, start_copy, uninstall,
    uninstall_check, uninstall_plan, uninstall_reporting, wait_for_exit, UninstallRequest,
    Uninstalled, COPY_PREFIX,
    NAME_CACHE_KEY, STATE_DIR, TASKBAR_PINS,
};
#[cfg(feature = "payload")]
pub use update::{remove_old_hub, rollback, update, Update, UpdateRequest};
#[cfg(feature = "payload")]
pub use zip::{Method, Packed, ZipEntry, ZipLimits, ZipReader, ZipWriter};
