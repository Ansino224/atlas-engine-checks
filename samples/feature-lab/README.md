# Feature lab

A test ground for the engine: the mannequin player of `samples/third-person` (same model, clips,
locomotion graph, input map and the scripts `player.as`, `camera.as`, `sounds.as` and `respawn.as`) walks
through one zone per engine feature that is merged. Each zone has a sign in the world (a board
with its word in block letters, `models/signs/`) and one short scenario under `tests/`, run at
one and at four simulation threads against a golden replay. It is a data project: scenes,
documents, assets and scripts, no Rust crate. The one zone that needs a crate, `loads/`, is a
project of its own.

```text
atlas check samples/feature-lab                        # the project loads
atlas test samples/feature-lab                         # every zone's scenario
atlas test samples/feature-lab --filter materials      # one zone
atlas run samples/feature-lab --window                 # walk it (WASD or the left stick, the right mouse button dragged or the right stick orbits the camera, Space jumps, Shift locks)
```

## The scene in the Hierarchy

`scenes/lab.atl` opens as five sections (root Folders with a `place` list): World, Lighting,
Cameras, Interface and Audio (empty, the lab has no sound source). World holds the ground (a
Group), the player and one Group per zone with the zone's parts, its sign and its post. Every
Group stays at the origin: the place of what is in it, which the scripts read and write, is its
place in the world.

## Zones

The player starts at the origin facing -z (the stairs).

| Zone | Where | Feature | Scenario | What it checks |
|---|---|---|---|---|
| stairs | ahead (-z); ramps at x -4 and -8 | the character controller: 0.2 m steps, a 25 degree ramp it climbs, a 40 degree ramp it does not | `stairs_and_slopes` | on the landing (y 1.92); stopped at the foot of the 40 degree ramp |
| materials | right, far (+x, -z) | physics materials (PX-1 combine rules, PX-2 `physics_material` documents in `physics/`) | `materials` | the crate on ice slides off, the crate on glue holds, the ball over rubber bounces, the plain one rests |
| platforms | left, behind (-x, +z) | kinematic bodies moved by a behaviour each (`scripts/shuttle.as`, `scripts/turntable.as`): a moving platform and a turntable, each carrying a crate; select one and change its speed in the Inspector | `platforms` | the platform's place after three seconds; the crate rode with it |
| teleport | pad A behind the start, pad B at x 12, z 10 | `teleport` from a script (L-runtime-42), `scripts/pads.as` | `teleport` | the player who steps on pad A stands before pad B |
| bounds | the pit right of the start | world bounds and kill height (EP-6) in `settings.atl`; `scripts/respawn.as`; `scripts/pitcrate.as` brings the crate back | `world_bounds` | twice: the pushed crate falls into the pit and is back by the pit; the player is back at the start |
| animation | left of the start | the locomotion graph: idle, a walk blended by speed, jump | `animation` | the pose hash every 5 ticks; in the air and landed |
| sound and HUD | left of the start | the feet's sound asset and the HUD, as in `samples/third-person` | `sound_and_hud` | the HUD shows; the clips of the feet are pinned by a test of `atlas-test` |
| crowd | left, far (-x, -z) | a scene with many entities: 144 pillars drawn only; open the scene in the Studio and press F3 in the Scene viewport for the stats plate (PD-1: frame time, draws, triangles, entities) | `crowd` | the run is the same at 1 and 4 threads; the draw count is checked by a test of `atlas-test` |
| shift lock | anywhere; its sign right of the way back to pad A (+x, +z) | `pointer_hold` from a script: Shift (or the right stick's click) makes the player face where the camera looks at once, walking or not, and the camera stands over the right shoulder looking along the player's heading, so forward walks straight away from it; the pointer is held hidden while the lock is on or the right mouse button orbits, and free otherwise; turning the lock off, the pause menu (P), focus loss or a run pause let it go; Escape is the game's key and keeps it (RK-1) | `shift_lock` | the player faces the camera's yaw after a turn; the camera 1.5 m right of the line behind it, and back behind once the lock is off |
| surfaces | left, far behind (-x, +z) | material types with a surface written in the project (SH-4): `materials/rock.material-type.atl` and `shaders/rock.wgsl`, three materials of it and one of the engine's `standard` type on one model (`Mesh.material`); change the shader or a value while `atlas run` shows the lab and the rocks change | `surfaces` | the rocks stand; each is drawn with its own material (a test of `atlas-test`) |
| bodies | right, behind (+x, +z) | body parameters (PX-3): `gravity_scale`, `linear_damping`, `lock_rotation` and `mass` of `RigidBody` | `body_parameters` | the crate with no gravity floats; the damped crate falls slowly; the locked pole stays up, the other tips over; a ball down a ramp knocks the light crate (2 kg) away and hardly moves the heavy one (200 kg), which the player can push too |
| menus | anywhere (P / Start); sign left of the start | the pause menu of `samples/third-person` (`scripts/menu.as`, `ui/pause*.atl`): resume, save and load the slot `pause`, the volume options; the open menu pauses the game (GS-2a `pause_game`, the menu runs in `tick_paused`) | `menus` | the menu and the options open and close; the player does not walk while the menu is open; Load before any Save keeps the menu and shows "No save yet"; Load after Save closes it |
| root motion | its own project, `root_motion/` (the lab's `player.as` would tick its characters): `atlas run samples/feature-lab/root_motion --window` | `RootMotion` (AN-7, AN-8): the clips of `models/strider.glb` (written by `tests/strider.py`) move and turn two characters through their `CharacterController` | `root_motion/tests/root_motion`: `atlas test samples/feature-lab/root_motion` | the patrol is at the corners of its square and back at its start; the wall stops the marcher |
| path follow | its own project, `path_follow/` (the lab's scripts tick every `CharacterController`): `atlas run samples/feature-lab/path_follow --window` | `NavArea` and `PathFollower` (NAV-3): a character walks by itself to its goal over a grid baked from the static colliders, and `scripts/patrol.as` sends it back; another one has no way to its goal | `path_follow/tests/path_follow`: `atlas test samples/feature-lab/path_follow` | round the end of the wall, on the high step, back at the start; the other one is `blocked` and stays |
| joints | its own project, `joints/` (so its bodies change no other zone's replay): `atlas run samples/feature-lab/joints --window` | `Joint` (PH-12, PH-13): a door on a motorised hinge, a lift on a slider, a chain of ropes, a weight on a spring and a shelf that breaks off | `joints/tests/joints`: `atlas test samples/feature-lab/joints` | the shelf holds until the crate falls on it, then `Joint.broken`; the door is open at 80 degrees, the lift is up with its crate, the chain and the weight hang |
| one way | its own project, `one_way/`: `atlas run samples/feature-lab/one_way --window` (A and D walk, Space jumps, C drops) | `Collider.one_way` and `Collider.surface_velocity` (PH-14): two shelves held from above only, a belt with a stack of crates and a belt that climbs to a ledge | `one_way/tests/one_way`: `atlas test samples/feature-lab/one_way` | the character jumps up through both shelves and drops down again with `drop`; the stack rides to the end of its belt and falls off, the other crate reaches the ledge |
| camera stack | its own project, `camera_stack/` (a camera layer draws over the whole window, so in the lab it would cover every zone): `atlas run samples/feature-lab/camera_stack --window` | `RenderLayers` and `CameraLayer` (SCP-5): a gauge of blocks on the layer `hud`, drawn over the world by a second camera; a view texture (SCP-6): a third camera looks down at the world and the image `view:map` of `ui/map.atl` shows it in the corner | `camera_stack/tests/camera_stack`: `atlas test samples/feature-lab/camera_stack` | the picture of the gauge over the world and of the map in the corner |
| behaviours | its own project, `behaviours/` (it has prefabs, which the lab does not need): `atlas run samples/feature-lab/behaviours --window` | behaviour scripts with exported fields (IN-2, IN-3, IN-4): `scripts/Shuttle.as` and the same in Lua, `scripts/Glide.lua`, on several entities with values of their own; an instance of a prefab with an override, and a spawner that makes copies of it. In the Studio select *AngelScript, fast* or *Lua, fast* and change *Speed*, *Reach* or *Turns*; *Turn speed* is in the Complete mode | `behaviours/tests/behaviours`: `atlas test samples/feature-lab/behaviours` | each one is where its own values put it; both languages agree; the instance has its override and the copies the values of the prefab |
| AtlasScript | its own project, `atlasscript/` (its systems would run for the lab's entities): `atlas run samples/feature-lab/atlasscript --window` | the engine's own language (ATS-2): `scripts/columns.ats` moves a row of columns beside the same row moved by `scripts/Wave.as`, and `scripts/bin.ats` takes away each crate that sinks into the bin (`despawn`, in a project without prefabs). Change `HEIGHT` or `BEAT` in `columns.ats` while it plays | `atlasscript/tests/atlasscript`: `atlas test samples/feature-lab/atlasscript` | both rows are as high at the same moment; the five crates are gone |
| loads | its own project with a crate, `loads/` (needs Rust, like `samples/rp1-0`): `atlas run samples/feature-lab/loads --window` | loads on a body (OWN-22): `src/loads.rs` gives the bodies the force, torque and drag of their `Load`: one force on two masses, a stream that turns round, a torque against a still medium and a medium that turns, an updraft. Change a number of a `Load` in the scene and play again. The script calls for loads are not there yet ([L-script-08](../../docs/limitations/atlas-script.md)); the scene is ready for a script `Load` in their place | `loads/tests/loads`: `atlas test samples/feature-lab/loads` | the drag takes both pucks to the speed of the stream and never past it, the light one first; the same force moves 1 kg four times as far as 4 kg |
| many still | its own project, `many_still/`: `atlas run samples/feature-lab/many_still --window` | 40 000 columns that never move (SCL-2, MV-9), 400 instances of one prefab, under a camera that goes round them (`scripts/Orbit.as`). In the Studio press F3 in the Scene viewport for the stats plate and fly through | `many_still/tests/many_still`: `atlas test samples/feature-lab/many_still` | the picture from above; every column is drawn (a test of `atlas-test`) |

Not here yet, because the engine has not merged them (add them with the package that does):
coyote time and a jump buffer, and a mover on a spline (atlas-spline has the maths only, no
runtime component).

## Adding a zone

A package that merges a feature adds its zone in the same change:

1. Pick a free place on the ground (x and z from -28 to 28; the pit is x 3 to 7, z -2 to 2) away
   from the player's paths in the other scenarios (straight ahead, left along z = 0, right into
   the pit, back to pad A).
2. Add its entities to `scenes/lab.atl` under a `// Zone <name>:` comment, with scene ids
   `ent_<name>...` (5 to 16 lowercase letters or digits after `ent_`). The zone is a Group in
   World: `{ id: "ent_zone<name>", name: "<Name>", Group: {} }` before its entities, without a
   transform, and in `relations` a `parent` line from the Group to `ent_world1` and one from each
   of its entities, the sign and the post included, to the Group. A screen goes in
   `ent_interface1`, a light in `ent_lighting1`, a camera in `ent_cameras1`, a sound source in
   `ent_audio1`. Two entities of one parent never have the same name.
3. Add its word to `SIGNS` in `tests/signs.py` and run `python samples/feature-lab/tests/signs.py`;
   place the sign (`Mesh` of `models/signs/<word>.glb`, its `rotation` facing the start) and its
   post (`Look`).
4. Scripts go under `scripts/`. A `[behaviour]` script runs for the entities that carry it, each
   with its own values: write its name as a component of the entity (`shuttle: { seconds: 3.0 }`).
   A script without it runs for every entity with the components its `tick` names.
5. Write `tests/<zone>.scenario.atl`: short (a few hundred ticks), `threads: [1, 4]`, checks of
   what the feature does, and a golden replay step; record it once with
   `atlas test samples/feature-lab --filter <zone> --bless`.
   A zone that is a project of its own has its sign in `OWN_PROJECTS` of `tests/signs.py` and its
   `.atlas/` folder in `.gitignore`.
6. Add a test in `crates/tools/atlas-test/tests/integration/feature_lab.rs` that runs it (one
   line with `zone_passes`), its Group's name in `every_feature_lab_zone_is_a_group_in_world`, and
   a row to the table above.

Adding entities changes every zone's golden replay (the world hash covers the whole scene):
record them all again with `--bless` and say so in the commit.
