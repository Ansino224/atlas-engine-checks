//! The shell's side of history: the journal and autosave started with a project, fed once per
//! frame with the input time, restarted by Save; the recovery offer at open; saving and restoring
//! versions.

use std::path::{Path, PathBuf};
use std::time::Duration;

use atlas_core::err;
use atlas_reflect::Value;

use super::Studio;
use crate::errors::RECOVERY_DAMAGED;
use crate::history::{settings, versions, History, Recovery};
use crate::panel::{arg_text, Diagnostic};

/// The name of the version taken before recovered work is written into the files.
const BEFORE_RECOVERY: &str = "State before recovery"; // fixed: the name the design gives automatic versions

impl Studio {
    /// Starts history for the project just opened at `dir`: the settings of its layers, the
    /// recovery offer when the last session left unsaved work, else a new journal.
    pub(super) fn start_history(&mut self, dir: &Path) {
        let (settings, problem) = settings::load(dir);
        if let Some(e) = problem {
            self.shared.report(Diagnostic::of(&e, None));
        }
        *self.shared.recovery = None;
        self.shared.history = None;
        match History::open(dir, settings.clone()) {
            Ok((history, recovery)) => {
                self.shared.history = Some(history);
                match recovery {
                    Some(r) => *self.shared.recovery = Some(r),
                    None => self.begin_history(),
                }
            }
            Err(e) => {
                // The work left behind cannot be read: it is kept until Discard.
                self.shared.report(Diagnostic::of(&e, None));
                if let Ok(history) = History::open_without_recovery(dir, settings) {
                    self.shared.history = Some(history);
                }
                *self.shared.recovery = Some(Recovery {
                    documents: std::collections::BTreeMap::default(),
                    records: 0,
                    stopped: Some(e.to_string()),
                    lost_bytes: 0,
                });
            }
        }
        self.refresh_versions();
    }

    fn begin_history(&mut self) {
        let (Some(history), Some(project)) =
            (self.shared.history.as_mut(), self.shared.project.as_ref())
        else {
            return;
        };
        if let Err(e) = history.begin(project) {
            self.shared.report(Diagnostic::of(&e, None));
            self.shared.history = None;
        }
    }

    /// One frame of history: journal the change of the scene, then flush or photograph when
    /// due. A disk failure is reported once and turns autosave off for the session.
    pub(super) fn history_frame(&mut self, dt: Duration) {
        let (Some(history), Some(project)) =
            (self.shared.history.as_mut(), self.shared.project.as_ref())
        else {
            return;
        };
        let result = history
            .observe(project)
            .and_then(|_| history.tick(dt, project));
        match result {
            Ok(due) if due.photo => self.marks.autosaved(self.time_ms),
            Ok(_) => {}
            Err(e) => {
                self.shared.report(Diagnostic::of(&e, None));
                self.shared.history = None;
            }
        }
    }

    /// The project was saved: autosave starts again from the saved files.
    pub(super) fn history_saved(&mut self) {
        if self.shared.recovery.is_none() {
            self.begin_history();
        }
    }

    /// Ends history cleanly when nothing is unsaved or the person chose to `discard` it (else
    /// unsaved work stays recoverable).
    pub(super) fn end_history(&mut self, discard: bool) {
        let dirty = self
            .shared
            .project
            .as_ref()
            .is_some_and(crate::project::Project::is_dirty);
        if let Some(mut history) = self.shared.history.take() {
            if (!dirty || discard) && self.shared.recovery.is_none() {
                if let Err(e) = history.end() {
                    self.shared.report(Diagnostic::of(&e, None));
                }
            }
        }
    }

    fn root(&self) -> Option<PathBuf> {
        self.shared
            .project
            .as_ref()
            .and_then(|p| p.root().map(Path::to_path_buf))
    }

    fn reopen(&mut self, dir: &Path) {
        self.shared.history = None;
        *self.shared.project = None;
        if let Err(e) = self.open(dir) {
            self.shared.report(Diagnostic::of(&e, None));
        }
    }

    /// Recover: the saved files become a version of their own, then the recovered texts are
    /// written into the files and the project opens again (the person still decides when to
    /// save; the files hold the recovered work, the version holds what was saved).
    pub(super) fn recover(&mut self) {
        let (Some(recovery), Some(root)) = (Option::clone(&self.shared.recovery), self.root())
        else {
            return;
        };
        if recovery.documents.is_empty() {
            let reason = recovery
                .stopped
                .unwrap_or_else(|| "nothing was rebuilt".to_owned());
            let e = err!(RECOVERY_DAMAGED, reason = reason);
            self.shared.report(Diagnostic::of(&e, None));
            return;
        }
        if let Err(e) = versions::save(&root, BEFORE_RECOVERY, *self.shared.clock_s) {
            self.shared.report(Diagnostic::of(&e, None));
            return;
        }
        // The session releases its lock before the files change under it.
        self.shared.history = None;
        *self.shared.project = None;
        for (path, text) in &recovery.documents {
            if let Err(e) = atlas_core::fs::write_atomically(&root.join(path), text.as_bytes()) {
                let e = err!(RECOVERY_DAMAGED, reason = format!("{path}: {}", e.kind()));
                self.shared.report(Diagnostic::of(&e, None));
            }
        }
        if let Some(why) = &recovery.stopped {
            let e = err!(RECOVERY_DAMAGED, reason = why.clone());
            self.shared.report(Diagnostic::of(&e, None));
        }
        self.reopen(&root);
    }

    /// Discard: the work found is removed and a new journal starts.
    pub(super) fn discard_recovery(&mut self) {
        *self.shared.recovery = None;
        self.begin_history();
    }

    pub(super) fn refresh_versions(&mut self) {
        *self.shared.versions = self
            .root()
            .and_then(|root| versions::list(&root).ok())
            .unwrap_or_default();
    }

    /// Save Version: saves the project when it has unsaved changes, then a version of its files.
    pub(super) fn save_version(&mut self) {
        let Some(root) = self.root() else { return };
        if self
            .shared
            .project
            .as_ref()
            .is_some_and(crate::project::Project::is_dirty)
        {
            self.save();
        }
        let name = format!("Version {}", self.shared.versions.len() + 1);
        if let Err(e) = versions::save(&root, &name, *self.shared.clock_s) {
            self.shared.report(Diagnostic::of(&e, None));
        }
        self.refresh_versions();
    }

    /// Restore `{version}`: the first call arms it, a second call with the same version restores
    /// it (refused while the project has unsaved changes).
    pub(super) fn restore_version(&mut self, args: &Value) {
        let Some(id) = arg_text(args, "version") else {
            return;
        };
        if self.shared.armed_restore.as_deref() != Some(id.as_str()) {
            *self.shared.armed_restore = Some(id);
            return;
        }
        *self.shared.armed_restore = None;
        let Some(root) = self.root() else { return };
        let dirty = self
            .shared
            .project
            .as_ref()
            .is_some_and(crate::project::Project::is_dirty);
        if let Err(e) = versions::check_restorable(dirty) {
            self.shared.report(Diagnostic::of(&e, None));
            return;
        }
        self.end_history(false);
        *self.shared.project = None;
        if let Err(e) = versions::restore(&root, &id, *self.shared.clock_s) {
            self.shared.report(Diagnostic::of(&e, None));
        }
        self.reopen(&root);
    }
}
