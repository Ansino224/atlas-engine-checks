//! The change stream of an open scene: one record per applied change, numbered by the revision
//! of the scene, kept in a bounded in-memory log, and handed to listeners. The records are a
//! pure function of the command sequence (no clock, no randomness).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use atlas_core::{err, Result};

use crate::errors::{BAD_SCENE_EDIT, REVISION_TOO_OLD};

/// Most records one scene keeps; older ones are dropped and `since` before them is refused.
pub(crate) const LOG_KEPT: usize = 16_384; // fixed: bounds the memory of a long session

/// What a change was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    /// Entities were added (create, duplicate).
    Created,
    /// Entities were removed.
    Deleted,
    /// An entity was renamed.
    Renamed,
    /// An entity changed parent.
    Reparented,
    /// A field or a component of an entity changed.
    ComponentChanged,
    /// An entity changed place among its siblings.
    Moved,
    /// A step was taken back.
    Undone,
    /// An undone step was applied again.
    Redone,
    /// The file was reloaded from disk (reserved: no command reloads yet, L-project-10).
    ExternalReload,
}

impl ChangeKind {
    /// The name used in results.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Deleted => "deleted",
            Self::Renamed => "renamed",
            Self::Reparented => "reparented",
            Self::ComponentChanged => "component-changed",
            Self::Moved => "moved",
            Self::Undone => "undone",
            Self::Redone => "redone",
            Self::ExternalReload => "external-reload",
        }
    }
}

/// One applied change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The revision of the scene this change produced (gapless, from 1).
    pub revision: u64,
    /// The scene.
    pub scene: String,
    /// Who made it, as `kind:id`.
    pub actor: String,
    /// The command (`scene.entity.rename`, ...).
    pub command: String,
    /// What it was.
    pub kind: ChangeKind,
    /// The entities it is about.
    pub ids: Vec<String>,
    /// The entities that exist after the change and not before.
    pub added: Vec<String>,
    /// The entities that existed before the change and not after.
    pub removed: Vec<String>,
}

/// Receives each change after it is applied, in order, under the session lock. A transport that
/// pushes (the Studio host, a proxy) implements it; the record is owned, nothing is shared.
pub trait ChangeListener: Send {
    /// Called once per applied change.
    fn on_change(&mut self, change: Change);
}

/// The revision notice a host pushes to a view of the project (the Studio): a listener that
/// keeps only the number of changes applied since the view last took them, so the view knows
/// that something changed without asking the session every frame (audit AP-01). Clones share
/// one count: subscribe one clone with [`crate::ProjectHost::subscribe`], keep the other.
#[derive(Clone, Debug, Default)]
pub struct RevisionNotice(Arc<AtomicU64>);

impl RevisionNotice {
    /// A notice with nothing pending.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The changes pushed since the last call, and none pending after it.
    #[must_use]
    pub fn take(&self) -> u64 {
        self.0.swap(0, Ordering::AcqRel)
    }
}

impl ChangeListener for RevisionNotice {
    fn on_change(&mut self, _change: Change) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}

/// What an edit tells the scene about itself when it is committed.
pub(crate) struct Note {
    pub(crate) actor: String,
    pub(crate) command: String,
    pub(crate) kind: ChangeKind,
    pub(crate) ids: Vec<String>,
}

/// The bounded log of one scene.
#[derive(Debug)]
pub(crate) struct ChangeLog {
    records: VecDeque<Change>,
    keep: usize,
}

impl Default for ChangeLog {
    fn default() -> Self {
        Self {
            records: VecDeque::new(),
            keep: LOG_KEPT,
        }
    }
}

impl ChangeLog {
    pub(crate) fn set_keep(&mut self, keep: usize) {
        self.keep = keep.max(1);
        self.trim();
    }

    fn trim(&mut self) {
        let excess = self.records.len().saturating_sub(self.keep);
        self.records.drain(..excess);
    }

    pub(crate) fn push(&mut self, change: Change) {
        self.records.push_back(change);
        self.trim();
    }

    /// The records after revision `since`.
    ///
    /// # Errors
    /// `ATL-PROJECT-0017` when `since` is before the oldest kept record, `ATL-PROJECT-0014` when
    /// it is after `current`.
    pub(crate) fn since(&self, scene: &str, since: u64, current: u64) -> Result<Vec<&Change>> {
        if since > current {
            return Err(err!(
                BAD_SCENE_EDIT,
                reason = format!("`since` {since} is after the scene revision {current}")
            ));
        }
        let Some(first) = self.records.front() else {
            return Ok(Vec::new());
        };
        let oldest = first.revision;
        if since + 1 < oldest {
            return Err(err!(
                REVISION_TOO_OLD,
                scene = scene,
                since = since,
                oldest = oldest
            ));
        }
        // Revisions are gapless, so the records after `since` start at a fixed offset.
        let skip = usize::try_from(since + 1 - oldest).unwrap_or(usize::MAX);
        Ok(self.records.iter().skip(skip).collect())
    }
}
