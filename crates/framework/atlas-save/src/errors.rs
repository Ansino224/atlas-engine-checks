//! Error registry for the `SAVE` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    NOT_A_SAVE = "SAVE", 1, Content, Error, "`{file}` is not an Atlas save: it does not start with the save mark", "Pick a file the game saved; a renamed or foreign file cannot be loaded.";
    TRUNCATED = "SAVE", 2, Content, Error, "The save `{file}` ends early: {needed} more byte(s) were expected", "The file was cut short, by a full disk or a copy that stopped; load an older generation of the slot.";
    DAMAGED = "SAVE", 3, Content, Error, "The save `{file}` is damaged: {part}", "The file changed after it was written; load an older generation of the slot.";
    VERSION = "SAVE", 4, Content, Error, "The save `{file}` has version {found}; this build reads versions {oldest} to {current}", "A newer save needs a newer build of the game; an older one needs a build that still has its upgrade.";
    TOO_LARGE = "SAVE", 5, Usage, Error, "The save `{slot}` is {size} bytes, more than the ceiling of {limit} bytes", "Save less (see what grows), or raise the setting `saves.max_mib` of the project (64 unless it is set, at most 4096).";
    BAD_SLOT = "SAVE", 6, Usage, Error, "`{slot}` is not a slot name", "A slot name is 1 to 32 lowercase letters, digits, `_` or `-`.";
    NO_SAVE = "SAVE", 7, Usage, Error, "There is no save in the slot `{slot}`", "Save to the slot first, or pick a slot from the list.";
    IO = "SAVE", 8, Environment, Error, "Cannot {action} `{path}`: {reason}", "Check that the save folder exists, may be written and that the disk is not full.";
    OTHER_GAME = "SAVE", 9, Content, Error, "The save `{file}` belongs to the game `{found}`, not `{expected}`", "A save of another game is neither loaded nor written over; use another slot, or move the file to the folder of its game.";
    BAD_WORLD = "SAVE", 10, Content, Error, "The world in the save `{file}` cannot be restored: {reason}", "The save was made by a build with other components, or it is damaged; load an older generation or a save of this build.";
    UNSAVED = "SAVE", 11, Content, Error, "The game cannot be saved: `{value}` of `{owner}` {reason}", "The slot keeps its earlier save. Keep state in numbers, texts, booleans and tables of them; rebuild the rest from it when the game starts.";
    PARTS_AFRESH = "SAVE", 12, Content, Warning, "The save `{file}` does not hold all the state of this run; as at the start of the run again: {parts}", "An older build wrote the save, or the game changed after it. Save again to keep these parts.";
    SLOT_NOT_RECORDED = "SAVE", 13, Content, Warning, "The recording does not say what the save slot `{slot}` held: the replay reads it as empty, and the project has a save there", "An older build made the recording, or it is a scenario. Record the run again: a recording now keeps a copy of every save it loads.";
    BAD_KIND = "SAVE", 15, Content, Error, "The save kind `{kind}` cannot be used with the slot `{slot}`: {reason}", "Nothing was changed. The kinds of a game are in its saves.atl; save with the name of one of them, and load a save that this game made with a kind it still has.";
    KIND_DIFFERS = "SAVE", 16, Content, Warning, "The save `{file}` and the save kind `{kind}` of this game differ, and the rest was loaded: {parts}", "The kind or the game changed after the save was made. What the save lacks is as at the start of the run, and what is not on the list any more was left out. Save again to bring the slot up to date.";
    HEADER_LIMIT = "SAVE", 18, Content, Error, "The save `{file}` has {found}; a save may have at most {limit}", "Nothing was read or written. A save of this engine stays far below: load an older generation of the slot, or put what a game adds into fewer sections with short names.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
