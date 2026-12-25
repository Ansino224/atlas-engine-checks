//! The scripts of a run and their state (SV-2, save-games design 19.4).
//!
//! Each script is in a [`Slot`], which its system locks once a tick; a live reload and the load
//! of a saved game change the script in it between ticks. With saves, the resource
//! [`ScriptStates`] holds the slots, and the section `scripts` of a save (format
//! `script_state`, `text`) holds what the scripts know: the module variables of the `.as`
//! scripts and the globals of the Lua scripts, with what their values may refer to, the number
//! of the last sound that code started and the wish for the mouse pointer.
//!
//! - **Capture** reads the scripts and changes nothing. A run that never saves never captures.
//!   A value that has no written form refuses the save (`ATL-SAVE-0011`).
//! - **Load**: each script is made again as at the start of a run and the saved values are
//!   written into it, beside the script that runs; they are swapped when every section of the
//!   save was read, so a refused load changes nothing, and a load into a run in progress gives
//!   what a load into a new process gives. A variable whose type changed, a new one and one that
//!   is gone are named once for each script (`ATL-SAVE-0012`).
//! - **Sounds**: a script may keep the handle of a sound, a number. What plays is not saved, so a
//!   load stops the sounds that code started and counts on from the saved number: a kept handle
//!   is the handle of a sound that ended, and no new sound ever gets it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use atlas_script::ScriptHost;

#[cfg(all(feature = "saves", any(feature = "scripts", feature = "lua")))]
pub(crate) use saved::{hold, SCRIPTS};

/// A script, whatever its language, shared by its system and what changes it between ticks.
pub(crate) type Slot = Arc<Mutex<Box<dyn ScriptHost>>>;

/// The script in `slot` (a poisoned lock still holds the last state).
pub(crate) fn lock(slot: &Slot) -> MutexGuard<'_, Box<dyn ScriptHost>> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(all(feature = "saves", any(feature = "scripts", feature = "lua")))]
pub(crate) mod saved {
    use std::collections::BTreeMap;

    use atlas_core::{err, Diagnostic, Resources, Result};
    use atlas_save::errors::{BAD_WORLD, PARTS_AFRESH, UNSAVED};
    use atlas_script::{ScriptState as Known, StateError};
    use atlas_sim::Simulation;

    use super::{lock, Slot};
    use crate::pointer::PointerShare;
    use crate::run_state::{Read, Saved, StateSection};
    use crate::script_text::{script_state_of, script_state_text, ScriptState};

    /// How many names a warning lists before it counts the rest.
    const NAMES: usize = 12; // fixed: a warning is one line

    /// The scripts of a run with their files, a resource of its simulation: the languages in the
    /// order the run loads them, each by file. The warnings of a load come in this order.
    #[derive(Default)]
    pub(crate) struct ScriptStates {
        pub(crate) scripts: Vec<(String, Slot)>,
    }

    /// Puts the scripts of a language in the resource that a save reads.
    pub(crate) fn hold(resources: &mut Resources, slots: BTreeMap<String, Slot>) {
        let mut states = resources.remove::<ScriptStates>().unwrap_or_default();
        states.scripts.extend(slots);
        resources.insert(states);
    }

    /// What the scripts know.
    #[rustfmt::skip]
    pub(crate) const SCRIPTS: StateSection = StateSection { // fixed: the section of the scripts
        name: "scripts",
        capture,
        read,
    };

    /// What the scripts of `states` know; a script with nothing to say is left out.
    fn known(states: &ScriptStates) -> Result<BTreeMap<String, Known>> {
        let mut scripts = BTreeMap::new();
        for (file, slot) in &states.scripts {
            let state = lock(slot).saved_state().map_err(|error| match error {
                StateError::Unsaved(unsaved) => err!(
                    UNSAVED,
                    owner = file,
                    value = unsaved.path,
                    reason = unsaved.reason
                ),
                StateError::Failed(error) => error,
            })?;
            if !state.is_empty() {
                scripts.insert(file.clone(), state);
            }
        }
        Ok(scripts)
    }

    fn capture(sim: &Simulation) -> Result<Option<Vec<u8>>> {
        let resources = &sim.resources;
        let state = ScriptState {
            scripts: resources
                .get::<ScriptStates>()
                .map_or_else(|| Ok(BTreeMap::new()), known)?,
            sounds: last_sound(resources),
            pointer: pointer(resources).is_some_and(PointerShare::wished),
        };
        if state == ScriptState::default() {
            return Ok(None);
        }
        script_state_text(&state).map(|text| Some(text.into_bytes()))
    }

    fn pointer(resources: &Resources) -> Option<&PointerShare> {
        let shared = resources.get::<crate::pointer::PointerShared>();
        shared.map(|shared| &*shared.0)
    }

    /// The number of the last sound that code started.
    fn last_sound(resources: &Resources) -> u64 {
        #[cfg(feature = "audio")]
        return resources
            .get::<atlas_audio::SoundCommands>()
            .map_or(0, |commands| commands.last().0);
        #[cfg(not(feature = "audio"))]
        {
            let _ = resources;
            0
        }
    }

    /// Stops the sounds that code started and counts on from the sound `last`.
    fn count_sounds_from(resources: &mut Resources, last: u64) {
        #[cfg(feature = "audio")]
        if let Some(mut commands) = resources.remove::<atlas_audio::SoundCommands>() {
            if let Some(book) = resources.get_mut::<atlas_audio::SoundBook>() {
                book.rewind(&mut commands, last);
            }
            resources.insert(commands);
        }
        #[cfg(not(feature = "audio"))]
        let _ = (resources, last);
    }

    fn read(saved: &Saved<'_>, sim: &Simulation) -> Result<Read> {
        let resources = &sim.resources;
        let mut state = match saved.bytes {
            Some(bytes) => script_state_of(saved.file, bytes)?,
            None => ScriptState::default(),
        };
        let mut warnings = Warnings {
            save: saved.file,
            list: Vec::new(),
        };
        let mut made = Vec::new();
        let mut has_state = false;
        let wrong = |file: &str| {
            let reason = format!("its state of `{file}` is of a script in another language");
            err!(BAD_WORLD, file = saved.file, reason = reason)
        };
        if let Some(states) = resources.get::<ScriptStates>() {
            for (file, slot) in &states.scripts {
                let found = state.scripts.remove(file);
                let with = lock(slot).with_state(found.as_ref())?;
                let (script, carry) = with.ok_or_else(|| wrong(file))?;
                let mut first = carry.reset;
                first.extend(carry.added);
                has_state |= !first.is_empty();
                warnings.add(file, found.is_none(), &first, &carry.dropped);
                made.push((Slot::clone(slot), script));
            }
        }
        for file in state.scripts.keys() {
            warnings.push(file, &format!("`{}` (no longer in the game)", short(file)));
        }
        let (sounds, wished) = (state.sounds, state.pointer);
        Ok(Read {
            apply: Box::new(move |sim| {
                let resources = &mut sim.resources;
                for (slot, script) in made {
                    *lock(&slot) = script;
                }
                count_sounds_from(resources, sounds);
                if let Some(pointer) = pointer(resources).filter(|p| p.wished() != wished) {
                    pointer.ask(wished);
                }
                Ok(())
            }),
            afresh: saved.bytes.is_none() && has_state,
            // A save without the section says it once, for all of them.
            warnings: if saved.bytes.is_none() {
                Vec::new()
            } else {
                warnings.list
            },
        })
    }

    /// The warnings of a load, one for each script whose file changed after the save.
    struct Warnings<'a> {
        save: &'a str,
        list: Vec<Diagnostic>,
    }

    impl Warnings<'_> {
        fn push(&mut self, file: &str, parts: &str) {
            let warning = err!(PARTS_AFRESH, file = self.save, parts = parts);
            let subject = format!("script:{}", short(file));
            self.list
                .push(warning.to_diagnostic().with_subject(subject));
        }

        /// The script `file` starts with the first values of `first`, and the save's `dropped`
        /// have no place in it.
        fn add(&mut self, file: &str, is_new: bool, first: &[String], dropped: &[String]) {
            if first.is_empty() && dropped.is_empty() {
                return;
            }
            let parts = match (is_new, first.is_empty(), dropped.is_empty()) {
                (true, ..) => format!("`{file}` (not in the save)"),
                (_, false, true) => format!("{} of `{file}`", names(first)),
                (_, true, false) => format!("`{file}` without {}", names(dropped)),
                _ => format!("{} of `{file}`, without {}", names(first), names(dropped)),
            };
            self.push(file, &parts);
        }
    }

    /// The first characters of a name of a save, which may be anything.
    fn short(name: &str) -> String {
        name.chars().take(120).collect()
    }

    fn names(names: &[String]) -> String {
        let listed: Vec<String> = names
            .iter()
            .take(NAMES)
            .map(|name| format!("`{}`", short(name)))
            .collect();
        let mut text = listed.join(", ");
        if names.len() > NAMES {
            text = format!("{text} and {} more", names.len() - NAMES);
        }
        text
    }
}
