//! Error registry for the `STUDIO` domain: refusals of the shell itself (the run, recovery,
//! versions and the gate chains). Codes of the commands it runs come from their own crates.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    EDIT_DURING_RUN = "STUDIO", 1, Usage, Error, "`{command}` is not run while the project runs", "Stop the run (Shift+F5) and edit again: a run works on a copy of the scene, so an edit made now would not reach it.";
    RECOVERY_DAMAGED = "STUDIO", 2, Content, Error, "The unsaved work found for this project cannot be recovered: {reason}", "Use File > Discard Recovered Work to remove it; the saved files were not touched.";
    RESTORE_UNSAVED = "STUDIO", 3, Usage, Error, "A version cannot be restored while the project has unsaved changes", "Save (Ctrl+S) or undo the changes, then restore the version again; restoring keeps the current files as a version of their own.";
    NO_SUCH_VERSION = "STUDIO", 4, Usage, Error, "No version `{version}` in this project", "Pick a version from File > Versions; the list shows every saved version with its time.";
    GATE_STAGE = "STUDIO", 5, Content, Error, "Gate stage `{stage}` failed: {reason}", "Run the gate that failed again with its option and `--keep <folder>` (`atlas-studio --gate-a --keep <folder>`) to keep the project of the failed run and repeat the stage by hand.";
    MODEL_LOAD = "STUDIO", 6, Content, Error, "Entity `{entity}` cannot show the model `{path}`: {reason}", "Fix the `path` of its Mesh component (a glTF or picture file inside this project) or remove the component; the viewport shows a grey marker until then.";
    WRONG_FILE_KIND = "STUDIO", 7, Content, Error, "The file `{path}` is {found}, not {wanted}", "Point the `path` of the Mesh component at a model file (glTF) and its `texture` at a picture file (PNG or JPEG).";
    RECENT_DAMAGED = "STUDIO", 8, Content, Error, "The recent projects list `{file}` cannot be read at `{place}`: {reason}", "Fix or delete the file; the Studio starts with an empty list meanwhile and never changes your projects.";
    VIEW_FALLBACK = "STUDIO", 9, Environment, Warning, "The Game view cannot show this run ({reason}); it runs in its own window", "Nothing to do: the separate window obeys Pause, Step and Stop. A project with its own crate always runs there; for a refused view, check that no firewall blocks 127.0.0.1.";
    CLIP_TEXT = "STUDIO", 10, Content, Error, "The clipboard does not hold component values: {reason}", "Copy a component or a field with its menu in the inspector, then paste again; the scene was not changed.";
    PASTE_OTHER_TYPE = "STUDIO", 11, Usage, Error, "The clipboard holds values of `{found}`, which cannot be pasted onto `{target}`", "Paste onto the component or field the values were copied from, or copy values of the target first; the scene was not changed.";
    FIELD_OUT_OF_RANGE = "STUDIO", 12, Content, Error, "The field `{path}` of `{entity}` holds {value}, outside its range {min} to {max}", "Drag, step or type a value inside the range in the inspector; an edit there keeps the value inside it.";
    PREFS_DAMAGED = "STUDIO", 13, Content, Error, "The editor preferences `{file}` cannot be read at `{place}`: {reason}", "Fix or delete the file; the Studio starts with its default theme, accent and interface scale meanwhile, and writes the file again at your next change.";
    RENAME_REFUSED = "STUDIO", 14, Usage, Error, "`{path}` cannot be renamed: {reason}", "Change what names it first (its path in the documents or scripts listed), or choose another name; the files were not changed.";
    LAYOUT_DAMAGED = "STUDIO", 15, Content, Error, "The Studio layout `{file}` cannot be read at `{place}`: {reason}", "Fix or delete the file; the Studio uses the next layout meanwhile (the project's, then the built-in one) and never changes your scenes.";
    PROJECT_START = "STUDIO", 16, Environment, Error, "The Studio of the project `{folder}` cannot be started: {reason}", "Check that the Studio of the release can run (reinstall the release if its files are missing); the Hub stays open and the project was not changed.";
    NO_ENGINE = "STUDIO", 17, Environment, Error, "The installed Atlas has no engine to open the project with ({wanted}): {reason}", "Install the engine release the project names, or any release when it names none, with the Atlas setup; the Hub stays open and the project was not changed.";
    OPEN_FILE = "STUDIO", 18, Usage, Error, "The file `{file}` cannot be opened: {reason}", "An Atlas file opens inside its project: keep it in the project's folder (the one that holds project.atl) or in a folder below it, or open the project itself.";
    DROP_SORTED = "STUDIO", 19, Usage, Error, "Nothing can be dropped between two rows while the Hierarchy is sorted by {order}", "Choose Sort by Scene Order in the Hierarchy's menu and drop again, or drop onto a row to put it under that one; the scene was not changed.";
    EDITOR_START = "STUDIO", 20, Environment, Error, "The code editor `{program}` cannot be started: {reason}", "Write the command of your editor in the `editor` field of your Studio preferences, for example `code -g {{file}}:{{line}}:{{column}}`; the file was not changed.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
