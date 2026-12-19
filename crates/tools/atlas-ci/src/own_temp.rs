//! The temporary folder of the programs a run starts: one per checkout, so two runs at once in
//! different worktrees never write the same folder. The samples of `atlas-explain` (and some
//! tests) use fixed names under the temporary folder, which every checkout of the machine shared:
//! one run removed the project another was reading, and a generated page came out "stale"
//! (2026-12-12, L-ci-58).
//!
//! The folder is `atlas-run-<hash of the checkout's path>` in the machine's temporary folder, not
//! in `target/`: there a test's project would sit inside this repository, where cargo finds our
//! workspace, git our repository and `rustup` our toolchain file, and its path is longer.
//!
//! Nothing removes the folder itself and only old entries are swept, because a compile server
//! (`sccache`) a test started may keep using it for other checkouts.

use std::ffi::OsString;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long an entry stays before a later step sweeps it: longer than any run, and time to look
/// at the pictures a failed test left.
pub const KEPT: Duration = Duration::from_hours(24); // fixed: longer than any run

/// The folder of the checkout `root` in the temporary folder `temp`.
pub fn folder(temp: &Path, root: &Path) -> PathBuf {
    // The real spelling: one checkout reached through two letter cases is one checkout.
    let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut hasher = DefaultHasher::new();
    real.hash(&mut hasher);
    temp.join(format!("atlas-run-{:08x}", hasher.finish() >> 32)) // fixed: half the hash is enough
}

/// Removes the entries of `dir` last changed more than [`KEPT`] before `now`. One that is in use
/// stays for a later sweep.
pub fn sweep(dir: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let old = meta
            .modified()
            .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > KEPT));
        if !old {
            continue;
        }
        let _ = if meta.is_dir() {
            std::fs::remove_dir_all(entry.path())
        } else {
            std::fs::remove_file(entry.path())
        };
    }
}

/// Makes and sweeps the folder of `root` in `temp`, and returns the environment that gives it to
/// a program. The build lock's default place is the temporary folder too, so its file is named
/// (`lock_file` when the caller already chose one): it stays the one of the whole machine.
///
/// # Errors
/// Why the folder cannot be made: a run never falls back to the folder it would share.
pub fn env(
    temp: &Path,
    root: &Path,
    lock_file: Option<OsString>,
) -> Result<Vec<(&'static str, OsString)>, String> {
    let dir = folder(temp, root);
    std::fs::create_dir_all(&dir).map_err(|error| {
        format!(
            "cannot create the temporary folder {}: {error}",
            dir.display()
        )
    })?;
    sweep(&dir, SystemTime::now());
    let lock = lock_file
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| temp.join(crate::lock::FILE_NAME).into_os_string());
    let dir = dir.into_os_string();
    Ok(vec![
        ("TMP", dir.clone()),
        ("TEMP", dir.clone()),
        ("TMPDIR", dir),
        ("ATLAS_LOCK_FILE", lock),
    ])
}
