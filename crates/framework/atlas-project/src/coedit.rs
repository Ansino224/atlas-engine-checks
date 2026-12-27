//! The state of co-editing that belongs to the host of one project: who is calling, the host
//! clock, the claims, the listeners of the change stream and the redo stacks of the actors.
//! None of it is part of a scene text; everything is per host, nothing is global.

use std::collections::BTreeMap;

use atlas_command::{Actor, ActorKind};
use atlas_core::{err, Result};

use crate::changes::{Change, ChangeKind, ChangeListener, Note};
use crate::claims::Claims;
use crate::commands::ProjectHost;
use crate::errors::{BAD_SCENE_EDIT, NOT_OPEN, STALE_REVISION, UNDO_CONFLICT};
use crate::scene::{Index, SceneDoc};
use crate::splice::Splice;

/// Redo steps kept per actor.
const REDO_KEPT: usize = 256; // fixed: bounds the memory of a long session

/// An undone step that can be applied again.
#[derive(Clone)]
pub(crate) struct RedoEntry {
    pub(crate) call: u64,
    pub(crate) scene: String,
    pub(crate) splice: Splice,
    pub(crate) command: String,
    pub(crate) ids: Vec<String>,
    pub(crate) touched: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Coedit {
    pub(crate) actor: Option<Actor>,
    pub(crate) now: u64,
    pub(crate) call: u64,
    pub(crate) edit_call: u64,
    pub(crate) claims: Claims,
    listeners: Vec<(u64, Box<dyn ChangeListener>)>,
    next_listener: u64,
    pub(crate) redo: BTreeMap<Actor, Vec<RedoEntry>>,
    pub(crate) seq: u64,
    pub(crate) last: Option<Change>,
    /// Scene texts as an undo or redo being probed would leave them; emptied by every call.
    pub(crate) trial: BTreeMap<String, (String, Index)>,
    /// The scene revision each actor last read, by scene (the agents' default `expect_rev`).
    seen: BTreeMap<(Actor, String), u64>,
    /// Whether an agent's write without `expect_rev` is held to its last read.
    expect_rev_default: bool,
}

impl Coedit {
    /// The caller of the command being run (an anonymous agent before any call was announced).
    pub(crate) fn caller(&self) -> Result<Actor> {
        self.actor
            .clone()
            .map_or_else(|| Actor::agent("unknown"), Ok)
    }

    /// Hands a change to every listener, in the order they subscribed.
    pub(crate) fn publish(&mut self, change: Option<Change>) {
        let Some(change) = change else { return };
        for (_, listener) in &mut self.listeners {
            listener.on_change(change.clone());
        }
        self.seq += 1;
        self.last = Some(change);
    }

    /// Records that the caller knows `scene` up to `revision` (a read, or an accepted
    /// `expect_rev`); a lower revision than one already known changes nothing.
    pub(crate) fn saw(&mut self, scene: &str, revision: u64) {
        if let Some(actor) = &self.actor {
            let known = self
                .seen
                .entry((actor.clone(), scene.to_owned()))
                .or_default();
            *known = (*known).max(revision);
        }
    }

    /// Forgets every read of `scene` and what was undone in it (it was closed: its revisions start
    /// again at the next open).
    pub(crate) fn forget(&mut self, scene: &str) {
        self.seen.retain(|(_, s), _| s != scene);
        for stack in self.redo.values_mut() {
            stack.retain(|step| step.scene != scene);
        }
    }

    /// Refuses a write whose `targets` changed after the revision the caller read (design 7.2
    /// rules 3 and 4). With `expect` given, every change after it counts. Without it, an agent
    /// of a host with the default on is held to its last read of the scene and only the changes
    /// of other actors count; a person, or an agent that has not read the scene, is not checked.
    ///
    /// # Errors
    /// `ATL-COLLAB-0002` naming the first changed target, `ATL-PROJECT-0014` for an `expect`
    /// after the current revision.
    pub(crate) fn check_revision(
        &self,
        actor: &Actor,
        doc: &SceneDoc,
        expect: Option<u64>,
        targets: &[String],
    ) -> Result<()> {
        let current = doc.revision();
        let (since, own) = match expect {
            Some(rev) if rev > current => {
                return Err(err!(
                    BAD_SCENE_EDIT,
                    reason = format!("`expect_rev` {rev} is after the scene revision {current}")
                ))
            }
            Some(rev) => (rev, None),
            None if self.expect_rev_default && actor.kind() == ActorKind::Agent => {
                match self.seen.get(&(actor.clone(), doc.path().to_owned())) {
                    Some(rev) => (*rev, Some(actor.to_string())),
                    None => return Ok(()),
                }
            }
            None => return Ok(()),
        };
        let stale = |id: &str, changed: u64| {
            err!(
                STALE_REVISION,
                id = id,
                changed = changed,
                expected = since,
                current = current
            )
        };
        // A log that no longer reaches back proves nothing: the caller reads again.
        let Ok(changes) = doc.changes_since(since) else {
            let first = targets.first().map_or(doc.path(), String::as_str);
            return Err(stale(first, current));
        };
        for change in changes {
            if own.as_deref() == Some(change.actor.as_str()) {
                continue;
            }
            // `ids` names every entity a record added or removed too (a law of the property test).
            if let Some(id) = targets.iter().find(|id| change.ids.contains(id)) {
                return Err(stale(id, change.revision));
            }
        }
        Ok(())
    }

    pub(crate) fn push_redo(&mut self, actor: &Actor, entry: RedoEntry) {
        let stack = self.redo.entry(actor.clone()).or_default();
        stack.push(entry);
        if stack.len() > REDO_KEPT {
            stack.remove(0);
        }
    }
}

/// The hook the registry calls before every run, batch and undo.
pub(crate) fn begin_call(host: &mut ProjectHost, actor: &Actor) {
    host.co.actor = Some(actor.clone());
    host.co.call += 1;
    host.co.trial.clear();
}

impl ProjectHost {
    /// Sets the host clock, in milliseconds. The library never reads a wall clock: the owner of
    /// the host (the Studio, the MCP server, a test) feeds it, and claims expire by it.
    pub fn set_time(&mut self, now: u64) {
        self.co.now = now;
    }

    /// Holds every agent's scene write without `expect_rev` to the revision of the agent's last
    /// read of that scene (design co-editing-with-agents 7.2 rule 3: MCP agent sessions send it by
    /// default). Off by default; the MCP server turns it on. The person is never held to it.
    pub fn set_expect_rev_default(&mut self, on: bool) {
        self.co.expect_rev_default = on;
    }

    /// The host clock.
    #[must_use]
    pub fn now(&self) -> u64 {
        self.co.now
    }

    /// Subscribes a listener of the change stream; returns the id to unsubscribe with.
    pub fn subscribe(&mut self, listener: Box<dyn ChangeListener>) -> u64 {
        self.co.next_listener += 1;
        let id = self.co.next_listener;
        self.co.listeners.push((id, listener));
        id
    }

    /// Removes a listener; `false` if the id is not subscribed.
    pub fn unsubscribe(&mut self, id: u64) -> bool {
        let before = self.co.listeners.len();
        self.co.listeners.retain(|(n, _)| *n != id);
        self.co.listeners.len() != before
    }

    /// Forgets what `actor`, who will not call again, undid and read; its claims end in time.
    pub fn forget_actor(&mut self, actor: &Actor) {
        self.co.redo.remove(actor);
        self.co.seen.retain(|(who, _), _| who != actor);
    }

    /// The latest change of any scene and a counter that grows with every change.
    #[must_use]
    pub fn last_change(&self) -> (u64, Option<&Change>) {
        (self.co.seq, self.co.last.as_ref())
    }

    /// The text of `scene` with `splice` taken back, as the current actor: the file is checked,
    /// then the claims over `touched`, then the place of the splice. With `on_trial` the start is
    /// the trial copy left by the probes before this one, else the open document.
    fn taken_back(
        &mut self,
        scene: &str,
        splice: &Splice,
        touched: &[String],
        on_trial: bool,
    ) -> Result<String> {
        let actor = self.co.caller()?;
        let session = self.session.as_mut().ok_or_else(|| err!(NOT_OPEN))?;
        let doc = session.scene_checked(scene)?;
        let (text, index) = match self.co.trial.get(scene).filter(|_| on_trial) {
            Some((text, index)) => (text.as_str(), index),
            None => (doc.text(), &doc.index),
        };
        self.co
            .claims
            .check(&actor, self.co.now, (scene, index), touched)?;
        splice
            .undo(text)
            .ok_or_else(|| err!(UNDO_CONFLICT, scene = scene))
    }

    /// Whether [`ProjectHost::apply_splice`] would be refused, without changing the scene: the
    /// result is kept as the trial copy, so the next probe of the same call builds on it.
    ///
    /// # Errors
    /// The errors `apply_splice` would give.
    pub(crate) fn probe_splice(
        &mut self,
        scene: &str,
        splice: &Splice,
        touched: &[String],
    ) -> Result<()> {
        let text = self.taken_back(scene, splice, touched, true)?;
        let limits = self
            .session
            .as_ref()
            .map_or_else(atlas_format::Limits::project, |s| s.limits);
        let index =
            Index::parse(scene, &text, &limits).map_err(|_| err!(UNDO_CONFLICT, scene = scene))?;
        self.co.trial.insert(scene.to_owned(), (text, index));
        Ok(())
    }

    /// Takes one step of a scene back (or forward) by its splice, as the current actor: checks
    /// the claims over `touched`, records the change and tells the listeners. Returns the splice
    /// that reverses what was done.
    ///
    /// # Errors
    /// `ATL-PROJECT-0018` for a foreign claim, `0015` when the place was edited afterwards, and
    /// the errors of a checked scene read.
    pub(crate) fn apply_splice(
        &mut self,
        scene: &str,
        splice: &Splice,
        step: &RedoEntry,
        kind: ChangeKind,
    ) -> Result<Splice> {
        let actor = self.co.caller()?;
        let text = self.taken_back(scene, splice, &step.touched, false)?;
        let session = self.session.as_mut().ok_or_else(|| err!(NOT_OPEN))?;
        let doc = session.scene_checked(scene)?;
        let conflict = || err!(UNDO_CONFLICT, scene = scene);
        let way_back = Splice::between(doc.text(), &text);
        let note = Note {
            actor: actor.to_string(),
            command: step.command.clone(),
            kind,
            ids: step.ids.clone(),
        };
        let (_, change) = doc.commit(text, note).map_err(|_| conflict())?;
        self.co.publish(change);
        Ok(way_back)
    }

    /// Undoes an edit of this actor (the inverse of a scene command).
    pub(crate) fn undo_edit(
        &mut self,
        scene: &str,
        splice: &Splice,
        step: RedoEntry,
    ) -> Result<()> {
        let rollback = self.co.edit_call == self.co.call;
        let way_back = self.apply_splice(scene, splice, &step, ChangeKind::Undone)?;
        if !rollback {
            let actor = self.co.caller()?;
            let call = self.co.call;
            self.co.push_redo(
                &actor,
                RedoEntry {
                    call,
                    scene: scene.to_owned(),
                    splice: way_back,
                    ..step
                },
            );
        }
        Ok(())
    }
}
