//! Live reload, the parts every host shares: the work of a reload on a background worker
//! ([`ReloadQueue`], `atlas-jobs`), taken by the host at its own frame or tick boundary, and the
//! keep-the-old-version rule ([`kept_old`]): a reload whose parse, import or compile fails
//! leaves the previous version in use and reports `ATL-ASSET-0010` naming the file and, when
//! the cause has one, the line.
//!
//! The queue starts its worker on the first [`ReloadQueue::submit`], so a host that never
//! reloads never starts a thread.

use atlas_core::{line_of, AtlasError, Diagnostic, Location, Result};
use atlas_jobs::{Background, Ticket};

use crate::errors::RELOAD_KEPT_OLD;
use crate::ProjectPath;

/// The line and column a cause names in `file`: its location when it is in that file (the
/// `err!` macro puts the engine's own source place there, which is not the user's), a `line`
/// argument or context entry, or the start of its span in `text`. A cause whose `file` is another
/// one (a shader a material uses) has no place in this one.
fn place_of(cause: &Diagnostic, file: &str, text: Option<&str>) -> Option<(u32, u32)> {
    if let Some(location) = cause.location.as_ref().filter(|l| l.file == file) {
        return Some((location.line, location.column));
    }
    let said = |name: &str| {
        let mut all = cause.args.iter().chain(&cause.context);
        all.find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    };
    if said("file").is_some_and(|other| other != file) {
        return None;
    }
    let given = said("line").and_then(|v| v.parse().ok());
    if let Some(line) = given {
        return Some((line, 0));
    }
    let (span, text) = (cause.span.as_ref()?, text?);
    let (line, column, _) = line_of(text, span.start);
    Some((
        u32::try_from(line).unwrap_or(u32::MAX),
        u32::try_from(column).unwrap_or(u32::MAX),
    ))
}

/// `ATL-ASSET-0010`: reloading `file` failed because of `cause`, so the previous version stays.
/// The message names the file and the line of the cause (`scripts/mover.as:3`) when it has one
/// (a location, a `line` entry, or a span into `text`, the new text that was refused); the
/// diagnostic's location is that place and the cause is kept as its first cause.
#[must_use]
pub fn kept_old(file: &str, text: Option<&str>, cause: &AtlasError) -> AtlasError {
    let inner = cause.to_diagnostic();
    let at = place_of(&inner, file, text);
    let place = at.map_or_else(|| file.to_owned(), |(l, _)| format!("{file}:{l}"));
    let reason = format!("{} {}", inner.code, inner.message);
    let (line, column) = at.unwrap_or((0, 0));
    let d = Diagnostic::new(
        &RELOAD_KEPT_OLD,
        &[("place", place), ("reason", reason.clone())],
    )
    .with_cause(reason)
    .with_subject(format!("file:{file}"))
    .at(Location::new(file, line, column));
    AtlasError::coded(d)
}

/// Reload work queued on a background worker, taken when finished.
pub struct ReloadQueue<T> {
    lane: Option<Background>,
    jobs: Vec<(ProjectPath, Ticket<T>)>,
}

impl<T> std::fmt::Debug for ReloadQueue<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReloadQueue")
            .field("started", &self.lane.is_some())
            .field("pending", &self.jobs.len())
            .finish()
    }
}

impl<T> Default for ReloadQueue<T> {
    fn default() -> Self {
        Self {
            lane: None,
            jobs: Vec::new(),
        }
    }
}

impl<T: Send + 'static> ReloadQueue<T> {
    /// An empty queue; no thread runs until the first submit.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues `job`, the reload of `path`.
    ///
    /// # Errors
    /// The worker thread cannot be started.
    pub fn submit(
        &mut self,
        path: ProjectPath,
        job: impl FnOnce() -> T + Send + 'static,
    ) -> Result<()> {
        let lane = match &mut self.lane {
            Some(lane) => lane,
            empty => empty.insert(Background::new(1)?),
        };
        self.jobs.push((path, lane.submit(job)));
        Ok(())
    }

    /// The reloads that finished, in the order they were submitted; the others stay queued.
    /// It never waits.
    pub fn ready(&mut self) -> Vec<(ProjectPath, Result<T>)> {
        if self.jobs.iter().all(|(_, t)| !t.is_done()) {
            return Vec::new();
        }
        let (done, running): (Vec<_>, Vec<_>) = std::mem::take(&mut self.jobs)
            .into_iter()
            .partition(|(_, t)| t.is_done());
        self.jobs = running;
        done.into_iter().map(|(p, t)| (p, t.wait())).collect()
    }

    /// Every queued reload, waiting for those still running (a headless host, a test).
    pub fn wait(&mut self) -> Vec<(ProjectPath, Result<T>)> {
        std::mem::take(&mut self.jobs)
            .into_iter()
            .map(|(p, t)| (p, t.wait()))
            .collect()
    }

    /// Reloads queued and not yet taken.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.jobs.len()
    }

    /// Whether the worker was started.
    #[must_use]
    pub fn started(&self) -> bool {
        self.lane.is_some()
    }
}

#[cfg(test)]
#[path = "reload_tests.rs"]
mod tests;
