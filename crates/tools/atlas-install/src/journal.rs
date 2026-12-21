//! The update journal `update/journal.atl` (INS-9, section 7.4 of the beta installer design): the
//! step an update or a rollback is at, written before the step begins, so the next run can finish
//! or undo what a killed one left. It also names the old Hub program an install had to set aside
//! because it was running (section 7.5); that file and no other is removed later.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use atlas_core::Result;
use atlas_reflect::Value;

use crate::channel::ChannelEntry;
use crate::doc::{bad, object, read, read_doc, text, write};
use crate::manifest::{hex, unhex, version_ok};
use crate::sentinel::{io_error, write_atomic};

/// The journal's path under the install folder.
pub(crate) const JOURNAL_FILE: &str = "update/journal.atl"; // fixed: design section 7.4
/// The journal's format version (`docs/reference/formats.toml`, `update_journal`).
pub(crate) const JOURNAL_VERSION: u32 = 1; // fixed: format version, raised with a fixture and a migration
const DOC_TYPE: &str = "update_journal"; // fixed: the format's document type
/// The one place a running Hub's program is moved to, under the install folder.
const ASIDE_FILE: &str = "update/atlas-hub.old.exe"; // fixed: in the folder of work in progress, design section 3

/// The step a run is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    /// The payload is being fetched; nothing installed changed.
    Download,
    /// The payload is whole and checked; the release is being installed and made the default.
    Apply,
    /// The release is being made the default again.
    Rollback,
    /// Nothing is under way; the old Hub is still to be removed.
    Done,
}

impl Stage {
    const NAMES: [(Self, &'static str); 4] = [
        (Self::Download, "download"),
        (Self::Apply, "apply"),
        (Self::Rollback, "rollback"),
        (Self::Done, "done"),
    ];
}

/// What the journal records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Journal {
    /// The step.
    pub(crate) stage: Stage,
    /// The release the run makes the default.
    pub(crate) version: String,
    /// The payload's size, 0 when there is none.
    pub(crate) size: u64,
    /// The payload's SHA-256, zeros when there is none.
    pub(crate) sha256: [u8; 32],
    /// The SHA-256 of its `release.atl`, zeros when there is none.
    pub(crate) release_sha256: [u8; 32],
    /// Whether the old Hub program was, or is about to be, set aside.
    pub(crate) aside: bool,
}

/// Where the Hub's program of the install in `root` is set aside.
pub(crate) fn aside_path(root: &Path) -> PathBuf {
    root.join(ASIDE_FILE)
}

impl Journal {
    /// A journal at `stage` for `version`, with no payload.
    pub(crate) fn new(stage: Stage, version: &str) -> Self {
        Self {
            stage,
            version: version.to_owned(),
            size: 0,
            sha256: [0; 32],
            release_sha256: [0; 32],
            aside: false,
        }
    }

    /// The journal of fetching the release `entry`.
    pub(crate) fn fetching(entry: &ChannelEntry) -> Self {
        Self {
            size: entry.size,
            sha256: entry.sha256,
            release_sha256: entry.release_sha256,
            ..Self::new(Stage::Download, &entry.version)
        }
    }

    /// Reads a journal.
    ///
    /// # Errors
    /// A format error, or `ATL-INSTALL-0001`.
    pub(crate) fn parse(file: &str, source: &str) -> Result<Self> {
        let keys = [
            "step",
            "version",
            "size",
            "sha256",
            "release_sha256",
            "aside",
        ];
        let mut fields = read(file, source, DOC_TYPE, JOURNAL_VERSION, &keys)?;
        let step = fields.text("step")?;
        let Some((stage, _)) = Stage::NAMES.into_iter().find(|(_, name)| *name == step) else {
            return Err(bad(file, "`step` is not a step of an update"));
        };
        let version = fields.text("version")?;
        if !version_ok(&version) {
            return Err(bad(file, "`version` is not a release version"));
        }
        let aside = fields.text("aside")?;
        if !aside.is_empty() && aside != ASIDE_FILE {
            return Err(bad(file, "`aside` is not where a Hub is set aside"));
        }
        Ok(Self {
            stage,
            version,
            size: fields.number("size")?,
            sha256: unhex(file, &fields.text("sha256")?)?,
            release_sha256: unhex(file, &fields.text("release_sha256")?)?,
            aside: !aside.is_empty(),
        })
    }

    /// The canonical text.
    ///
    /// # Errors
    /// A format error.
    pub(crate) fn to_text(&self) -> Result<String> {
        let step = Stage::NAMES.iter().find(|(stage, _)| *stage == self.stage);
        write(
            DOC_TYPE,
            JOURNAL_VERSION,
            object(vec![
                ("step", text(step.map_or("", |(_, name)| name))),
                ("version", text(&self.version)),
                ("size", Value::UInt(self.size)),
                ("sha256", text(&hex(&self.sha256))),
                ("release_sha256", text(&hex(&self.release_sha256))),
                ("aside", text(if self.aside { ASIDE_FILE } else { "" })),
            ]),
        )
    }

    /// The journal of the install in `root`, if there is one.
    ///
    /// # Errors
    /// As [`Journal::parse`], or `ATL-INSTALL-0007`.
    pub(crate) fn read(root: &Path) -> Result<Option<Self>> {
        read_doc(root, JOURNAL_FILE, Self::parse)
    }

    /// Writes the journal of the install in `root`, whole or not at all.
    ///
    /// # Errors
    /// `ATL-INSTALL-0007`.
    pub(crate) fn write(&self, root: &Path) -> Result<()> {
        write_atomic(&root.join(JOURNAL_FILE), &self.to_text()?)
    }
}

/// Removes the file at `path`, if it is there.
pub(crate) fn remove_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(io_error("remove", path, &error)),
        _ => Ok(()),
    }
}

/// Ends the run the journal of the install in `root` names: without an old Hub set aside the
/// journal goes, with one that still runs it stays to name it.
///
/// # Errors
/// `ATL-INSTALL-0007`.
pub(crate) fn close(root: &Path) -> Result<()> {
    let Some(journal) = Journal::read(root).unwrap_or_default() else {
        return remove_file(&root.join(JOURNAL_FILE));
    };
    if journal.aside && remove_file(&aside_path(root)).is_err() {
        return Journal {
            aside: true,
            ..Journal::new(Stage::Done, &journal.version)
        }
        .write(root);
    }
    remove_file(&root.join(JOURNAL_FILE))
}
