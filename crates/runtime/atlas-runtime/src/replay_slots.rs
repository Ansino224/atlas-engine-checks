//! The save slots of a recorded and of a replayed run (save-games design 19.7; SV-1).
//!
//! **A replay has slots of its own**: a temporary folder, removed with the run. It never opens
//! the folder of the project, so it neither writes over a person's saves nor depends on them.
//!
//! **A recording says what the run found.** The first time a recorded run looks at a slot it has
//! not written or deleted itself (a load, `slot_exists`), the recording keeps an input event of
//! that tick, `{ slot: "old", found: "<SHA-256 of the file>" }`, with an empty `found` for an
//! empty slot, and the run keeps a copy of the file ([`SlotCopies`]), which
//! [`ProjectRun::write_recording`] puts beside the recording, in `<recording>.slots/`. The
//! replay checks every copy before its first tick and puts it in its slot at the tick of the
//! event. A save, a load or a delete between ticks ([`ProjectRun::load_slot`], a menu of native
//! code) is an event of the tick that follows, `{ slot: "old", call: "load" }`, which the replay
//! makes before that tick; a save with a save kind says it (`call: "save", kind: "checkpoint"`).
//!
//! A recording made before this says nothing of its slots: they start empty in the replay, and
//! the first look at one the project does have is the warning `ATL-SAVE-0013`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use atlas_core::{err, AtlasError, Result};
use atlas_history::Hash;
use atlas_reflect::Value;
use atlas_replay::errors::INVALID_RECORDING;
use atlas_replay::Recording;
use atlas_save::errors::{IO, SLOT_NOT_RECORDED};
use atlas_save::{check_slot_name, SaveSlots};

use crate::project::ProjectRun;
use crate::saves::{SaveRequest, SaveService};

/// What the folder of the copies adds to the name of the recording.
const COPIES_SUFFIX: &str = ".slots"; // fixed: save-games design 19.7
/// Names tried for the temporary folder of a replay.
const FOLDER_TRIES: u32 = 1024; // fixed: far above the replays one process holds at once

/// The save slots a recorded run read that it had not written itself, as they were: the bytes of
/// each file by slot name ([`ProjectRun::take_slot_copies`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlotCopies(BTreeMap<String, Vec<u8>>);

impl SlotCopies {
    /// The slots, in name order.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.0.keys().map(String::as_str).collect()
    }

    /// Writes the copies beside the recording at `path`, in place of those of an older one.
    ///
    /// # Errors
    /// `ATL-SAVE-0008` when the folder or a file cannot be written.
    pub(crate) fn write(&self, path: &Path) -> Result<()> {
        let folder = copies_folder(path);
        let slots = SaveSlots::new(&folder, "");
        for old in slots.list()? {
            slots.delete(&old.slot)?;
        }
        for (slot, bytes) in &self.0 {
            slots.put(slot, bytes)?;
        }
        if self.0.is_empty() {
            // Only an empty folder goes: a file the engine did not write there stays.
            let _ = std::fs::remove_dir(&folder);
        }
        Ok(())
    }

    /// The copies beside the recording at `path` of the slots `recording` names, each of at most
    /// `ceiling` bytes; the replay checks that none is missing or changed.
    ///
    /// # Errors
    /// `ATL-SAVE-0008` for a file that cannot be read.
    pub(crate) fn read(path: &Path, recording: &Recording, ceiling: u64) -> Result<Self> {
        let slots = SaveSlots::new(copies_folder(path), "").with_max_size(ceiling);
        let mut copies = Self::default();
        for input in &recording.inputs {
            if let Some(SlotEvent::Found(slot, Some(_))) = SlotEvent::of(&input.value) {
                if let Some(bytes) = slots.copy(&slot)? {
                    copies.0.insert(slot, bytes);
                }
            }
        }
        Ok(copies)
    }
}

/// The folder of the copies of the recording at `path`.
fn copies_folder(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(COPIES_SUFFIX);
    PathBuf::from(name)
}

/// An input event of a recording about a slot.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SlotEvent {
    /// The run found the slot so: the hash of its file, or `None` for an empty slot.
    Found(String, Option<String>),
    /// A call between ticks that did its work.
    Call(SaveRequest),
}

impl SlotEvent {
    fn value(&self) -> Value {
        let mut kept_by = None;
        let (slot, key, said) = match self {
            Self::Found(slot, hash) => (slot, "found", hash.as_deref().unwrap_or_default()),
            Self::Call(SaveRequest::Save(slot)) => (slot, "call", "save"),
            Self::Call(SaveRequest::SaveAs(slot, kind)) => {
                kept_by = Some(("kind".to_owned(), Value::Str(kind.clone())));
                (slot, "call", "save")
            }
            Self::Call(SaveRequest::Load(slot)) => (slot, "call", "load"),
            Self::Call(SaveRequest::Delete(slot)) => (slot, "call", "delete"),
        };
        let mut fields = vec![
            ("slot".to_owned(), Value::Str(slot.clone())),
            (key.to_owned(), Value::Str(said.to_owned())),
        ];
        fields.extend(kept_by);
        Value::Struct(fields)
    }

    /// The event in `value`; `None` when it is none, or names something that is not a slot.
    fn of(value: &Value) -> Option<Self> {
        let text = |name: &str| match value.field(name) {
            Some(Value::Str(text)) => Some(text.as_str()),
            _ => None,
        };
        let slot = text("slot")
            .filter(|s| check_slot_name(s).is_ok())?
            .to_owned();
        match (text("found"), text("call")) {
            (Some(hash), None) => {
                let hash = (!hash.is_empty()).then(|| hash.to_owned());
                Some(Self::Found(slot, hash))
            }
            (None, Some("save")) => Some(Self::Call(match text("kind") {
                Some(kind) => SaveRequest::SaveAs(slot, kind.to_owned()),
                None => SaveRequest::Save(slot),
            })),
            (None, Some("load")) => Some(Self::Call(SaveRequest::Load(slot))),
            (None, Some("delete")) => Some(Self::Call(SaveRequest::Delete(slot))),
            _ => None,
        }
    }
}

/// What a recording in progress keeps of the slots.
#[derive(Default)]
struct Recorded {
    /// The slots the run has looked at, written or deleted.
    known: BTreeSet<String>,
    /// What it found since the last tick boundary, in name order.
    found: BTreeMap<String, Option<String>>,
    copies: SlotCopies,
}

/// What a replay knows of the slots.
struct Replayed {
    /// The slots the recording named, and those the run has written, deleted or looked at.
    known: BTreeSet<String>,
    /// The slots of the project: asked only whether they hold a save.
    project: SaveSlots,
}

/// Who watches the slots of a run: a recording in progress, a replay, both or nobody.
#[derive(Default)]
struct Watch {
    recorded: Option<Recorded>,
    replayed: Option<Replayed>,
    /// What to tell the person at the next tick boundary.
    said: Vec<AtlasError>,
}

/// The watch of the slots of a run, shared with its scripts. A run that neither records nor
/// replays keeps nothing in it.
#[derive(Clone, Default)]
pub(crate) struct SlotWatch(Arc<Mutex<Watch>>);

impl SlotWatch {
    fn lock(&self) -> MutexGuard<'_, Watch> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The run is about to look at `slot` of `slots`: a recording keeps what is there the first
    /// time, a replay says when its recording does not.
    pub(crate) fn look(&self, slots: &SaveSlots, slot: &str) {
        if check_slot_name(slot).is_err() {
            return;
        }
        let mut guard = self.lock();
        let watch = &mut *guard;
        if let Some(recorded) = &mut watch.recorded {
            if recorded.known.insert(slot.to_owned()) {
                match slots.copy(slot) {
                    Ok(copy) => {
                        let hash = copy.as_ref().map(|bytes| Hash::of(bytes).to_string());
                        recorded.found.insert(slot.to_owned(), hash);
                        if let Some(bytes) = copy {
                            recorded.copies.0.insert(slot.to_owned(), bytes);
                        }
                    }
                    Err(error) => watch.said.push(error),
                }
            }
        }
        if let Some(replayed) = &mut watch.replayed {
            if replayed.known.insert(slot.to_owned()) && replayed.project.exists(slot) {
                watch.said.push(err!(SLOT_NOT_RECORDED, slot = slot));
            }
        }
    }

    /// The run wrote or deleted `slot`: what it holds comes from the run from now on.
    pub(crate) fn wrote(&self, slot: &str) {
        let mut watch = self.lock();
        if let Some(recorded) = &mut watch.recorded {
            recorded.known.insert(slot.to_owned());
        }
        if let Some(replayed) = &mut watch.replayed {
            replayed.known.insert(slot.to_owned());
        }
    }
}

/// The temporary folder of a replay's slots, removed on drop.
struct ReplayFolder(PathBuf);

impl ReplayFolder {
    fn new() -> Result<Self> {
        let base = std::env::temp_dir();
        let process = std::process::id();
        let mut reason = String::new();
        for n in 0..FOLDER_TRIES {
            let path = base.join(format!("atlas-replay-{process}-{n}"));
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                // Another replay has the name, or the system is still removing it.
                Err(e) => reason = e.to_string(),
            }
        }
        Err(err!(
            IO,
            action = "create a folder in",
            path = base.display(),
            reason = reason
        ))
    }
}

impl Drop for ReplayFolder {
    fn drop(&mut self) {
        // One that stays is a temporary file of the system's, nothing of the project.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What a replay has left to do with the slots, and the folder it keeps them in.
pub(crate) struct SlotReplay {
    events: BTreeMap<u64, Vec<SlotEvent>>,
    copies: SlotCopies,
    folder: ReplayFolder,
}

impl SlotReplay {
    /// Reads the slot events of `recording`, whose run found `copies` in its slots, checks each
    /// copy against its hash and makes the folder.
    ///
    /// # Errors
    /// `ATL-REPLAY-0004` for a slot event that does not read, or a copy that is missing or
    /// changed; `ATL-SAVE-0008` when the folder cannot be made.
    pub(crate) fn new(recording: &Recording, copies: SlotCopies) -> Result<Self> {
        let mut events: BTreeMap<u64, Vec<SlotEvent>> = BTreeMap::new();
        for input in &recording.inputs {
            if input.value.field("slot").is_none() {
                continue;
            }
            let tick = input.tick;
            let invalid = |reason: &str| {
                let reason = format!("the slot event of tick {tick}: {reason}");
                err!(INVALID_RECORDING, reason = reason)
            };
            let event = SlotEvent::of(&input.value)
                .ok_or_else(|| invalid("it does not name a slot and a file or a call"))?;
            if let SlotEvent::Found(slot, Some(hash)) = &event {
                let wrong = match copies.0.get(slot) {
                    None => Some("is missing"),
                    Some(bytes) if Hash::of(bytes).to_string() != *hash => Some("has changed"),
                    Some(_) => None,
                };
                if let Some(wrong) = wrong {
                    return Err(invalid(&format!(
                        "the copy of the slot `{slot}` kept beside the recording {wrong}"
                    )));
                }
            }
            events.entry(tick).or_default().push(event);
        }
        Ok(Self {
            events,
            copies,
            folder: ReplayFolder::new()?,
        })
    }
}

/// Gives the run the slots of `replay` in place of its own.
pub(crate) fn start(run: &mut ProjectRun, replay: SlotReplay) {
    let Some(service) = run.host.sim_mut().resources.get_mut::<SaveService>() else {
        return;
    };
    let own = service.slots.in_folder(&replay.folder.0);
    let left = std::mem::replace(&mut service.slots, own);
    let mut watch = service.watch.lock();
    // A run that replays a second time had left the project's slots already.
    let project = watch.replayed.take().map_or(left, |r| r.project);
    watch.replayed = Some(Replayed {
        known: BTreeSet::new(),
        project,
    });
    drop(watch);
    service.replay = Some(replay);
}

/// Before a tick of a replay: the slots the recorded run found in it are put in place, then the
/// calls it made before it are made again, in their order. A call that fails is a diagnostic, as
/// in a tick.
///
/// # Errors
/// A copy that cannot be put in its slot (`ATL-SAVE-0008`).
pub(crate) fn before_tick(run: &mut ProjectRun) -> Result<()> {
    let tick = run.ticks();
    let resources = &mut run.host.sim_mut().resources;
    let Some(service) = resources.get_mut::<SaveService>() else {
        return Ok(());
    };
    let Some(replay) = &mut service.replay else {
        return Ok(());
    };
    let mut calls = Vec::new();
    for event in replay.events.remove(&tick).unwrap_or_default() {
        match event {
            SlotEvent::Found(slot, hash) => {
                if let (Some(_), Some(bytes)) = (hash, replay.copies.0.get(&slot)) {
                    service.slots.put(&slot, bytes)?;
                }
                if let Some(replayed) = &mut service.watch.lock().replayed {
                    replayed.known.insert(slot);
                }
            }
            SlotEvent::Call(request) => calls.push(request),
        }
    }
    for request in calls {
        if let Err(error) = run.slot_call(&request) {
            crate::saves::report(run.host.sim(), &error, tick, &request);
        }
    }
    Ok(())
}

/// At a tick boundary: what the run found in the slots goes in the recording as events of
/// `tick`, and what there is to say becomes diagnostics.
///
/// # Errors
/// The recorder refuses an event (never for a tick at or after the last one).
pub(crate) fn settle(run: &mut ProjectRun, tick: u64) -> Result<()> {
    let sim = run.host.sim();
    let Some(service) = sim.resources.get::<SaveService>() else {
        return Ok(());
    };
    let mut watch = service.watch.lock();
    for error in watch.said.drain(..) {
        let said = error.to_diagnostic().with_context("tick", tick.to_string());
        let subject = format!("save:{error}");
        sim.diagnostics.report(said.with_subject(subject));
    }
    if let (Some(recorded), Some(recorder)) = (&mut watch.recorded, &mut run.recorder) {
        for (slot, hash) in std::mem::take(&mut recorded.found) {
            recorder.input(tick, SlotEvent::Found(slot, hash).value())?;
        }
    }
    Ok(())
}

/// Keeps a call made between ticks in the recording, as an event of `tick`.
///
/// # Errors
/// As [`settle`].
pub(crate) fn record_call(run: &mut ProjectRun, tick: u64, request: &SaveRequest) -> Result<()> {
    match &mut run.recorder {
        Some(recorder) => recorder.input(tick, SlotEvent::Call(request.clone()).value()),
        None => Ok(()),
    }
}

/// A recording starts: every slot is new to it.
pub(crate) fn start_recording(run: &mut ProjectRun) {
    if let Some(service) = run.host.sim_mut().resources.get_mut::<SaveService>() {
        service.copies = SlotCopies::default();
        service.watch.lock().recorded = Some(Recorded::default());
    }
}

/// The recording ended: its copies wait for [`ProjectRun::take_slot_copies`].
pub(crate) fn end_recording(run: &mut ProjectRun) {
    if let Some(service) = run.host.sim_mut().resources.get_mut::<SaveService>() {
        let recorded = service.watch.lock().recorded.take();
        if let Some(recorded) = recorded {
            service.copies = recorded.copies;
        }
    }
}

impl ProjectRun {
    /// The save slots the last recording read that its run had not written itself: give them to
    /// [`ProjectRun::replay_with`] beside the recording. Call it after
    /// [`ProjectRun::take_recording`]; [`ProjectRun::write_recording`] writes them by itself.
    pub fn take_slot_copies(&mut self) -> SlotCopies {
        let service = self.host.sim_mut().resources.get_mut::<SaveService>();
        service.map_or_else(SlotCopies::default, |s| std::mem::take(&mut s.copies))
    }
}
