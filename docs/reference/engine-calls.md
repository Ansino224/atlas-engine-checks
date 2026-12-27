# Engine calls of a script

What a script can ask of the engine, in every language Atlas supports. Generated from the one table of calls by `atlas-ci regen`: do not edit.

- **Call** is the name of the call. AngelScript and Lua also know it by the older name below it.
- **Threads:** a call with `any` may be made by a script whose entities run on several threads. One with `one` is refused there; in a script that runs its entities in batches it ends the batch.
- **In C** is the function of `atlas.h` and the shape `find_call` takes.

## A module in C

The whole of a script that moves entities. The functions of `atlas.h` find the calls once and make them for the row that runs; the header says what each one takes, answers and refuses.

```c
/* scripts/mover.c: moves each entity along x by its speed, twice as fast while `run` is held. */
#include "atlas.h"

static AtlasEngine engine;

static int32_t tick(AtlasBatch *batch, AtlasFailure *failure)
{
    /* The columns, in the order of the leaves below. */
    double *x = (double *)batch->columns[0];
    const double *speed = (const double *)batch->columns[1];

    for (batch->row = batch->first; batch->row < batch->count; batch->row++) {
        uint32_t row = batch->row;
        uint8_t run = 0;
        int32_t status = atlas_input_down(&engine, batch, atlas_str("run"), &run);
        if (status != ATLAS_OK) return status;
        if (speed[row] < 0.0) return atlas_fail(failure, "a speed is not below 0", __LINE__);
        x[row] += speed[row] * (run ? 2.0 : 1.0) * batch->dt;
    }
    return ATLAS_OK;
}

ATLAS_EXPORT int32_t atlas_native_module_entry(const AtlasHostApi *api, AtlasNativeModuleInfo *out)
{
    static AtlasLeaf place[1], own[1];
    static AtlasComponent components[2];
    static AtlasScript mover;
    static const AtlasScript *scripts[1];

    /* An engine this header is not of may have less room: look before writing the rest. */
    out->abi_major = ATLAS_ABI_MAJOR;
    out->api_level = ATLAS_API_LEVEL;
    if (out->size < sizeof(AtlasNativeModuleInfo)) return ATLAS_ERR_VERSION;
    if (atlas_engine_find(&engine, api) != ATLAS_OK) return ATLAS_ERR_VERSION;

    /* Read and written back. */
    place[0].path = atlas_str("translation.x");
    place[0].type = ATLAS_LEAF_F64;
    place[0].write = 1;
    components[0].name = atlas_str("LocalTransform");
    components[0].leaves = place;
    components[0].leaves_len = 1;
    components[0].write = 1;
    /* Only read. */
    own[0].path = atlas_str("speed");
    own[0].type = ATLAS_LEAF_F64;
    components[1].name = atlas_str("Mover");
    components[1].leaves = own;
    components[1].leaves_len = 1;

    mover.size = sizeof(AtlasScript);
    mover.file = atlas_str("scripts/mover.c");
    mover.components = components;
    mover.components_len = 2;
    mover.tick = tick;
    scripts[0] = &mover;

    out->size = sizeof(AtlasNativeModuleInfo);
    out->scripts_len = 1;
    out->scripts = scripts;
    return ATLAS_OK;
}
```

## tick

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `tick.length`<br>`dt` | The simulated time since the script last ran. | nothing | a number, in s | any | `atlas_tick_length`<br>`>f64` |

## math

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `math.sin`<br>`sin` | The sine of an angle, the same bits on every machine. | `angle`: a number, in rad | a number | any | `atlas_math_sin`<br>`f64>f64` |
| `math.cos`<br>`cos` | The cosine of an angle, the same bits on every machine. | `angle`: a number, in rad | a number | any | `atlas_math_cos`<br>`f64>f64` |
| `math.tan`<br>`tan` | The tangent of an angle. | `angle`: a number, in rad | a number | any | `atlas_math_tan`<br>`f64>f64` |
| `math.asin`<br>`asin` | The angle of a sine, from -pi/2 to pi/2; `NaN` outside -1 to 1. | `sine`: a number | a number, in rad | any | `atlas_math_asin`<br>`f64>f64` |
| `math.acos`<br>`acos` | The angle of a cosine, from 0 to pi; `NaN` outside -1 to 1. | `cosine`: a number | a number, in rad | any | `atlas_math_acos`<br>`f64>f64` |
| `math.atan`<br>`atan` | The angle of a tangent, from -pi/2 to pi/2. | `tangent`: a number | a number, in rad | any | `atlas_math_atan`<br>`f64>f64` |
| `math.atan2`<br>`atan2` | The angle of the point (x, y) from the x axis, from -pi to pi. | `y`: a number<br>`x`: a number | a number, in rad | any | `atlas_math_atan2`<br>`f64,f64>f64` |
| `math.exp`<br>`exp` | The number e raised to a power. | `power`: a number | a number | any | `atlas_math_exp`<br>`f64>f64` |
| `math.log`<br>`log` | The natural logarithm; `NaN` below zero. | `value`: a number | a number | any | `atlas_math_log`<br>`f64>f64` |
| `math.pow`<br>`pow` | A number raised to a power, as `**` between numbers. | `base`: a number<br>`power`: a number | a number | any | `atlas_math_pow`<br>`f64,f64>f64` |
| `math.powi`<br>`powi` | A number raised to a whole power by multiplying it, as `**` by an integer. | `base`: a number<br>`power`: a whole number | a number | any | `atlas_math_powi`<br>`f64,i32>f64` |
| `math.sqrt`<br>`sqrt` | The square root, to the nearest number; `NaN` below zero. | `value`: a number | a number | any | `atlas_math_sqrt`<br>`f64>f64` |
| `math.abs`<br>`abs` | An integer without its sign; the smallest one stays as it is, as `-x` leaves it. | `value`: a whole number | a whole number | any | `atlas_math_abs_i32`<br>`i32>i32` |
| `math.abs`<br>`abs` | An integer without its sign; the smallest one stays as it is, as `-x` leaves it. | `value`: a whole number | a whole number | any | `atlas_math_abs_i64`<br>`i64>i64` |
| `math.abs`<br>`abs` | A number without its sign. | `value`: a number | a number | any | `atlas_math_abs_f64`<br>`f64>f64` |
| `math.floor`<br>`floor` | The greatest whole number that is not above a number. | `value`: a number | a number | any | `atlas_math_floor`<br>`f64>f64` |
| `math.ceil`<br>`ceil` | The least whole number that is not below a number. | `value`: a number | a number | any | `atlas_math_ceil`<br>`f64>f64` |
| `math.min`<br>`min` | The lower of two integers. | `a`: a whole number<br>`b`: a whole number | a whole number | any | `atlas_math_min_i32`<br>`i32,i32>i32` |
| `math.min`<br>`min` | The lower of two integers. | `a`: a whole number<br>`b`: a whole number | a whole number | any | `atlas_math_min_i64`<br>`i64,i64>i64` |
| `math.min`<br>`min` | The lower of two numbers: `NaN` if one is, and -0 is below 0. | `a`: a number<br>`b`: a number | a number | any | `atlas_math_min_f64`<br>`f64,f64>f64` |
| `math.max`<br>`max` | The higher of two integers. | `a`: a whole number<br>`b`: a whole number | a whole number | any | `atlas_math_max_i32`<br>`i32,i32>i32` |
| `math.max`<br>`max` | The higher of two integers. | `a`: a whole number<br>`b`: a whole number | a whole number | any | `atlas_math_max_i64`<br>`i64,i64>i64` |
| `math.max`<br>`max` | The higher of two numbers: `NaN` if one is, and 0 is above -0. | `a`: a number<br>`b`: a number | a number | any | `atlas_math_max_f64`<br>`f64,f64>f64` |
| `math.clamp`<br>`clamp` | An integer kept between two; `high` when `low` is above it. | `value`: a whole number<br>`low`: a whole number<br>`high`: a whole number | a whole number | any | `atlas_math_clamp_i32`<br>`i32,i32,i32>i32` |
| `math.clamp`<br>`clamp` | An integer kept between two; `high` when `low` is above it. | `value`: a whole number<br>`low`: a whole number<br>`high`: a whole number | a whole number | any | `atlas_math_clamp_i64`<br>`i64,i64,i64>i64` |
| `math.clamp`<br>`clamp` | A number kept between two; `high` when `low` is above it, `NaN` if one of the three is. | `value`: a number<br>`low`: a number<br>`high`: a number | a number | any | `atlas_math_clamp_f64`<br>`f64,f64,f64>f64` |

## text

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `text.of_int`<br>`text_of_int` | The text of an integer. | `value`: a whole number | a text | any | `atlas_text_of_int`<br>`i64>text` |
| `text.of_float`<br>`text_of_float` | The shortest text that `float_of_text` reads back as the same number: `2.0`, `0.1`, `1e21`. | `value`: a number | a text | any | `atlas_text_of_float`<br>`f64>text` |
| `text.to_float`<br>`float_of_text` | The number a text is; a text that is none ends the call. | `text`: a text | a number | any | `atlas_text_to_float`<br>`text>f64` |

## input

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `input.value`<br>`action_value` | The value of an action in the tick, after its dead zone. | `action`: a name | a number | any | `atlas_input_value`<br>`name>f64` |
| `input.down`<br>`action_down` | Whether an action is held. | `action`: a name | yes or no | any | `atlas_input_down`<br>`name>bool` |
| `input.pressed`<br>`action_pressed` | Whether an action went down since the tick before. | `action`: a name | yes or no | any | `atlas_input_pressed`<br>`name>bool` |
| `input.released`<br>`action_released` | Whether an action went up since the tick before. | `action`: a name | yes or no | any | `atlas_input_released`<br>`name>bool` |
| `input.vector`<br>`action_vector` | A vector of the input map in the tick along an axis: 0 to the right, 1 forward. | `vector`: a name<br>`axis`: a whole number | a number | one | `atlas_input_vector`<br>`name,i32>f64` |

## ui

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `ui.event`<br>`ui_event` | Whether a button of the interface raised this event in the tick. | `event`: a name | yes or no | any | `atlas_ui_event`<br>`name>bool` |
| `ui.show`<br>`ui_show` | Shows a screen when the call ends well; whether there is such a screen. | `screen`: a name | yes or no | one | `atlas_ui_show`<br>`name>bool` |
| `ui.hide`<br>`ui_hide` | Hides a screen when the call ends well; whether there is such a screen. | `screen`: a name | yes or no | one | `atlas_ui_hide`<br>`name>bool` |
| `ui.shown`<br>`ui_shown` | Whether a screen is shown. | `screen`: a name | yes or no | one | `atlas_ui_shown`<br>`name>bool` |
| `ui.set_text`<br>`ui_set_text` | Gives a label or a button without a binding its text, by its key or its key path, in every screen that has it; whether there is one. | `label`: a name<br>`text`: a text | yes or no | one | `atlas_ui_set_text`<br>`name,text>bool` |

## sound

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `sound.play`<br>`sound_play` | Plays a sound file or a sound asset; its handle. | `sound`: a name | a handle | one | `atlas_sound_play`<br>`name>u64` |
| `sound.play_at`<br>`sound_play_at` | Plays a sound at a place in the world; its handle. | `sound`: a name<br>`x`: a number, in m<br>`y`: a number, in m<br>`z`: a number, in m | a handle | one | `atlas_sound_play_at`<br>`name,f64,f64,f64>u64` |
| `sound.stop`<br>`sound_stop` | Stops a sound. | `handle`: a handle | nothing | one | `atlas_sound_stop`<br>`u64>` |
| `sound.set_volume`<br>`sound_volume` | Sets the volume of a sound; 1 is as recorded. | `handle`: a handle<br>`volume`: a number | nothing | one | `atlas_sound_set_volume`<br>`u64,f64>` |
| `sound.set_pitch`<br>`sound_pitch` | Sets the speed a sound plays at; 1 is as recorded. | `handle`: a handle<br>`pitch`: a number | nothing | one | `atlas_sound_set_pitch`<br>`u64,f64>` |
| `sound.set_position`<br>`sound_position` | Moves a sound to a place in the world. | `handle`: a handle<br>`x`: a number, in m<br>`y`: a number, in m<br>`z`: a number, in m | nothing | one | `atlas_sound_set_position`<br>`u64,f64,f64,f64>` |
| `sound.set_bus`<br>`sound_bus` | Sends a sound to a bus of the mixer. | `handle`: a handle<br>`bus`: a name | nothing | one | `atlas_sound_set_bus`<br>`u64,name>` |
| `sound.playing`<br>`sound_playing` | Whether a sound has not ended, by its simulated length: the same in a replay. | `handle`: a handle | yes or no | one | `atlas_sound_playing`<br>`u64>bool` |
| `sound.clip`<br>`sound_clip` | The clip of its sound asset a sound chose; -1 when it is not known. | `handle`: a handle | a whole number | one | `atlas_sound_clip`<br>`u64>i32` |

## save

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `save.slot`<br>`save_slot` | Saves the whole run to a slot; whether the run takes the request. | `slot`: a name | yes or no | one | `atlas_save_slot`<br>`name>bool` |
| `save.slot_as`<br>`save_slot_as` | Saves to a slot what a save kind of the project keeps; `false` for an unknown kind. | `slot`: a name<br>`kind`: a name | yes or no | one | `atlas_save_slot_as`<br>`name,name>bool` |
| `save.began_from_one`<br>`run_from_save` | Whether the run, as it stands, began from the load of a save. | nothing | yes or no | one | `atlas_save_began_from_one`<br>`>bool` |
| `save.load`<br>`load_slot` | Loads the save of a slot; `false` for a slot without one. | `slot`: a name | yes or no | one | `atlas_save_load`<br>`name>bool` |
| `save.delete`<br>`delete_slot` | Deletes every file of a slot; whether the run takes the request. | `slot`: a name | yes or no | one | `atlas_save_delete`<br>`name>bool` |
| `save.exists`<br>`slot_exists` | Whether a slot has a save. | `slot`: a name | yes or no | one | `atlas_save_exists`<br>`name>bool` |

## animation

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `animation.set_number`<br>`anim_set_float` | Sets a number of the animation graph. | `parameter`: a name<br>`value`: a number | nothing | any | `atlas_animation_set_number`<br>`name,f64>` |
| `animation.set_flag`<br>`anim_set_bool` | Sets a flag of the animation graph. | `parameter`: a name<br>`value`: yes or no, 1 or 0 | nothing | any | `atlas_animation_set_flag`<br>`name,bool>` |
| `animation.trigger`<br>`anim_trigger` | Pulls a trigger of the animation graph. | `parameter`: a name | nothing | any | `atlas_animation_trigger`<br>`name>` |

## entity

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `entity.play`<br>`entity_play` | Plays a clip of the Animator of the entity from its start. | `clip`: a name | nothing | one | `atlas_entity_play`<br>`name>` |
| `entity.rotate_y`<br>`entity_rotate_y` | Turns the entity about the vertical of its parent, to the left for a positive angle. | `angle`: a number, in rad | nothing | one | `atlas_entity_rotate_y`<br>`f64>` |
| `entity.face`<br>`entity_face` | Turns the entity as entity_rotate_y does until its front (-z) is along a direction of the world, by an angle at most. | `x`: a number<br>`y`: a number<br>`z`: a number<br>`turn`: a number, in rad | nothing | one | `atlas_entity_face`<br>`f64,f64,f64,f64>` |

## random

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `random.real`<br>`random_real` | The next random number of the call, from 0 up to 1 without it. | nothing | a number | one | `atlas_random_real`<br>`>f64` |
| `random.in_circle`<br>`random_in_circle` | Draws a random place on the ground within a distance of the origin, which random_point reads. | `radius`: a number, in m | nothing | one | `atlas_random_in_circle`<br>`f64>` |
| `random.point`<br>`random_point` | The place random_in_circle drew last in the call, along an axis (0, 1, 2 for x, y, z). | `axis`: a whole number | a number, in m | one | `atlas_random_point`<br>`i32>f64` |

## pointer

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `pointer.hold`<br>`pointer_hold` | Hides the mouse pointer and holds it in place, or lets it go; whether it is held now. | `hold`: yes or no, 1 or 0 | yes or no | one | `atlas_pointer_hold`<br>`bool>bool` |
| `pointer.held`<br>`pointer_held` | Whether the mouse pointer is held. | nothing | yes or no | one | `atlas_pointer_held`<br>`>bool` |

## values

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `values.set_number`<br>`value_set_number` | Sets a number of the game when the call ends well; whether it was taken. | `name`: a name<br>`value`: a number | yes or no | one | `atlas_values_set_number`<br>`name,f64>bool` |
| `values.set_flag`<br>`value_set_bool` | Sets a flag of the game when the call ends well; whether it was taken. | `name`: a name<br>`value`: yes or no, 1 or 0 | yes or no | one | `atlas_values_set_flag`<br>`name,bool>bool` |
| `values.number`<br>`value_number` | A number of the game at the start of the call; 0 when it was never set. | `name`: a name | a number | one | `atlas_values_number`<br>`name>f64` |
| `values.flag`<br>`value_bool` | A flag of the game at the start of the call; `false` when it was never set. | `name`: a name | yes or no | one | `atlas_values_flag`<br>`name>bool` |

## settings

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `settings.set_number`<br>`setting_set_number` | Changes a setting that holds a number when the call ends well; whether it was taken. | `name`: a name<br>`value`: a number | yes or no | one | `atlas_settings_set_number`<br>`name,f64>bool` |
| `settings.set_text`<br>`setting_set_text` | Changes a setting that holds the name of a choice when the call ends well; whether it was taken. | `name`: a name<br>`text`: a name | yes or no | one | `atlas_settings_set_text`<br>`name,name>bool` |
| `settings.number`<br>`setting_number` | The number a setting holds; 0 for a text or no such setting. | `name`: a name | a number | one | `atlas_settings_number`<br>`name>f64` |
| `settings.is`<br>`setting_is` | Whether a setting holds this text. | `name`: a name<br>`text`: a name | yes or no | one | `atlas_settings_is`<br>`name,name>bool` |

## game

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `game.pause`<br>`pause_game` | Pauses the game or goes on, from the next tick; whether the run can pause. | `pause`: yes or no, 1 or 0 | yes or no | one | `atlas_game_pause`<br>`bool>bool` |
| `game.paused`<br>`game_paused` | Whether this tick is paused. | nothing | yes or no | one | `atlas_game_paused`<br>`>bool` |
| `game.quit`<br>`quit_game` | Ends the run after this tick; whether the run can end. | nothing | yes or no | one | `atlas_game_quit`<br>`>bool` |
| `game.restart`<br>`restart_game` | Starts the game again as at the start of the run, after this tick and its saves; whether the run can. | nothing | yes or no | one | `atlas_game_restart`<br>`>bool` |

## scene

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `scene.spawn`<br>`spawn` | Makes a prefab at a place; the id of its first entity, or -1 when it is refused. | `prefab`: a name<br>`x`: a number, in m<br>`y`: a number, in m<br>`z`: a number, in m | a whole number | one | `atlas_scene_spawn`<br>`name,f64,f64,f64>i64` |
| `scene.despawn`<br>`despawn` | Takes an entity and everything under it away; whether the request was taken. | `entity`: a whole number | yes or no | one | `atlas_scene_despawn`<br>`i64>bool` |
| `scene.preload`<br>`preload` | Loads the models and the pictures of a prefab before its first spawn. | `prefab`: a name | nothing | one | `atlas_scene_preload`<br>`name>` |

## body

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `body.teleport`<br>`teleport` | Moves the body to a place at once, its velocity cleared; whether it was taken. | `x`: a number, in m<br>`y`: a number, in m<br>`z`: a number, in m | yes or no | one | `atlas_body_teleport`<br>`f64,f64,f64>bool` |
| `body.teleport_rotated`<br>`teleport_rotated` | Moves and turns the body at once, by a unit quaternion; whether it was taken. | `x`: a number, in m<br>`y`: a number, in m<br>`z`: a number, in m<br>`qx`: a number<br>`qy`: a number<br>`qz`: a number<br>`qw`: a number | yes or no | one | `atlas_body_teleport_rotated`<br>`f64,f64,f64,f64,f64,f64,f64>bool` |
| `body.set_velocity`<br>`set_velocity` | Sets the velocity of the body. | `x`: a number, in m/s<br>`y`: a number, in m/s<br>`z`: a number, in m/s | nothing | one | `atlas_body_set_velocity`<br>`f64,f64,f64>` |
| `body.set_angular_velocity`<br>`set_angular_velocity` | Sets the angular velocity of the body. | `x`: a number, in rad/s<br>`y`: a number, in rad/s<br>`z`: a number, in rad/s | nothing | one | `atlas_body_set_angular_velocity`<br>`f64,f64,f64>` |
| `body.push`<br>`add_impulse` | Pushes the body at its centre of mass, once. | `x`: a number, in N s<br>`y`: a number, in N s<br>`z`: a number, in N s | nothing | one | `atlas_body_push`<br>`f64,f64,f64>` |
| `body.add_force`<br>`add_force` | Pushes the body during the next step. | `x`: a number, in N<br>`y`: a number, in N<br>`z`: a number, in N | nothing | one | `atlas_body_add_force`<br>`f64,f64,f64>` |
| `body.velocity`<br>`body_velocity` | The velocity of the body along an axis (0, 1, 2 for x, y, z). | `axis`: a whole number | a number, in m/s | one | `atlas_body_velocity`<br>`i32>f64` |
| `body.angular_velocity`<br>`body_angular_velocity` | The angular velocity of the body along an axis. | `axis`: a whole number | a number, in rad/s | one | `atlas_body_angular_velocity`<br>`i32>f64` |

## character

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `character.walk`<br>`character_walk` | Walks the character along its own right and front. | `right`: a number, in m/s<br>`forward`: a number, in m/s | nothing | one | `atlas_character_walk_right_forward`<br>`f64,f64>` |
| `character.walk`<br>`character_walk` | Walks the character along the axes of the world; what is upwards does not count. | `x`: a number, in m/s<br>`y`: a number, in m/s<br>`z`: a number, in m/s | nothing | one | `atlas_character_walk_x_y_z`<br>`f64,f64,f64>` |
| `character.jump`<br>`character_jump` | Jumps with the character as high as this, when it stands on something. | `height`: a number, in m | nothing | one | `atlas_character_jump`<br>`f64>` |
| `character.grounded`<br>`character_grounded` | Whether the character stood on something after the newest step. | nothing | yes or no | one | `atlas_character_grounded`<br>`>bool` |

## contacts

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `contacts.count`<br>`contact_count` | How many contacts the entity has. | nothing | a whole number | one | `atlas_contacts_count`<br>`>i32` |
| `contacts.began`<br>`contact_began` | Whether a contact began in the step. | `index`: a whole number | yes or no | one | `atlas_contacts_began`<br>`i32>bool` |
| `contacts.ended`<br>`contact_ended` | Whether a contact ended in the step. | `index`: a whole number | yes or no | one | `atlas_contacts_ended`<br>`i32>bool` |
| `contacts.sensor`<br>`contact_sensor` | Whether a contact only senses. | `index`: a whole number | yes or no | one | `atlas_contacts_sensor`<br>`i32>bool` |
| `contacts.other`<br>`contact_other` | The id of the other entity of a contact. | `index`: a whole number | a whole number | one | `atlas_contacts_other`<br>`i32>i64` |
| `contacts.other_on`<br>`contact_other_on` | Whether the other entity of a contact is on a collision layer. | `index`: a whole number<br>`layer`: a name | yes or no | one | `atlas_contacts_other_on`<br>`i32,name>bool` |
| `contacts.point`<br>`contact_point` | The place of a contact in the world along an axis. | `index`: a whole number<br>`axis`: a whole number | a number, in m | one | `atlas_contacts_point`<br>`i32,i32>f64` |
| `contacts.normal`<br>`contact_normal` | The unit normal of a contact, from the other entity towards this one, along an axis. | `index`: a whole number<br>`axis`: a whole number | a number | one | `atlas_contacts_normal`<br>`i32,i32>f64` |
| `contacts.impulse`<br>`contact_impulse` | The impulse of a contact in the step. | `index`: a whole number | a number, in N s | one | `atlas_contacts_impulse`<br>`i32>f64` |

## physics

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `physics.ray`<br>`ray_cast` | Casts a point along a direction; whether it hit a body of the layers. | `x`: a number, in m<br>`y`: a number, in m<br>`z`: a number, in m<br>`dx`: a number<br>`dy`: a number<br>`dz`: a number<br>`distance`: a number, in m<br>`layers`: names of collision layers with commas between, empty for all | yes or no | one | `atlas_physics_ray`<br>`f64,f64,f64,f64,f64,f64,f64,layers>bool` |
| `physics.sphere`<br>`sphere_cast` | Casts a sphere along a direction; whether it hit a body of the layers. | `radius`: a number, in m<br>`x`: a number, in m<br>`y`: a number, in m<br>`z`: a number, in m<br>`dx`: a number<br>`dy`: a number<br>`dz`: a number<br>`distance`: a number, in m<br>`layers`: names of collision layers with commas between, empty for all | yes or no | one | `atlas_physics_sphere`<br>`f64,f64,f64,f64,f64,f64,f64,f64,layers>bool` |
| `physics.box`<br>`box_cast` | Casts a box of these half sizes along a direction; whether it hit a body of the layers. | `hx`: a number, in m<br>`hy`: a number, in m<br>`hz`: a number, in m<br>`x`: a number, in m<br>`y`: a number, in m<br>`z`: a number, in m<br>`dx`: a number<br>`dy`: a number<br>`dz`: a number<br>`distance`: a number, in m<br>`layers`: names of collision layers with commas between, empty for all | yes or no | one | `atlas_physics_box`<br>`f64,f64,f64,f64,f64,f64,f64,f64,f64,f64,layers>bool` |
| `physics.capsule`<br>`capsule_cast` | Casts an upright capsule along a direction; whether it hit a body of the layers. | `half_height`: a number, in m<br>`radius`: a number, in m<br>`x`: a number, in m<br>`y`: a number, in m<br>`z`: a number, in m<br>`dx`: a number<br>`dy`: a number<br>`dz`: a number<br>`distance`: a number, in m<br>`layers`: names of collision layers with commas between, empty for all | yes or no | one | `atlas_physics_capsule`<br>`f64,f64,f64,f64,f64,f64,f64,f64,f64,layers>bool` |
| `physics.hit_entity`<br>`hit_entity` | The id of the entity the last cast hit. | nothing | a whole number | one | `atlas_physics_hit_entity`<br>`>i64` |
| `physics.hit_distance`<br>`hit_distance` | How far the last cast went. | nothing | a number, in m | one | `atlas_physics_hit_distance`<br>`>f64` |
| `physics.hit_point`<br>`hit_point` | The place the last cast hit, along an axis. | `axis`: a whole number | a number, in m | one | `atlas_physics_hit_point`<br>`i32>f64` |
| `physics.hit_normal`<br>`hit_normal` | The unit normal of the surface the last cast hit, along an axis. | `axis`: a whole number | a number | one | `atlas_physics_hit_normal`<br>`i32>f64` |

## log

| Call | What it does | Takes | Answers | Threads | In C |
|---|---|---|---|---|---|
| `log.trace`<br>`log_trace` | Writes a line of the level trace. | `text`: a text | nothing | any | `atlas_log_trace_text`<br>`text>` |
| `log.trace`<br>`log_trace` | Writes a line of the level trace in a category. | `category`: a name<br>`text`: a text | nothing | any | `atlas_log_trace_category_text`<br>`name,text>` |
| `log.debug`<br>`log_debug` | Writes a line of the level debug. | `text`: a text | nothing | any | `atlas_log_debug_text`<br>`text>` |
| `log.debug`<br>`log_debug` | Writes a line of the level debug in a category. | `category`: a name<br>`text`: a text | nothing | any | `atlas_log_debug_category_text`<br>`name,text>` |
| `log.info`<br>`log_info` | Writes a line of the level info. | `text`: a text | nothing | any | `atlas_log_info_text`<br>`text>` |
| `log.info`<br>`log_info` | Writes a line of the level info in a category. | `category`: a name<br>`text`: a text | nothing | any | `atlas_log_info_category_text`<br>`name,text>` |
| `log.warning`<br>`log_warning` | Writes a line of the level warning. | `text`: a text | nothing | any | `atlas_log_warning_text`<br>`text>` |
| `log.warning`<br>`log_warning` | Writes a line of the level warning in a category. | `category`: a name<br>`text`: a text | nothing | any | `atlas_log_warning_category_text`<br>`name,text>` |
| `log.error`<br>`log_error` | Writes a line of the level error. | `text`: a text | nothing | any | `atlas_log_error_text`<br>`text>` |
| `log.error`<br>`log_error` | Writes a line of the level error in a category. | `category`: a name<br>`text`: a text | nothing | any | `atlas_log_error_category_text`<br>`name,text>` |
| `log.enabled`<br>`log_enabled` | Whether a line of a level would be written now. | `level`: a name | yes or no | one | `atlas_log_enabled_level`<br>`name>bool` |
| `log.enabled`<br>`log_enabled` | Whether a line of a level would be written now in a category. | `level`: a name<br>`category`: a name | yes or no | one | `atlas_log_enabled_level_category`<br>`name,name>bool` |
