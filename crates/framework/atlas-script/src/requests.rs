//! What the calls about the input, the screens, the sounds, the save slots and the animation graph
//! ask of a run, and their functions. Each request waits until the call of the script ends well.

use atlas_ecs::Entity;
use atlas_lang::Value;

use crate::calls::Answer;
use crate::run::{wrong, ActionState, Ask, Frame, Running};

/// The input action a button of the game interface raises for the event `name` is this prefix
/// and the name (`ui_event("start")` reads `ui:start`); `atlas-ui-runtime` uses the same.
pub const UI_EVENT_PREFIX: &str = "ui:"; // fixed: the event prefix of the game interface

/// The screens of the game interface a script shows and hides by name.
pub trait UiScreens {
    /// Whether a screen is called `name`.
    fn has(&self, name: &str) -> bool;
    /// Shows or hides the screen called `name` (the call that asked ended well).
    fn set(&self, name: &str, visible: bool);
    /// Whether the screen called `name` is shown (`ui_shown`): as the world had it when the
    /// script started, with what the calls that ended well since then set; `false` for an
    /// unknown name.
    fn shown(&self, name: &str) -> bool;
    /// Whether [`set_text`](Self::set_text) reaches a label or a button called `label`.
    fn has_text(&self, label: &str) -> bool {
        let _ = label;
        false
    }
    /// Gives every label and button called `label` the text `text` (the call that asked ended
    /// well).
    fn set_text(&self, label: &str, text: &str) {
        let _ = (label, text);
    }
}

/// A sound request of a script call, the same for the `.as` and Lua scripts. Handles are the
/// ones [`Sounds::reserve`] gave; positions are world coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum SoundCall {
    /// `sound_play` (no position) or `sound_play_at`.
    Play {
        /// The handle the call returned.
        handle: u64,
        /// The sound file or sound asset, relative to the project.
        sound: String,
        /// Where it sounds from.
        position: Option<[f64; 3]>,
    },
    /// `sound_stop`.
    Stop(u64),
    /// `sound_volume`.
    Volume(u64, f64),
    /// `sound_pitch`.
    Pitch(u64, f64),
    /// `sound_position`.
    Position(u64, [f64; 3]),
    /// `sound_bus` with the bus's name.
    Bus(u64, String),
}

/// The sounds of a run a script plays from code.
pub trait Sounds {
    /// The handle of the next sound a call starts (given at once, even if the call fails later).
    fn reserve(&self) -> u64;
    /// Whether the sound with this handle has not ended (`sound_playing`): a simulated fact,
    /// the same in a replay and with any output.
    fn playing(&self, handle: u64) -> bool;
    /// The place in its sound asset's list of the clip the sound chose (`sound_clip`); `None`
    /// when it is not known (the play is decided after the tick it was asked for in).
    fn clip(&self, handle: u64) -> Option<u32>;
    /// The requests of a call that ended well, in call order.
    fn send(&self, calls: Vec<SoundCall>);
}

/// A save request of a script call, the same for the `.as` and Lua scripts; the run carries
/// it out at the end of the tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveCall {
    /// `save_slot`: save the whole run to the slot.
    Save(String),
    /// `save_slot_as`: save to the slot (the first) what a save kind of the project (the second)
    /// keeps.
    SaveAs(String, String),
    /// `load_slot`: load the world of the slot.
    Load(String),
    /// `delete_slot`: delete every file of the slot.
    Delete(String),
}

/// The save slots of a run, as scripts see them.
pub trait Saves {
    /// Whether the run takes `call`: its slot name is one the run accepts, a load names a
    /// slot that has a save, and a save kind is one of the project. The script's call says the
    /// answer, so a script can test a load before it counts on it; the run logs why it refused a
    /// good name.
    fn takes(&self, call: &SaveCall) -> bool;
    /// Whether the slot has a save (`slot_exists`).
    fn exists(&self, slot: &str) -> bool;
    /// Whether the run, as it stands, began from the load of a save (`run_from_save`).
    fn began_from_save(&self) -> bool;
    /// The requests of a call that ended well, in call order.
    fn send(&self, calls: Vec<SaveCall>);
}

/// An animation parameter request of a script call (AN-6): the parameter by the name the
/// entity's graph document gives it.
#[derive(Clone, Debug, PartialEq)]
pub enum AnimCall {
    /// `anim_set_float`.
    Float(String, f64),
    /// `anim_set_bool`.
    Bool(String, bool),
    /// `anim_trigger`.
    Trigger(String),
}

/// The animation graphs of a run, as scripts set their parameters.
pub trait AnimParams {
    /// The requests of a call that ended well, in call order, for the entity it ran for
    /// (`None` for a tick without components).
    fn send(&self, entity: Option<Entity>, calls: Vec<AnimCall>);
}

/// The state of the action the call names.
pub(crate) fn action(frame: &Frame<'_>, names: &[String]) -> ActionState {
    names
        .first()
        .map_or_else(ActionState::default, |name| (frame.actions)(name))
}

/// `ui_event`: a button's event is the input action `ui:<name>`, pressed for one tick.
pub(crate) fn event(frame: &Frame<'_>, names: &[String]) -> Value {
    let name = names.first().map_or("", String::as_str);
    Value::Bool((frame.actions)(&format!("{UI_EVENT_PREFIX}{name}")).pressed)
}

/// `ui_show` and `ui_hide`: whether there is such a screen.
pub(crate) fn screen(run: &mut Running<'_>, ask: &Ask<'_>, visible: bool) -> Answer {
    let name = ask.name(0)?;
    let known = run.frame.screens.is_some_and(|s| s.has(name));
    if known {
        run.screens.push((name.to_owned(), visible));
    }
    Ok(Some(Value::Bool(known)))
}

/// `ui_shown`.
pub(crate) fn shown(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let name = ask.name(0)?;
    let shown = run.frame.screens.is_some_and(|s| s.shown(name));
    Ok(Some(Value::Bool(shown)))
}

/// `ui_set_text`: whether there is such a label or button without a binding.
pub(crate) fn set_text(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let (label, [Value::Str(text)]) = (ask.name(0)?, ask.values) else {
        return Err(ask.wrong());
    };
    let known = run.frame.screens.is_some_and(|s| s.has_text(label));
    if known {
        run.texts.push((label.to_owned(), text.to_string()));
    }
    Ok(Some(Value::Bool(known)))
}

/// `sound_play` and `sound_play_at`: the handle is given at once, 0 without sounds.
pub(crate) fn play(run: &mut Running<'_>, ask: &Ask<'_>, position: Option<[f64; 3]>) -> Answer {
    let sound = ask.name(0)?.to_owned();
    let handle = run.frame.sounds.map_or(0, Sounds::reserve);
    run.sounds.push(SoundCall::Play {
        handle,
        sound,
        position,
    });
    Ok(Some(Value::U64(handle)))
}

/// A change of a sound that plays.
#[expect(
    clippy::unnecessary_wraps,
    reason = "a row of the table answers like every other"
)]
pub(crate) fn change(run: &mut Running<'_>, call: SoundCall) -> Answer {
    run.sounds.push(call);
    Ok(None)
}

/// `sound_playing`.
pub(crate) fn playing(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let handle = ask.handle(0)?;
    let playing = run.frame.sounds.is_some_and(|s| s.playing(handle));
    Ok(Some(Value::Bool(playing)))
}

/// `sound_clip`: -1 when it is not known.
pub(crate) fn clip(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let handle = ask.handle(0)?;
    let clip = run.frame.sounds.and_then(|s| s.clip(handle));
    let place = clip.and_then(|c| i32::try_from(c).ok()).unwrap_or(-1);
    Ok(Some(Value::I32(place)))
}

/// A request to the save slots: whether the run takes it.
#[expect(
    clippy::unnecessary_wraps,
    reason = "a row of the table answers like every other"
)]
pub(crate) fn save(run: &mut Running<'_>, call: SaveCall) -> Answer {
    let taken = run.frame.saves.is_some_and(|s| s.takes(&call));
    if taken {
        run.saves.push(call);
    }
    Ok(Some(Value::Bool(taken)))
}

/// What the save slots say (`false` in a run without saves).
#[expect(
    clippy::unnecessary_wraps,
    reason = "a row of the table answers like every other"
)]
pub(crate) fn saves(run: &Running<'_>, says: impl FnOnce(&dyn Saves) -> bool) -> Answer {
    Ok(Some(Value::Bool(run.frame.saves.is_some_and(says))))
}

/// The request of the animation call `flat` with `names` and `values`.
pub(crate) fn animate(
    flat: &str,
    names: &[String],
    values: &[Value],
) -> atlas_core::Result<AnimCall> {
    match (names, values) {
        ([name], [Value::F64(v)]) => Ok(AnimCall::Float(name.clone(), *v)),
        ([name], [Value::Bool(b)]) => Ok(AnimCall::Bool(name.clone(), *b)),
        ([name], []) => Ok(AnimCall::Trigger(name.clone())),
        _ => Err(wrong(flat)),
    }
}
