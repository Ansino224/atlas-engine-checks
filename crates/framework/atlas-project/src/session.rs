//! The project session: one open project folder with an exclusive lock, a revision and an
//! atomic save that keeps what a person wrote in the manifest.
//!
//! **Lock.** The session takes an operating-system lock (`File::try_lock`) on
//! `<root>/.atlas/session.guard` and writes its process id to `<root>/.atlas/session.lock`. A
//! second opener cannot take the guard and gets `ATL-PROJECT-0003` naming that id. The system
//! releases the guard when its process ends, so a `session.lock` left by a crashed process is
//! taken over at the next open (a process id alone is not trusted: ids are reused). Both files are
//! removed when the [`Session`] is dropped.
//!
//! **Revision.** 0 at open, plus one for every [`Session::update`] that changed the manifest. It
//! counts the changes of one session; the content hash is what identifies the content across
//! sessions.
//!
//! **Save.** The manifest text is the file's own text with only the changed values edited
//! ([`Manifest::text_over`]: comments, blank lines and order stay, L-format-07). It is written
//! to `<root>/.atlas/project.atl.tmp` and renamed over `project.atl`; if either step fails the
//! old file is intact and the temporary file is removed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use atlas_core::{err, AtlasError, Result};
use atlas_history::Hash;

use crate::disk::Stamp;
use crate::errors::{NO_MANIFEST, PROJECT_IO, PROJECT_LOCKED};
use crate::manifest::{Manifest, MANIFEST_FILE};
use crate::scene::SceneDoc;

const STATE_DIR: &str = ".atlas"; // fixed: the per-project state folder every tool already uses
const LOCK_FILE: &str = "session.lock"; // fixed: name of the lock file inside the state folder
const GUARD_FILE: &str = "session.guard"; // fixed: name of the file the operating-system lock is taken on

/// The file operations a save needs, so a test can make them fail.
pub trait Fs: Send {
    /// Writes `bytes` to a new or existing file.
    ///
    /// # Errors
    /// The I/O error.
    fn write(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()>;
    /// Renames over the target.
    ///
    /// # Errors
    /// The I/O error.
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()>;
}

/// The real file system.
#[derive(Clone, Copy, Debug, Default)]
pub struct StdFs;

impl Fs for StdFs {
    fn write(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        std::fs::write(path, bytes)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::rename(from, to)
    }
}

pub(crate) fn io_error(action: &str, path: &Path, error: &std::io::Error) -> AtlasError {
    err!(
        PROJECT_IO,
        action = action,
        path = crate::commands::shown_path(path),
        reason = error
    )
}

/// The lock of a session: an operating-system lock on `session.guard` (held while the process
/// lives, released by the system when it dies) and the readable `session.lock` with the process id.
struct Lock {
    info: PathBuf,
    guard: PathBuf,
    held: Option<std::fs::File>,
}

impl Lock {
    fn take(root: &Path) -> Result<Self> {
        let dir = root.join(STATE_DIR);
        std::fs::create_dir_all(&dir).map_err(|e| io_error("create", &dir, &e))?;
        let lock = dir.join(LOCK_FILE);
        let guard = dir.join(GUARD_FILE);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&guard)
            .map_err(|e| io_error("lock", &guard, &e))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                let pid = std::fs::read_to_string(&lock)
                    .map(|text| text.trim().to_owned())
                    .unwrap_or_default();
                let pid = if pid.is_empty() {
                    "unknown".to_owned()
                } else {
                    pid
                };
                return Err(err!(
                    PROJECT_LOCKED,
                    path = crate::commands::shown_path(root),
                    pid = pid
                ));
            }
            Err(std::fs::TryLockError::Error(error)) => {
                return Err(io_error("lock", &guard, &error));
            }
        }
        // Held: any `session.lock` already there belongs to a process that is gone.
        let this = Self {
            info: lock.clone(),
            guard,
            held: Some(file),
        };
        std::fs::write(
            &lock,
            format!(
                "{}
",
                std::process::id()
            ),
        )
        .map_err(|e| io_error("write", &lock, &e))?;
        Ok(this)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.info);
        drop(self.held.take());
        let _ = std::fs::remove_file(&self.guard);
    }
}

/// An open project.
pub struct Session {
    pub(crate) root: PathBuf,
    manifest: Manifest,
    /// The text of `manifest`: the file's text with the session's changes edited in.
    text: String,
    revision: u64,
    /// Hash of the text at open or at the last save.
    saved: Hash,
    /// The bytes of the manifest file as they are on disk.
    disk: Stamp,
    pub(crate) fs: Box<dyn Fs>,
    /// The open scenes by their path in the project.
    pub(crate) scenes: BTreeMap<String, SceneDoc>,
    /// The document limits every scene of this project is read with ([`crate::format_limits`]).
    pub(crate) limits: atlas_format::Limits,
    _lock: Lock,
}

impl Session {
    /// Opens the project in `root`.
    ///
    /// # Errors
    /// `ATL-PROJECT-0003` if another session holds it, `0004` without a manifest, `0001` or `0002`
    /// for a bad manifest, `0005` on I/O errors.
    pub fn open(root: &Path) -> Result<Self> {
        Self::open_with(root, Box::new(StdFs))
    }

    /// Opens `root` with another file system for the save.
    ///
    /// # Errors
    /// As [`Session::open`].
    pub fn open_with(root: &Path, fs: Box<dyn Fs>) -> Result<Self> {
        let file = root.join(MANIFEST_FILE);
        if !file.is_file() {
            return Err(err!(NO_MANIFEST, path = crate::commands::shown_path(root)));
        }
        let lock = Lock::take(root)?;
        let bytes = std::fs::read(&file).map_err(|e| io_error("read", &file, &e))?;
        let source = String::from_utf8_lossy(&bytes);
        let manifest = Manifest::parse(MANIFEST_FILE, &source)?;
        let limits = crate::format_limits(root, &manifest)?;
        let text = source.into_owned();
        Ok(Self {
            root: root.to_path_buf(),
            saved: Hash::of(text.as_bytes()),
            disk: Stamp::of(&file, &bytes),
            manifest,
            text,
            revision: 0,
            fs,
            scenes: BTreeMap::new(),
            limits,
            _lock: lock,
        })
    }

    /// The document limits the project's scenes are read with: `format.max_values` of the
    /// settings, or [`atlas_format::Limits::project`] (one million entities).
    #[must_use]
    pub fn format_limits(&self) -> &atlas_format::Limits {
        &self.limits
    }

    /// The project folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The manifest.
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The revision: 0 at open, plus one for every change.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Hash of the manifest text; equal to the hash of the file once saved.
    #[must_use]
    pub fn content_hash(&self) -> Hash {
        Hash::of(self.text.as_bytes())
    }

    /// Whether the manifest or an open scene differs from the last open or save.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.content_hash() != self.saved || self.scenes.values().any(SceneDoc::is_dirty)
    }

    /// Changes the manifest; the revision grows only if it differs afterwards.
    ///
    /// # Errors
    /// `ATL-PROJECT-0001` if the result is not valid (nothing changes).
    pub fn update(&mut self, change: impl FnOnce(&mut Manifest)) -> Result<bool> {
        let mut next = self.manifest.clone();
        change(&mut next);
        if next == self.manifest {
            return Ok(false);
        }
        let text = next.text_over(&self.text)?;
        self.manifest = next;
        self.text = text;
        self.revision += 1;
        Ok(true)
    }

    /// Writes every changed document in one save plan, atomically as a set; returns whether
    /// anything was written. The manifest is written as its text with the changes edited in; a
    /// scene is written as the text the session holds. Nothing is written for a file that already holds these bytes.
    ///
    /// The plan: check that no file changed outside the session (`ATL-PROJECT-0009`), write
    /// every new text to a temporary file, then for each target move the old file aside and move
    /// the new one in. If anything fails the moved files are put back, the temporary files are
    /// removed, the old files are intact and the state stays unsaved.
    ///
    /// # Errors
    /// `ATL-PROJECT-0009` for an edit made outside, `ATL-PROJECT-0005` on I/O errors.
    pub fn save(&mut self) -> Result<bool> {
        let mut plan: Vec<Planned> = Vec::new();
        let hash = self.content_hash();
        if hash == self.disk.hash {
            self.saved = hash;
        } else {
            let target = self.root.join(MANIFEST_FILE);
            self.disk.check(&target, MANIFEST_FILE)?;
            plan.push(Planned {
                target,
                bytes: self.text.clone().into_bytes(),
                scene: None,
            });
        }
        let root = self.root.clone();
        for doc in self.scenes.values_mut().filter(|d| d.is_dirty()) {
            doc.check_disk(&root)?;
            plan.push(Planned {
                target: root.join(doc.path()),
                bytes: doc.text().as_bytes().to_vec(),
                scene: Some(doc.path().to_owned()),
            });
        }
        if plan.is_empty() {
            return Ok(false);
        }
        self.write_plan(&plan)?;
        for item in plan {
            match item.scene {
                None => {
                    self.disk = Stamp::of(&item.target, &item.bytes);
                    self.saved = hash;
                }
                Some(path) => {
                    if let Some(doc) = self.scenes.get_mut(&path) {
                        doc.mark_written(&root);
                    }
                }
            }
        }
        Ok(true)
    }

    fn write_plan(&self, plan: &[Planned]) -> Result<()> {
        let dir = self.root.join(STATE_DIR);
        let temp = |i: usize| dir.join(format!("save-{i}.tmp"));
        let backup = |i: usize| dir.join(format!("save-{i}.bak"));
        let remove_temps = || {
            for i in 0..plan.len() {
                let _ = std::fs::remove_file(temp(i));
            }
        };
        for (i, item) in plan.iter().enumerate() {
            if let Err(error) = self.fs.write(&temp(i), &item.bytes) {
                remove_temps();
                return Err(io_error("write", &temp(i), &error));
            }
        }
        // `moved`: the plan items whose new file is in place, and whether the old one is aside.
        let mut moved: Vec<(usize, bool)> = Vec::new();
        for (i, item) in plan.iter().enumerate() {
            let aside = item.target.exists();
            let step = if aside {
                self.fs.rename(&item.target, &backup(i))
            } else {
                Ok(())
            }
            .map_err(|e| io_error("replace", &item.target, &e));
            let step = step.and_then(|()| {
                self.fs.rename(&temp(i), &item.target).map_err(|e| {
                    if aside {
                        let _ = self.fs.rename(&backup(i), &item.target);
                    }
                    io_error("replace", &item.target, &e)
                })
            });
            if let Err(error) = step {
                let restored = moved.iter().rev().all(|&(j, had)| {
                    if had {
                        self.fs.rename(&backup(j), &plan[j].target).is_ok()
                    } else {
                        std::fs::remove_file(&plan[j].target).is_ok()
                    }
                });
                remove_temps();
                if restored {
                    for j in 0..plan.len() {
                        let _ = std::fs::remove_file(backup(j));
                    }
                }
                return Err(error);
            }
            moved.push((i, aside));
        }
        for (i, _) in &moved {
            let _ = std::fs::remove_file(backup(*i));
        }
        Ok(())
    }
}

/// One file of a save plan.
struct Planned {
    target: PathBuf,
    bytes: Vec<u8>,
    /// The scene path, or `None` for the manifest.
    scene: Option<String>,
}
