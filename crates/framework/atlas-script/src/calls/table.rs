//! The table of engine calls: every call of every script language, one row each.
//!
//! A row reads: grouped name, flat name with its arguments (a unit after a number), answer with
//! its unit, permission, function, documentation. The function is a closure of one line, or a
//! function of the module of its system.

use atlas_core::Severity;
use atlas_lang::{Type, Value};
use atlas_math::det;

use super::{Arg, Call, Does, Param, Permission};
use crate::bodies::{teleport, BodyCall};
use crate::contacts::{contact, count, other_on};
use crate::entity_calls::{face, play as play_clip, restart, rotate_y, vector};
use crate::log::enabled;
use crate::maths;
use crate::physics_calls::{cast, grounded, hit, hit_part, jump, motion, push, walk};
use crate::random::{in_circle, point, real};
use crate::requests::{
    action, animate, change, clip, event, play, playing, save, saves, screen, set_text, shown,
    SaveCall, SoundCall,
};
use crate::run::wrong;
use crate::texts;
use crate::values::GameValue;

/// The type of an argument or of an answer, as a row writes it.
macro_rules! param {
    (Name) => {
        Param::Name
    };
    (Layers) => {
        Param::Layers
    };
    ($value:ident) => {
        Param::Value(Type::$value)
    };
}

macro_rules! answer {
    () => {
        None
    };
    ($value:ident) => {
        Some(Type::$value)
    };
}

macro_rules! calls {
    ($(
        $name:literal: $flat:ident($($arg:ident: $takes:ident $($unit:literal)?),*)
            $(-> $ret:ident $($of:literal)?)?;
        $permission:ident, $does:expr, $doc:literal;
    )*) => {
        &[$(Call {
            name: $name,
            flat: stringify!($flat),
            params: &[$(Arg {
                name: stringify!($arg),
                takes: param!($takes),
                unit: concat!($($unit)?),
            }),*],
            ret: answer!($($ret)?),
            unit: concat!($($($of)?)?),
            doc: $doc,
            permission: Permission::$permission,
            does: $does,
        }),*]
    };
}

/// The function of a maths call: what the values of its types give, a `NaN` always the same one.
macro_rules! maths {
    ($flat:ident($($value:pat),*) => $answer:expr) => {
        Maths(|values| match values {
            [$($value),*] => Ok(maths::settled($answer)),
            _ => Err(wrong(stringify!($flat))),
        })
    };
}

use Does::{Animate, Line, Machine, Maths, Single, Tick};
use Value::{Bool, Str, F64, I32, I64};

/// Every engine call of a script, in the order the documentation shows them.
pub const CALLS: &[Call] = calls![
    // The tick and the maths.
    "tick.length": dt() -> F64 "s";
        Basic, Tick(|frame, _| F64(frame.dt)),
        "The simulated time since the script last ran.";
    "math.sin": sin(angle: F64 "rad") -> F64;
        Basic, maths!(sin(F64(angle)) => F64(det::sin(*angle))),
        "The sine of an angle, the same bits on every machine.";
    "math.cos": cos(angle: F64 "rad") -> F64;
        Basic, maths!(cos(F64(angle)) => F64(det::cos(*angle))),
        "The cosine of an angle, the same bits on every machine.";
    "math.tan": tan(angle: F64 "rad") -> F64;
        Basic, maths!(tan(F64(angle)) => F64(det::tan(*angle))),
        "The tangent of an angle.";
    "math.asin": asin(sine: F64) -> F64 "rad";
        Basic, maths!(asin(F64(sine)) => F64(det::asin(*sine))),
        "The angle of a sine, from -pi/2 to pi/2; `NaN` outside -1 to 1.";
    "math.acos": acos(cosine: F64) -> F64 "rad";
        Basic, maths!(acos(F64(cosine)) => F64(det::acos(*cosine))),
        "The angle of a cosine, from 0 to pi; `NaN` outside -1 to 1.";
    "math.atan": atan(tangent: F64) -> F64 "rad";
        Basic, maths!(atan(F64(tangent)) => F64(det::atan(*tangent))),
        "The angle of a tangent, from -pi/2 to pi/2.";
    "math.atan2": atan2(y: F64, x: F64) -> F64 "rad";
        Basic, maths!(atan2(F64(y), F64(x)) => F64(det::atan2(*y, *x))),
        "The angle of the point (x, y) from the x axis, from -pi to pi.";
    "math.exp": exp(power: F64) -> F64;
        Basic, maths!(exp(F64(power)) => F64(det::exp(*power))),
        "The number e raised to a power.";
    "math.log": log(value: F64) -> F64;
        Basic, maths!(log(F64(value)) => F64(det::ln(*value))),
        "The natural logarithm; `NaN` below zero.";
    "math.pow": pow(base: F64, power: F64) -> F64;
        Basic, maths!(pow(F64(base), F64(power)) => F64(det::powf(*base, *power))),
        "A number raised to a power, as `**` between numbers.";
    "math.powi": powi(base: F64, power: I32) -> F64;
        Basic, Maths(maths::powi),
        "A number raised to a whole power by multiplying it, as `**` by an integer.";
    "math.sqrt": sqrt(value: F64) -> F64;
        Basic, maths!(sqrt(F64(value)) => F64(value.sqrt())),
        "The square root, to the nearest number; `NaN` below zero.";
    "math.abs": abs(value: I32) -> I32;
        Basic, maths!(abs(I32(value)) => I32(value.wrapping_abs())),
        "An integer without its sign; the smallest one stays as it is, as `-x` leaves it.";
    "math.abs": abs(value: I64) -> I64;
        Basic, maths!(abs(I64(value)) => I64(value.wrapping_abs())),
        "An integer without its sign; the smallest one stays as it is, as `-x` leaves it.";
    "math.abs": abs(value: F64) -> F64;
        Basic, maths!(abs(F64(value)) => F64(value.abs())),
        "A number without its sign.";
    "math.floor": floor(value: F64) -> F64;
        Basic, maths!(floor(F64(value)) => F64(maths::floor(*value))),
        "The greatest whole number that is not above a number.";
    "math.ceil": ceil(value: F64) -> F64;
        Basic, maths!(ceil(F64(value)) => F64(-maths::floor(-value))),
        "The least whole number that is not below a number.";
    "math.min": min(a: I32, b: I32) -> I32;
        Basic, maths!(min(I32(a), I32(b)) => I32(*a.min(b))),
        "The lower of two integers.";
    "math.min": min(a: I64, b: I64) -> I64;
        Basic, maths!(min(I64(a), I64(b)) => I64(*a.min(b))),
        "The lower of two integers.";
    "math.min": min(a: F64, b: F64) -> F64;
        Basic, maths!(min(F64(a), F64(b)) => F64(maths::min(*a, *b))),
        "The lower of two numbers: `NaN` if one is, and -0 is below 0.";
    "math.max": max(a: I32, b: I32) -> I32;
        Basic, maths!(max(I32(a), I32(b)) => I32(*a.max(b))),
        "The higher of two integers.";
    "math.max": max(a: I64, b: I64) -> I64;
        Basic, maths!(max(I64(a), I64(b)) => I64(*a.max(b))),
        "The higher of two integers.";
    "math.max": max(a: F64, b: F64) -> F64;
        Basic, maths!(max(F64(a), F64(b)) => F64(maths::max(*a, *b))),
        "The higher of two numbers: `NaN` if one is, and 0 is above -0.";
    "math.clamp": clamp(value: I32, low: I32, high: I32) -> I32;
        Basic, maths!(clamp(I32(value), I32(low), I32(high)) => I32(*value.max(low).min(high))),
        "An integer kept between two; `high` when `low` is above it.";
    "math.clamp": clamp(value: I64, low: I64, high: I64) -> I64;
        Basic, maths!(clamp(I64(value), I64(low), I64(high)) => I64(*value.max(low).min(high))),
        "An integer kept between two; `high` when `low` is above it.";
    "math.clamp": clamp(value: F64, low: F64, high: F64) -> F64;
        Basic, maths!(clamp(F64(value), F64(low), F64(high)) => {
            F64(maths::min(maths::max(*value, *low), *high))
        }),
        "A number kept between two; `high` when `low` is above it, `NaN` if one of the three is.";

    // Numbers as text.
    "text.of_int": text_of_int(value: I64) -> Str;
        Basic, maths!(text_of_int(I64(value)) => Str(value.to_string().into())),
        "The text of an integer.";
    "text.of_float": text_of_float(value: F64) -> Str;
        Basic, maths!(text_of_float(F64(value)) => Str(texts::of_float(*value).into())),
        "The shortest text that `float_of_text` reads back as the same number: `2.0`, `0.1`, `1e21`.";
    "text.to_float": float_of_text(text: Str) -> F64;
        Basic, Maths(texts::to_float),
        "The number a text is; a text that is none ends the call.";

    // The input actions, which the input map of the project names.
    "input.value": action_value(action: Name) -> F64;
        Input, Tick(|frame, names| F64(action(frame, names).value)),
        "The value of an action in the tick, after its dead zone.";
    "input.down": action_down(action: Name) -> Bool;
        Input, Tick(|frame, names| Bool(action(frame, names).down)),
        "Whether an action is held.";
    "input.pressed": action_pressed(action: Name) -> Bool;
        Input, Tick(|frame, names| Bool(action(frame, names).pressed)),
        "Whether an action went down since the tick before.";
    "input.released": action_released(action: Name) -> Bool;
        Input, Tick(|frame, names| Bool(action(frame, names).released)),
        "Whether an action went up since the tick before.";
    "input.vector": action_vector(vector: Name, axis: I32) -> F64;
        Input, Single(vector),
        "A vector of the input map in the tick along an axis: 0 to the right, 1 forward.";

    // The game interface: the screens by the name of their document.
    "ui.event": ui_event(event: Name) -> Bool;
        Interface, Tick(event),
        "Whether a button of the interface raised this event in the tick.";
    "ui.show": ui_show(screen: Name) -> Bool;
        Interface, Single(|run, ask| screen(run, ask, true)),
        "Shows a screen when the call ends well; whether there is such a screen.";
    "ui.hide": ui_hide(screen: Name) -> Bool;
        Interface, Single(|run, ask| screen(run, ask, false)),
        "Hides a screen when the call ends well; whether there is such a screen.";
    "ui.shown": ui_shown(screen: Name) -> Bool;
        Interface, Single(shown),
        "Whether a screen is shown.";
    "ui.set_text": ui_set_text(label: Name, text: Str) -> Bool;
        Interface, Single(set_text),
        "Gives a label or a button without a binding its text, by its key or its key path, in every screen that has it; whether there is one.";

    // The sounds. A handle is 0 in a run without sound; the changes wait until the call ends well.
    "sound.play": sound_play(sound: Name) -> U64;
        Sound, Single(|run, ask| play(run, ask, None)),
        "Plays a sound file or a sound asset; its handle.";
    "sound.play_at": sound_play_at(sound: Name, x: F64 "m", y: F64 "m", z: F64 "m") -> U64;
        Sound, Single(|run, ask| {
            let position = ask.point(0)?;
            play(run, ask, Some(position))
        }),
        "Plays a sound at a place in the world; its handle.";
    "sound.stop": sound_stop(handle: U64);
        Sound, Single(|run, ask| change(run, SoundCall::Stop(ask.handle(0)?))),
        "Stops a sound.";
    "sound.set_volume": sound_volume(handle: U64, volume: F64);
        Sound, Single(|run, ask| change(run, SoundCall::Volume(ask.handle(0)?, ask.number(1)?))),
        "Sets the volume of a sound; 1 is as recorded.";
    "sound.set_pitch": sound_pitch(handle: U64, pitch: F64);
        Sound, Single(|run, ask| change(run, SoundCall::Pitch(ask.handle(0)?, ask.number(1)?))),
        "Sets the speed a sound plays at; 1 is as recorded.";
    "sound.set_position": sound_position(handle: U64, x: F64 "m", y: F64 "m", z: F64 "m");
        Sound, Single(|run, ask| change(run, SoundCall::Position(ask.handle(0)?, ask.point(1)?))),
        "Moves a sound to a place in the world.";
    "sound.set_bus": sound_bus(handle: U64, bus: Name);
        Sound, Single(|run, ask| {
            change(run, SoundCall::Bus(ask.handle(0)?, ask.name(0)?.to_owned()))
        }),
        "Sends a sound to a bus of the mixer.";
    "sound.playing": sound_playing(handle: U64) -> Bool;
        Sound, Single(playing),
        "Whether a sound has not ended, by its simulated length: the same in a replay.";
    "sound.clip": sound_clip(handle: U64) -> I32;
        Sound, Single(clip),
        "The clip of its sound asset a sound chose; -1 when it is not known.";

    // The save slots. The run carries the requests out at the end of the tick.
    "save.slot": save_slot(slot: Name) -> Bool;
        Saves, Single(|run, ask| save(run, SaveCall::Save(ask.name(0)?.to_owned()))),
        "Saves the whole run to a slot; whether the run takes the request.";
    "save.slot_as": save_slot_as(slot: Name, kind: Name) -> Bool;
        Saves, Single(|run, ask| {
            save(run, SaveCall::SaveAs(ask.name(0)?.to_owned(), ask.name(1)?.to_owned()))
        }),
        "Saves to a slot what a save kind of the project keeps; `false` for an unknown kind.";
    "save.began_from_one": run_from_save() -> Bool;
        Saves, Single(|run, _| saves(run, |slots| slots.began_from_save())),
        "Whether the run, as it stands, began from the load of a save.";
    "save.load": load_slot(slot: Name) -> Bool;
        Saves, Single(|run, ask| save(run, SaveCall::Load(ask.name(0)?.to_owned()))),
        "Loads the save of a slot; `false` for a slot without one.";
    "save.delete": delete_slot(slot: Name) -> Bool;
        Saves, Single(|run, ask| save(run, SaveCall::Delete(ask.name(0)?.to_owned()))),
        "Deletes every file of a slot; whether the run takes the request.";
    "save.exists": slot_exists(slot: Name) -> Bool;
        Saves, Single(|run, ask| {
            let slot = ask.name(0)?;
            saves(run, |slots| slots.exists(slot))
        }),
        "Whether a slot has a save.";

    // The animation graph of the entity: its parameters, by the name its document gives them.
    "animation.set_number": anim_set_float(parameter: Name, value: F64);
        Animation, Animate(|names, values| animate("anim_set_float", names, values)),
        "Sets a number of the animation graph.";
    "animation.set_flag": anim_set_bool(parameter: Name, value: Bool);
        Animation, Animate(|names, values| animate("anim_set_bool", names, values)),
        "Sets a flag of the animation graph.";
    "animation.trigger": anim_trigger(parameter: Name);
        Animation, Animate(|names, values| animate("anim_trigger", names, values)),
        "Pulls a trigger of the animation graph.";

    // The entity itself. A request waits until the call ends well, after the fields it wrote.
    "entity.play": entity_play(clip: Name);
        Animation, Single(play_clip),
        "Plays a clip of the Animator of the entity from its start.";
    "entity.rotate_y": entity_rotate_y(angle: F64 "rad");
        Basic, Single(rotate_y),
        "Turns the entity about the vertical of its parent, to the left for a positive angle.";
    "entity.face": entity_face(x: F64, y: F64, z: F64, turn: F64 "rad");
        Basic, Single(face),
        "Turns the entity as entity_rotate_y does until its front (-z) is along a direction of the world, by an angle at most.";

    // The random numbers: of the seed of the run, the step, the script, the entity and how many
    // the call drew before, so nothing else moves them.
    "random.real": random_real() -> F64;
        Basic, Single(real),
        "The next random number of the call, from 0 up to 1 without it.";
    "random.in_circle": random_in_circle(radius: F64 "m");
        Basic, Single(in_circle),
        "Draws a random place on the ground within a distance of the origin, which random_point reads.";
    "random.point": random_point(axis: I32) -> F64 "m";
        Basic, Single(point),
        "The place random_in_circle drew last in the call, along an axis (0, 1, 2 for x, y, z).";

    // The mouse pointer.
    "pointer.hold": pointer_hold(hold: Bool) -> Bool;
        Pointer, Machine(|run, ask| {
            let hold = ask.flag(0)?;
            run.wish = Some(hold);
            Ok(Some(Bool(hold && run.sinks.pointer.is_some_and(super::super::pointer::Pointer::grants))))
        }),
        "Hides the mouse pointer and holds it in place, or lets it go; whether it is held now.";
    "pointer.held": pointer_held() -> Bool;
        Pointer, Machine(|run, _| Ok(Some(Bool(run.sinks.pointer.is_some_and(super::super::pointer::Pointer::held))))),
        "Whether the mouse pointer is held.";

    // The game values, which belong to the run and not to a script.
    "values.set_number": value_set_number(name: Name, value: F64) -> Bool;
        Values, Single(|run, ask| {
            let value = GameValue::Number(ask.number(0)?);
            Ok(Some(Bool(run.values.set(run.sinks.values, ask.name(0)?, value))))
        }),
        "Sets a number of the game when the call ends well; whether it was taken.";
    "values.set_flag": value_set_bool(name: Name, value: Bool) -> Bool;
        Values, Single(|run, ask| {
            let value = GameValue::Bool(ask.flag(0)?);
            Ok(Some(Bool(run.values.set(run.sinks.values, ask.name(0)?, value))))
        }),
        "Sets a flag of the game when the call ends well; whether it was taken.";
    "values.number": value_number(name: Name) -> F64;
        Values, Single(|run, ask| {
            Ok(Some(F64(crate::values::read_number(run.sinks.values, ask.name(0)?))))
        }),
        "A number of the game at the start of the call; 0 when it was never set.";
    "values.flag": value_bool(name: Name) -> Bool;
        Values, Single(|run, ask| {
            Ok(Some(Bool(crate::values::read_flag(run.sinks.values, ask.name(0)?))))
        }),
        "A flag of the game at the start of the call; `false` when it was never set.";

    // The settings of the person who plays. A simulation that depends on one is another one on
    // every machine.
    "settings.set_number": setting_set_number(name: Name, value: F64) -> Bool;
        Settings, Machine(|run, ask| {
            let value = crate::run_settings::SettingValue::Number(ask.number(0)?);
            Ok(Some(Bool(run.settings.set(run.sinks.settings, ask.name(0)?, value))))
        }),
        "Changes a setting that holds a number when the call ends well; whether it was taken.";
    "settings.set_text": setting_set_text(name: Name, text: Name) -> Bool;
        Settings, Machine(|run, ask| {
            let value = crate::run_settings::SettingValue::Text(ask.name(1)?.to_owned());
            Ok(Some(Bool(run.settings.set(run.sinks.settings, ask.name(0)?, value))))
        }),
        "Changes a setting that holds the name of a choice when the call ends well; whether it was taken.";
    "settings.number": setting_number(name: Name) -> F64;
        Settings, Machine(|run, ask| {
            Ok(Some(F64(crate::run_settings::read_setting(run.sinks.settings, ask.name(0)?))))
        }),
        "The number a setting holds; 0 for a text or no such setting.";
    "settings.is": setting_is(name: Name, text: Name) -> Bool;
        Settings, Machine(|run, ask| {
            let holds =
                crate::run_settings::setting_is(run.sinks.settings, ask.name(0)?, ask.name(1)?);
            Ok(Some(Bool(holds)))
        }),
        "Whether a setting holds this text.";

    // The game: its pause and its end.
    "game.pause": pause_game(pause: Bool) -> Bool;
        Game, Single(|run, ask| {
            run.wishes.pause = Some(ask.flag(0)?);
            Ok(Some(Bool(run.sinks.game.is_some())))
        }),
        "Pauses the game or goes on, from the next tick; whether the run can pause.";
    "game.paused": game_paused() -> Bool;
        Game, Single(|run, _| Ok(Some(Bool(run.sinks.game.is_some_and(super::super::game::GamePause::paused))))),
        "Whether this tick is paused.";
    "game.quit": quit_game() -> Bool;
        Game, Single(|run, _| {
            run.wishes.quit = true;
            Ok(Some(Bool(run.sinks.game.is_some())))
        }),
        "Ends the run after this tick; whether the run can end.";
    "game.restart": restart_game() -> Bool;
        Game, Single(restart),
        "Starts the game again as at the start of the run, after this tick and its saves; whether the run can.";

    // The prefabs of the project. The requests are carried out when the call ends well.
    "scene.spawn": spawn(prefab: Name, x: F64 "m", y: F64 "m", z: F64 "m") -> I64;
        Spawn, Single(|run, ask| {
            let (prefab, at) = (ask.name(0)?, ask.point(0)?);
            Ok(Some(I64(run.spawns.spawn(run.sinks.spawns, prefab, at))))
        }),
        "Makes a prefab at a place; the id of its first entity, or -1 when it is refused.";
    "scene.despawn": despawn(entity: I64) -> Bool;
        Spawn, Single(|run, ask| {
            Ok(Some(Bool(run.spawns.despawn(run.sinks.spawns, ask.int(0)?))))
        }),
        "Takes an entity and everything under it away; whether the request was taken.";
    "scene.preload": preload(prefab: Name);
        Spawn, Single(|run, ask| {
            crate::spawn::SpawnCalls::preload(run.sinks.spawns, ask.name(0)?);
            Ok(None)
        }),
        "Loads the models and the pictures of a prefab before its first spawn.";
    "scene.change": change_scene(scene: Str) -> Bool;
        Game, Single(|run, ask| {
            let [Str(scene)] = ask.values else {
                return Err(ask.wrong());
            };
            Ok(Some(Bool(run.spawns.change_scene(run.sinks.spawns, scene))))
        }),
        "Goes to another scene of the project, which starts as at the start of a run once it is loaded, after this tick at the earliest; false, and an error of the run, when there is no such file. A scene that does not load leaves the game in the one it has.";

    // The body of the entity. A request waits for the next physics step.
    "body.teleport": teleport(x: F64 "m", y: F64 "m", z: F64 "m") -> Bool;
        Physics, Single(teleport),
        "Moves the body to a place at once, its velocity cleared; whether it was taken.";
    "body.teleport_rotated": teleport_rotated(
        x: F64 "m", y: F64 "m", z: F64 "m", qx: F64, qy: F64, qz: F64, qw: F64) -> Bool;
        Physics, Single(teleport),
        "Moves and turns the body at once, by a unit quaternion; whether it was taken.";
    "body.set_velocity": set_velocity(x: F64 "m/s", y: F64 "m/s", z: F64 "m/s");
        Physics, Single(|run, ask| push(run, ask, BodyCall::Velocity)),
        "Sets the velocity of the body.";
    "body.set_angular_velocity": set_angular_velocity(
        x: F64 "rad/s", y: F64 "rad/s", z: F64 "rad/s");
        Physics, Single(|run, ask| push(run, ask, BodyCall::AngularVelocity)),
        "Sets the angular velocity of the body.";
    "body.push": add_impulse(x: F64 "N s", y: F64 "N s", z: F64 "N s");
        Physics, Single(|run, ask| push(run, ask, BodyCall::Impulse)),
        "Pushes the body at its centre of mass, once.";
    "body.add_force": add_force(x: F64 "N", y: F64 "N", z: F64 "N");
        Physics, Single(|run, ask| push(run, ask, BodyCall::Force)),
        "Pushes the body during the next step.";
    "body.velocity": body_velocity(axis: I32) -> F64 "m/s";
        Physics, Single(|run, ask| motion(run, ask, |m| m.linear)),
        "The velocity of the body along an axis (0, 1, 2 for x, y, z).";
    "body.angular_velocity": body_angular_velocity(axis: I32) -> F64 "rad/s";
        Physics, Single(|run, ask| motion(run, ask, |m| m.angular)),
        "The angular velocity of the body along an axis.";

    // The character of the entity: in place of the input map during the next step.
    "character.walk": character_walk(right: F64 "m/s", forward: F64 "m/s");
        Physics, Single(walk),
        "Walks the character along its own right and front.";
    "character.walk": character_walk(x: F64 "m/s", y: F64 "m/s", z: F64 "m/s");
        Physics, Single(walk),
        "Walks the character along the axes of the world; what is upwards does not count.";
    "character.jump": character_jump(height: F64 "m");
        Physics, Single(jump),
        "Jumps with the character as high as this, when it stands on something.";
    "character.grounded": character_grounded() -> Bool;
        Physics, Single(grounded),
        "Whether the character stood on something after the newest step.";

    // The contacts of the entity, as the newest physics step left them.
    "contacts.count": contact_count() -> I32;
        Physics, Single(count),
        "How many contacts the entity has.";
    "contacts.began": contact_began(index: I32) -> Bool;
        Physics, Single(|run, ask| Ok(Some(Bool(contact(run, ask)?.began)))),
        "Whether a contact began in the step.";
    "contacts.ended": contact_ended(index: I32) -> Bool;
        Physics, Single(|run, ask| Ok(Some(Bool(contact(run, ask)?.ended)))),
        "Whether a contact ended in the step.";
    "contacts.sensor": contact_sensor(index: I32) -> Bool;
        Physics, Single(|run, ask| Ok(Some(Bool(contact(run, ask)?.sensor)))),
        "Whether a contact only senses.";
    "contacts.other": contact_other(index: I32) -> I64;
        Physics, Single(|run, ask| {
            Ok(Some(I64(crate::contacts::entity_id(contact(run, ask)?.other))))
        }),
        "The id of the other entity of a contact.";
    "contacts.other_on": contact_other_on(index: I32, layer: Name) -> Bool;
        Physics, Single(other_on),
        "Whether the other entity of a contact is on a collision layer.";
    "contacts.point": contact_point(index: I32, axis: I32) -> F64 "m";
        Physics, Single(|run, ask| crate::contacts::part(run, ask, |c| c.point)),
        "The place of a contact in the world along an axis.";
    "contacts.normal": contact_normal(index: I32, axis: I32) -> F64;
        Physics, Single(|run, ask| crate::contacts::part(run, ask, |c| c.normal)),
        "The unit normal of a contact, from the other entity towards this one, along an axis.";
    "contacts.impulse": contact_impulse(index: I32) -> F64 "N s";
        Physics, Single(|run, ask| Ok(Some(F64(contact(run, ask)?.impulse)))),
        "The impulse of a contact in the step.";

    // Casts through the world the newest step left, and the hit of the last one.
    "physics.ray": ray_cast(
        x: F64 "m", y: F64 "m", z: F64 "m", dx: F64, dy: F64, dz: F64, distance: F64 "m",
        layers: Layers) -> Bool;
        Physics, Single(cast),
        "Casts a point along a direction; whether it hit a body of the layers.";
    "physics.sphere": sphere_cast(
        radius: F64 "m",
        x: F64 "m", y: F64 "m", z: F64 "m", dx: F64, dy: F64, dz: F64, distance: F64 "m",
        layers: Layers) -> Bool;
        Physics, Single(cast),
        "Casts a sphere along a direction; whether it hit a body of the layers.";
    "physics.box": box_cast(
        hx: F64 "m", hy: F64 "m", hz: F64 "m",
        x: F64 "m", y: F64 "m", z: F64 "m", dx: F64, dy: F64, dz: F64, distance: F64 "m",
        layers: Layers) -> Bool;
        Physics, Single(cast),
        "Casts a box of these half sizes along a direction; whether it hit a body of the layers.";
    "physics.capsule": capsule_cast(
        half_height: F64 "m", radius: F64 "m",
        x: F64 "m", y: F64 "m", z: F64 "m", dx: F64, dy: F64, dz: F64, distance: F64 "m",
        layers: Layers) -> Bool;
        Physics, Single(cast),
        "Casts an upright capsule along a direction; whether it hit a body of the layers.";
    "physics.hit_entity": hit_entity() -> I64;
        Physics, Single(|run, ask| {
            Ok(Some(I64(crate::contacts::entity_id(hit(run, ask)?.entity))))
        }),
        "The id of the entity the last cast hit.";
    "physics.hit_distance": hit_distance() -> F64 "m";
        Physics, Single(|run, ask| {
            Ok(Some(F64(crate::physics_calls::one_zero(hit(run, ask)?.distance))))
        }),
        "How far the last cast went.";
    "physics.hit_point": hit_point(axis: I32) -> F64 "m";
        Physics, Single(|run, ask| hit_part(run, ask, |h| h.point)),
        "The place the last cast hit, along an axis.";
    "physics.hit_normal": hit_normal(axis: I32) -> F64;
        Physics, Single(|run, ask| hit_part(run, ask, |h| h.normal)),
        "The unit normal of the surface the last cast hit, along an axis.";

    // The log. A line is written at once, in the category `game` or `game.<category>`.
    "log.trace": log_trace(text: Str);
        Log, Line(Severity::Trace), "Writes a line of the level trace.";
    "log.trace": log_trace(category: Name, text: Str);
        Log, Line(Severity::Trace), "Writes a line of the level trace in a category.";
    "log.debug": log_debug(text: Str);
        Log, Line(Severity::Debug), "Writes a line of the level debug.";
    "log.debug": log_debug(category: Name, text: Str);
        Log, Line(Severity::Debug), "Writes a line of the level debug in a category.";
    "log.info": log_info(text: Str);
        Log, Line(Severity::Info), "Writes a line of the level info.";
    "log.info": log_info(category: Name, text: Str);
        Log, Line(Severity::Info), "Writes a line of the level info in a category.";
    "log.warning": log_warning(text: Str);
        Log, Line(Severity::Warning), "Writes a line of the level warning.";
    "log.warning": log_warning(category: Name, text: Str);
        Log, Line(Severity::Warning), "Writes a line of the level warning in a category.";
    "log.error": log_error(text: Str);
        Log, Line(Severity::Error), "Writes a line of the level error.";
    "log.error": log_error(category: Name, text: Str);
        Log, Line(Severity::Error), "Writes a line of the level error in a category.";
    "log.enabled": log_enabled(level: Name) -> Bool;
        Log, Machine(enabled),
        "Whether a line of a level would be written now.";
    "log.enabled": log_enabled(level: Name, category: Name) -> Bool;
        Log, Machine(enabled),
        "Whether a line of a level would be written now in a category.";
]; // fixed: the calls of the scripts; a new one is a new row
