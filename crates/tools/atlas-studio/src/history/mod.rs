//! History in the Studio session: the edit journal, autosave and crash recovery of
//! `atlas-history`, wired to the open project. Design
//! [studio-history-and-autosave](../../../../../docs/design/studio/studio-history-and-autosave.md)
//! sections 3.1 to 3.3.
//!
//! - Every top-level change of the open scene (a command of the Studio person or of an agent,
//!   undo and redo included) is one journal record: the actors and commands from the change
//!   stream and the text splice with the hash of the result ([`record`]).
//! - The journal is flushed and the unsaved documents are photographed on the schedule of
//!   [`schedule`], by input time, with the settings of [`settings`]. Nothing is written to the
//!   project files: autosave lives in `.atlas/history/autosave`.
//! - On open, work left by a session that did not end cleanly is rebuilt and offered when it
//!   differs from the saved files ([`recovery`]); Save and a clean close end the session.

pub mod record;
pub mod recovery;
pub mod schedule;
pub mod settings;
pub mod versions;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use atlas_core::Result;
use atlas_history::Autosave;

use crate::project::Project;
use record::{EditRecord, Entry};
pub use recovery::Recovery;
use schedule::{Due, Schedule};
use settings::AutosaveSettings;

/// The journal and autosave of one open project.
pub struct History {
    autosave: Autosave,
    schedule: Schedule,
    settings: AutosaveSettings,
    base: BTreeMap<String, (u64, String)>,
    active: bool,
}

impl std::fmt::Debug for History {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("History")
            .field("settings", &self.settings)
            .field("active", &self.active)
            .finish_non_exhaustive()
    }
}

impl History {
    /// Opens the autosave of the project at `root` and rebuilds what the last session left, if
    /// anything differs from the saved files. The session is not begun yet: [`History::begin`]
    /// after the recovery is decided (beginning replaces the journal).
    ///
    /// # Errors
    /// `ATL-HIST-0006` when the autosave folder cannot be used; `ATL-STUDIO-0002` when the work
    /// left behind cannot be read.
    pub fn open(root: &Path, settings: AutosaveSettings) -> Result<(Self, Option<Recovery>)> {
        let autosave = Autosave::open(root, settings.ring)?;
        let found = autosave.recoverable()?;
        let saved = |path: &str| std::fs::read_to_string(root.join(path)).ok();
        let recovery = match &found {
            Some(found) => recovery::rebuild(found, &saved)?,
            None => None,
        };
        Ok((
            Self {
                autosave,
                schedule: Schedule::default(),
                settings,
                base: BTreeMap::new(),
                active: false,
            },
            recovery,
        ))
    }

    /// Opens the autosave without reading what the last session left (it is unreadable and
    /// waits for Discard).
    ///
    /// # Errors
    /// `ATL-HIST-0006` when the autosave folder cannot be used.
    pub fn open_without_recovery(root: &Path, settings: AutosaveSettings) -> Result<Self> {
        Ok(Self {
            autosave: Autosave::open(root, settings.ring)?,
            schedule: Schedule::default(),
            settings,
            base: BTreeMap::new(),
            active: false,
        })
    }

    /// The settings in use.
    #[must_use]
    pub fn settings(&self) -> &AutosaveSettings {
        &self.settings
    }

    /// Starts the session: the open-session marker, a new journal, and the current text of the
    /// open scene as the base of the next record. Work of an earlier session is dropped.
    ///
    /// # Errors
    /// `ATL-HIST-0006` when the disk fails.
    pub fn begin(&mut self, project: &Project) -> Result<()> {
        self.autosave.end_session()?;
        self.autosave.begin_session()?;
        self.schedule.reset();
        self.base.clear();
        if let Some(scene) = project.scene() {
            self.base.insert(
                scene.path().to_owned(),
                (scene.revision(), scene.text().to_owned()),
            );
        }
        self.active = true;
        Ok(())
    }

    /// Journals the change of the open scene since the last record, if any: one record with the
    /// actors and commands of the change stream. `true` when a record was written.
    ///
    /// # Errors
    /// `ATL-HIST-0006` when the journal cannot be written.
    pub fn observe(&mut self, project: &Project) -> Result<bool> {
        if !self.active {
            return Ok(false);
        }
        let Some(scene) = project.scene() else {
            return Ok(false);
        };
        let (seen, old) = self
            .base
            .get(scene.path())
            .map_or((None, ""), |(rev, text)| (Some(*rev), text.as_str()));
        // The text changes only with the revision: an idle frame compares no text (AP-01).
        if seen == Some(scene.revision()) || old == scene.text() {
            return Ok(false);
        }
        let seen = seen.unwrap_or(0);
        let entries = scene
            .changes_since(seen)
            .map(|changes| {
                changes
                    .iter()
                    .map(|c| Entry {
                        actor: c.actor.clone(),
                        command: c.command.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let record =
            EditRecord::between(scene.path(), scene.revision(), entries, old, scene.text());
        self.autosave.record_edit(&record.encode())?;
        self.base.insert(
            scene.path().to_owned(),
            (scene.revision(), scene.text().to_owned()),
        );
        self.schedule.edited();
        Ok(true)
    }

    /// `dt` of input time passed: flushes the journal or photographs the unsaved documents when
    /// due. Returns what was done.
    ///
    /// # Errors
    /// `ATL-HIST-*` when the disk fails.
    pub fn tick(&mut self, dt: Duration, project: &Project) -> Result<Due> {
        if !self.active {
            return Ok(Due::default());
        }
        let due = self.schedule.advance(dt, &self.settings);
        if due.photo {
            let mut documents = BTreeMap::new();
            if let Some(scene) = project.scene().filter(|s| s.is_dirty()) {
                documents.insert(scene.path().to_owned(), scene.text().as_bytes().to_vec());
            }
            self.autosave.photo(&documents)?;
        } else if due.flush {
            self.autosave.flush()?;
        }
        Ok(due)
    }

    /// The project was saved: what autosave kept is in the files now, so the session starts
    /// again from the saved state.
    ///
    /// # Errors
    /// `ATL-HIST-0006` when the disk fails.
    pub fn saved(&mut self, project: &Project) -> Result<()> {
        self.begin(project)
    }

    /// Ends the session cleanly (the project closes): everything autosave kept is removed.
    ///
    /// # Errors
    /// `ATL-HIST-0006` when the disk fails.
    pub fn end(&mut self) -> Result<()> {
        self.active = false;
        self.autosave.end_session()
    }

    /// Flushes the journal now (the crash handler's job, and before a run starts).
    ///
    /// # Errors
    /// `ATL-HIST-0006` when the disk fails.
    pub fn flush(&mut self) -> Result<()> {
        self.autosave.flush()
    }
}
