//! Error registry for the `PROJECT` domain and the co-editing `COLLAB` domain (design
//! co-editing-with-agents section 10; the numbers are the reserved ones).

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    MANIFEST_INVALID = "PROJECT", 1, Content, Error, "The project manifest `{file}` is invalid: {reason}", "Fix the manifest: it has the keys name, engine_api, trust, entry_scene and settings, each once, and no others.";
    BAD_ENGINE_API = "PROJECT", 2, Content, Error, "`{text}` is not an engine_api range: {reason}", "Write the range as MIN..MAX with major.minor versions, for example 0.1..0.2; MIN is accepted, MAX is not, and MIN must be lower than MAX.";
    PROJECT_LOCKED = "PROJECT", 3, Environment, Error, "The project `{path}` is open in another session (process {pid})", "Close the other session. A lock left by a process that has ended is taken over at the next open.";
    NO_MANIFEST = "PROJECT", 4, Usage, Error, "There is no project manifest at `{path}`", "Open a folder that holds a project.atl, or create a project with `atlas new <folder>`.";
    PROJECT_IO = "PROJECT", 5, Environment, Error, "Could not {action} `{path}`: {reason}", "Check that the folder exists, is writable and has free space; the project files are unchanged.";
    NOT_OPEN = "PROJECT", 6, Usage, Error, "No project is open", "Call project.open with the project folder first.";
    ALREADY_OPEN = "PROJECT", 7, Usage, Error, "A project is already open in this session: `{path}`", "Only one project is open at a time; restart the session to open another.";
    ALREADY_A_PROJECT = "PROJECT", 8, Usage, Error, "`{path}` already holds a project", "Choose a new or empty folder for atlas new, or open the existing project.";
    CHANGED_ON_DISK = "PROJECT", 9, Environment, Error, "The file `{file}` was changed outside this session since it was opened or last saved", "Nothing was overwritten. To keep your version of a scene, run scene.rebase on it and save again; to take the other change, close the scene with discard set to true and open it again (for project.atl, open the project again), then redo your edits.";
    SCENE_NOT_OPEN = "PROJECT", 10, Usage, Error, "The scene `{scene}` is not open", "Call scene.open with the scene path first.";
    BAD_SCENE = "PROJECT", 11, Content, Error, "The scene `{scene}` cannot be used: {reason}", "Use a path inside the project that ends in .atl, and a scene document with entities that have unique ids and parent relations without cycles.";
    NO_SUCH_ENTITY = "PROJECT", 12, Usage, Error, "The scene has no entity `{id}`", "Use scene.find to list the entities and their ids.";
    REPARENT_CYCLE = "PROJECT", 13, Usage, Error, "Entity `{id}` cannot go under `{parent}`: that would make it its own ancestor", "Choose a parent that is not the entity itself or one of its descendants.";
    BAD_SCENE_EDIT = "PROJECT", 14, Usage, Error, "The scene edit is not valid: {reason}", "Fix the argument named in the message; the scene is unchanged.";
    UNDO_CONFLICT = "PROJECT", 15, Usage, Error, "This edit of `{scene}` cannot be undone: the place it changed was edited afterwards", "Undo the later edits first, or make the change with a new command; the file is unchanged.";
    UNSAVED_SCENE = "PROJECT", 16, Usage, Error, "The scene `{scene}` has unsaved changes", "Save with project.save, or close the scene with discard set to true to drop the changes.";
    REVISION_TOO_OLD = "PROJECT", 17, Usage, Error, "The change log of the scene `{scene}` no longer holds revision {since}; it starts at revision {oldest}", "Read the scene again with scene.find, take its revision, and ask scene.changes from that revision.";
    CLAIM_HELD = "PROJECT", 18, Usage, Error, "`{id}` is claimed by {holder} until {expires} (host clock, milliseconds)", "Work on another entity, ask the holder to release it, or try again after the expiry.";
    NO_SUCH_CLAIM = "PROJECT", 19, Usage, Error, "You hold no claim on `{id}`", "scene.claims lists the live claims; only the holder releases a claim, and a claim also ends by itself at its expiry.";
    NOTHING_TO_REDO = "PROJECT", 20, Usage, Error, "There is no undone step to redo for this actor", "Redo applies the latest step you undid; a new edit clears it.";
    UNKNOWN_COMPONENT = "PROJECT", 21, Usage, Error, "`{component}` is not a component type this project knows; the known types are: {known}", "Use one of the listed type names; the project registers its component types when it starts.";
    BAD_SETTING = "PROJECT", 22, Content, Error, "The setting `{key}` in `{file}` is invalid: {reason}", "Give the setting a whole number of at least 1, or remove it to use the engine default.";
    BAD_BUDGET = "PROJECT", 23, Content, Error, "The profile budget `{key}` in `{file}` is invalid: {reason}", "Give each budget a number of milliseconds above 0, or remove it.";
    BAD_INPUT_MAP = "PROJECT", 24, Content, Error, "The input map in `{file}` is invalid at `{key}`: {reason}", "Write the input map as contexts of actions with text bindings (key:W, keys:A/D, pad:South), name its document under input.map in the settings, or remove it to use the default map.";
    BAD_PHYSICS_SETTING = "PROJECT", 25, Content, Error, "The physics setting `{key}` in `{file}` is invalid: {reason}", "Set physics.backend to a backend this engine has (rapier) and physics.gravity to three numbers in metres per second squared, such as [0, -9.81, 0], each solver setting (physics.substeps, contact_hertz, depenetration_speed, deep_contact) to a number in the range the message names, or remove them to use the defaults.";
    BAD_SCRIPT_SETTING = "PROJECT", 26, Content, Error, "The script setting `{key}` in `{file}` is invalid: {reason}", "List the scripts as scripts.files, relative paths to .as files inside the project, each once; or remove the list to run every .as file under scripts/.";
    BAD_REPORT_SETTING = "PROJECT", 27, Content, Error, "The report setting `{key}` in `{file}` is invalid: {reason}", "Set reports.keep to a whole number from 1 to 1000 and watchdog.seconds to 0 (off) or a number from 0.1 to 3600, or remove them to use the defaults (20 reports, 5 seconds).";
    BAD_RENDER_SETTING = "PROJECT", 28, Content, Error, "The render setting `{key}` in `{file}` is invalid: {reason}", "Set render.aa.mode to none, fxaa, msaa, smaa or taa, render.aa.msaa_samples to 1, 2, 4 or 8, render.aa.sharpen to 0 to 1, render.scale to 0.25 to 1 and render.shadow.filter to hard, pcf3x3 or disk16, or remove them to use the defaults (msaa, 4, 0, 1, pcf3x3).";
    BAD_MCP_GRANTS = "PROJECT", 29, Content, Error, "The MCP grants in `{file}` are invalid at `{key}`: {reason}", "List tiers as read, edit, run or dangerous under default and under each actor's tiers, or remove the file to keep the grants of the command line.";
    BAD_FEEDBACK_SETTING = "PROJECT", 30, Content, Error, "The feedback setting `{key}` in `{file}` is invalid: {reason}", "Set feedback.upload to true or false and feedback.repository to a GitHub repository as owner/name, or remove them to use the defaults (upload on, Ansino224/Atlas-Engine).";
    BAD_EXPORT_PRESET = "PROJECT", 31, Content, Error, "The export presets in `{file}` are invalid at `{key}`: {reason}", "Write export.atl as { presets: [ { name, target } ] } with each name once (1 to 64 characters), target windows-x64, windows-arm64, windows-x86 or web, and optionally profile (debug, profiling or release), out (a folder), include and exclude (lists of project path globs such as extra/**) symbols (true or false), and in version 2 package (folder or zip) and sign (true or false; the signing command is in ATLAS_SIGN_COMMAND, never in the project).";
    UNKNOWN_PRESET = "PROJECT", 32, Usage, Error, "`{name}` is not an export preset of the project; the presets are: {known}", "Pass one of the listed names to --preset, or add the preset to the project's export.atl.";
    BAD_ENTITY_TEXT = "PROJECT", 33, Content, Error, "The text does not hold copied entities: {reason}", "Copy the entities again (scene.entity.copy, or Ctrl+C in the Studio) and paste that text; the scene was not changed.";
    BAD_AUDIO_SETTING = "PROJECT", 34, Content, Error, "The audio setting `{key}` in `{file}` is invalid: {reason}", "Set audio.preload to a list of the project paths of sound files (wav, qoa, ogg) and sound assets (.atl), each once, or remove it.";
    FILE_NOT_FOUND = "PROJECT", 35, Usage, Error, "There is no file `{path}` in the project", "Check the path, which is relative to the project folder and uses /, then call scene.open again; scene.open with no path opens the entry scene.";
    OUT_OF_WORLD = "PROJECT", 36, Content, Warning, "The body of {entity} went {what} at tick {tick} (it was at {at}): it was removed with its children", "A dynamic body past the project's physics.kill_height or outside its physics.bounds is removed; raise the floor's edges, lower the limit, or move the body back from a system before it crosses (a character is never removed: the project reads OutOfBounds and moves it).";
    BAD_PACK_SETTING = "PROJECT", 37, Content, Error, "The pack setting `{key}` in `{file}` is invalid: {reason}", "Set pack.include to a list of project path globs (`/`, `*`, `?` and `**`, without `..`), each once and each matching a file, such as [\"sounds/voices/*.wav\"], or remove it.";
    GROUP_ACROSS_PARENTS = "PROJECT", 38, Usage, Error, "`{id}` is not under the same parent as `{first}`, so they cannot be grouped", "Group entities that share one parent, or move them under one parent first with scene.entity.reparent; the scene is unchanged.";
    NOT_GROUPED = "PROJECT", 39, Usage, Error, "`{id}` is neither a Group nor a Folder, so there is nothing to ungroup", "Ungroup takes a Group or a Folder; to move the children of another entity use scene.entity.reparent.";
    NOT_A_GROUP = "PROJECT", 40, Usage, Error, "`{id}` is not a Group, so it has no pivot", "Set the pivot of a Group; a Folder never moves, and another entity is moved with scene.entity.set on its transform.";
    KEEP_WORLD_SHEAR = "PROJECT", 41, Usage, Error, "`{id}` cannot keep its world place under `{parent}`: the result needs a shear, which a position, rotation and scale cannot hold", "Keep the local transform instead (keep set to local on a reparent), or give the parent a uniform scale or no turn first; the scene is unchanged.";
    PRIMARY_NOT_DESCENDANT = "PROJECT", 42, Usage, Error, "The primary part `{primary}` of the group `{id}` is not one of its descendants", "Name an entity under the group (scene.find with under lists them), or leave primary empty.";
    FOLDER_MOVED = "PROJECT", 43, Usage, Error, "The folder `{id}` cannot be given {what}: a folder's transform is always the identity", "A Folder only organises and never moves its children; move the entities in it, or make them a Group (scene.group.create) to move them as one.";
    INDEX_OUT_OF_RANGE = "PROJECT", 44, Usage, Error, "`{id}` cannot go at index {index} under {parent}: it has {count} other children there, so the index is 0 to {count}", "Pass an index from 0 (first) to the number of other children (last), or leave index out to keep the order; the scene is unchanged.";
    KIND_PLACED_TWICE = "PROJECT", 45, Content, Warning, "The root folders `{first}` and `{second}` both place the kind `{kind}`; new entities of that kind go into `{first}`", "Remove the kind from the place list of one of the two folders (scene.entity.set on Folder.place), so each kind has one section.";
    PERSONS_KEY = "PROJECT", 46, Usage, Error, "`{key}` is a person's setting, not one of the project", "Change it in the Studio, which keeps the editor.* and studio.* keys for each person; settings.list shows the keys of the project.";
    RETIRED_SETTING = "PROJECT", 47, Content, Warning, "`{key}` is no setting of a project, so it changes nothing: {instead}", "Take the key out of the settings file (settings.reset does it); until then the project runs as if it were not there.";
    BAD_RUN_SETTING = "PROJECT", 48, Content, Error, "The run setting `{key}` in `{file}` is invalid: {reason}", "Set boot.rate_hz to a whole number of ticks a second from 1 to 480, boot.seed to a whole number and boot.threads to a whole number from 0 to 256, or leave a key out for its default (60, 1 and 1).";
    BAD_LOG_SETTING = "PROJECT", 49, Content, Error, "The log setting `{key}` in `{file}` is invalid: {reason}", "Set log.level to trace, debug, info, warning or error, log.categories to a list of `category=level` texts (a category is a-z, 0-9, `_` and `.`), and log.mute to a list of codes such as ATL-PROJECT-0036.";
    UNKNOWN_MUTED_CODE = "PROJECT", 50, Content, Warning, "The log setting `{key}` in `{file}` mutes {code}, which no loaded part of the engine defines", "Check the code with atlas explain; a code of an extension that is not loaded is kept and mutes nothing until it is.";
    TARGET_IN_USE = "COLLAB", 1, Usage, Error, "`{id}` is being edited by {holder}; retry after {retry_after} ms (host clock) or work elsewhere", "The person wins: work on another entity and retry after the time named; reads are never blocked.";
    STALE_REVISION = "COLLAB", 2, Usage, Error, "`{id}` changed in revision {changed}, after the revision {expected} your expect_rev names; the scene is at revision {current}", "Read the target again (scene.get or scene.changes), check the new value, then retry with expect_rev set to the current revision.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
