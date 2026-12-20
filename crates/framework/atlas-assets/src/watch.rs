//! Watching a project folder for changed files, the first step of live reload.
//!
//! [`FileWatcher`] is the trait a host polls once per frame; [`PollWatcher`] is the engine's own
//! backend: it lists the project folder (through [`Project`], so nothing outside the folder,
//! no link, no hidden folder such as `.atlas` or `.git`) every [`WatchOptions::interval`] and
//! compares each file's modification time and length with the last listing. A file that
//! changed is reported once it has stayed the same for [`WatchOptions::debounce`] (an editor
//! that writes a file in several steps gives one report), and only when its bytes differ from
//! the last reported version (a touch, or a save of the same text, gives none: the modification
//! time is a fast path, never the decision, as the loading design says). A created file is
//! reported like a changed one; a removed file is reported once.
//!
//! Time is the caller's: [`FileWatcher::poll`] takes `now`, a monotonic duration since any start
//! the caller likes, so a test drives the watcher with a fake clock and never sleeps. An
//! operating-system notification backend can implement the same trait later (limitation
//! L-assets-08).

use std::collections::BTreeMap;
use std::fs::Metadata;
use std::time::{Duration, SystemTime};

use atlas_core::Result;
use atlas_history::Hash;

use crate::{Project, ProjectPath};

/// How often the folder is listed by default.
pub const POLL_INTERVAL: Duration = Duration::from_millis(250); // fixed: the default of the live-reload package; `WatchOptions` sets another
/// A file written less than this before a listing may change again within one tick of the
/// system clock without moving its stamp (same length, same time), so its bytes are hashed.
const FRESH: Duration = Duration::from_secs(2); // fixed: far above the clock tick of every system (about 16 ms on Windows)
/// How long a changed file must stay the same before it is reported, by default.
pub const DEBOUNCE: Duration = Duration::from_millis(50); // fixed: one editor save in several writes; `WatchOptions` sets another

/// The modification time and length of a file, as a folder listing gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    /// When it was last written (`None` where the system cannot tell).
    pub modified: Option<SystemTime>,
    /// Its length in bytes.
    pub len: u64,
}

impl FileStamp {
    /// The stamp of a file's metadata.
    #[must_use]
    pub fn of(meta: &Metadata) -> Self {
        Self {
            modified: meta.modified().ok(),
            len: meta.len(),
        }
    }
}

/// How a [`PollWatcher`] polls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchOptions {
    /// Time between two listings of the folder.
    pub interval: Duration,
    /// How long a changed file must stay the same before it is reported.
    pub debounce: Duration,
}

impl Default for WatchOptions {
    fn default() -> Self {
        Self {
            interval: POLL_INTERVAL,
            debounce: DEBOUNCE,
        }
    }
}

/// Something that tells which files of a project changed.
pub trait FileWatcher: Send {
    /// The files changed, created or removed since the last report and settled now, sorted by
    /// path, each once. `now` is the caller's monotonic time; a call before the next listing is
    /// due touches the disk only for files that are settling.
    ///
    /// # Errors
    /// The listing of the folder failed (`ATL-ASSET-0005`, `0006`).
    fn poll(&mut self, now: Duration) -> Result<Vec<ProjectPath>>;
}

/// The engine's own watcher: a modification-time and length poller of one project folder.
#[derive(Debug)]
pub struct PollWatcher {
    project: Project,
    options: WatchOptions,
    /// The stamps of the last listing.
    known: BTreeMap<ProjectPath, FileStamp>,
    /// Files that changed and are waiting to settle: since when, and their stamp then (`None`
    /// for a removed file).
    settling: BTreeMap<ProjectPath, (Duration, Option<FileStamp>)>,
    /// The content hash of the last reported version of each file.
    reported: BTreeMap<ProjectPath, Hash>,
    /// The content hash of each file that was fresh at the last listing (written less than
    /// [`FRESH`] before it), compared at the next listing even when its stamp did not move.
    fresh: BTreeMap<ProjectPath, Hash>,
    /// When the next listing is due (`None`: at the next poll).
    next: Option<Duration>,
    listings: u64,
}

impl PollWatcher {
    /// A watcher of `project`; the current files are the baseline (nothing is reported for
    /// them).
    ///
    /// # Errors
    /// The listing of the folder failed.
    pub fn new(project: Project, options: WatchOptions) -> Result<Self> {
        Self::new_at(project, options, SystemTime::now())
    }

    /// [`PollWatcher::new`] with the system clock read as `wall` (a test drives it).
    pub(crate) fn new_at(
        project: Project,
        options: WatchOptions,
        wall: SystemTime,
    ) -> Result<Self> {
        let known: BTreeMap<ProjectPath, FileStamp> = project.stamps()?.into_iter().collect();
        let mut watcher = Self {
            project,
            options,
            known: BTreeMap::new(),
            settling: BTreeMap::new(),
            reported: BTreeMap::new(),
            fresh: BTreeMap::new(),
            next: None,
            listings: 1,
        };
        watcher.fresh = known
            .iter()
            .filter(|(_, stamp)| is_fresh(**stamp, wall))
            .filter_map(|(path, _)| Some((path.clone(), watcher.hash(path)?)))
            .collect();
        watcher.known = known;
        Ok(watcher)
    }

    /// Lists the folder every `interval` from the next listing on.
    pub fn set_interval(&mut self, interval: Duration) {
        self.options.interval = interval;
    }

    /// Listings of the folder made so far (the baseline counts).
    #[must_use]
    pub fn listings(&self) -> u64 {
        self.listings
    }

    /// The project watched.
    #[must_use]
    pub fn project(&self) -> &Project {
        &self.project
    }
}

impl FileWatcher for PollWatcher {
    fn poll(&mut self, now: Duration) -> Result<Vec<ProjectPath>> {
        self.poll_at(now, SystemTime::now())
    }
}

impl PollWatcher {
    /// [`FileWatcher::poll`] with the system clock read as `wall`, the time file stamps are
    /// compared with (a test drives it).
    pub(crate) fn poll_at(&mut self, now: Duration, wall: SystemTime) -> Result<Vec<ProjectPath>> {
        if self.next.is_none_or(|next| now >= next) {
            self.next = Some(now + self.options.interval);
            self.list(now, wall)?;
        }
        let mut out = Vec::new();
        let due: Vec<ProjectPath> = self
            .settling
            .iter()
            .filter(|(_, (since, _))| now.saturating_sub(*since) >= self.options.debounce)
            .map(|(path, _)| path.clone())
            .collect();
        for path in due {
            let stamp = self.project.stamp(&path);
            let Some((since, seen)) = self.settling.get_mut(&path) else {
                continue;
            };
            if stamp != *seen {
                // Still being written: wait for a quiet window again.
                *since = now;
                *seen = stamp;
                continue;
            }
            self.settling.remove(&path);
            if self.changed_bytes(&path, stamp.is_some()) {
                out.push(path);
            }
        }
        Ok(out)
    }

    /// Lists the folder at `wall` and starts the window of every file whose stamp moved,
    /// appeared or went away.
    fn list(&mut self, now: Duration, wall: SystemTime) -> Result<()> {
        self.listings += 1;
        let current: BTreeMap<ProjectPath, FileStamp> =
            self.project.stamps()?.into_iter().collect();
        let mut fresh = BTreeMap::new();
        for (path, stamp) in &current {
            let before = self.fresh.get(path);
            let fresh_now = is_fresh(*stamp, wall);
            // A file fresh at the last listing is read again even when it is old now: a rewrite
            // within its clock tick may have come after that listing, however late this one is.
            let hash = if fresh_now || before.is_some() {
                self.hash(path)
            } else {
                None
            };
            let moved = self.known.get(path) != Some(stamp);
            // Same stamp, other bytes: written again within one clock tick.
            let rewritten = matches!((before, hash), (Some(a), Some(b)) if *a != b);
            if moved || rewritten {
                self.settling.insert(path.clone(), (now, Some(*stamp)));
            }
            if let (true, Some(hash)) = (fresh_now, hash) {
                fresh.insert(path.clone(), hash);
            }
        }
        self.fresh = fresh;
        for path in self.known.keys() {
            if !current.contains_key(path) {
                self.settling.insert(path.clone(), (now, None));
            }
        }
        self.known = current;
        Ok(())
    }

    /// The hash of the file's bytes (`None` when it cannot be read now).
    fn hash(&self, path: &ProjectPath) -> Option<Hash> {
        self.project.read_bytes(path).ok().map(|b| Hash::of(&b))
    }

    /// Whether the settled file differs from its last reported version (a removed file always
    /// does); records the new version.
    fn changed_bytes(&mut self, path: &ProjectPath, present: bool) -> bool {
        if !present {
            self.reported.remove(path);
            return true;
        }
        let Ok(bytes) = self.project.read_bytes(path) else {
            // Unreadable now (too large, locked): report it, the reload says why.
            self.reported.remove(path);
            return true;
        };
        let hash = Hash::of(&bytes);
        self.reported.insert(path.clone(), hash) != Some(hash)
    }
}

/// Whether a file with `stamp` is fresh at `wall`: written less than [`FRESH`] before, or at a
/// time the system cannot tell (no stamp, or one after `wall`).
fn is_fresh(stamp: FileStamp, wall: SystemTime) -> bool {
    stamp
        .modified
        .and_then(|m| wall.duration_since(m).ok())
        .is_none_or(|age| age < FRESH)
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
