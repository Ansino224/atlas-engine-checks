//! Error registry for the `LUA` domain: Lua scripts refused at load and Lua calls that fail.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    LOAD = "LUA", 1, Content, Error, "The Lua script {script} does not load: {reason}", "Fix the error at the line the message names.";
    REFUSED = "LUA", 2, Content, Error, "The Lua script {script} uses {name}, which the sandbox does not have", "Scripts run in a deterministic sandbox without os, io, debug, require, package, dofile, loadfile, collectgarbage, coroutine, pcall, xpcall, print, string.dump and the ^ operator (use math.pow); remove the use.";
    BYTECODE = "LUA", 3, Content, Error, "The Lua script {script} is precompiled bytecode", "Ship the source text of the script; the sandbox loads only text.";
    NOT_A_SYSTEM = "LUA", 4, Content, Error, "The Lua script {script} is not a system: {reason}", "Define a global `access = { reads = { ... }, writes = { ... } }` naming bound components, and a global `function tick(e)`.";
    BUDGET = "LUA", 5, Content, Error, "The Lua script {script} ran out of its budget of {limit} instructions", "Make the script do less per call (a loop that never ends also stops here), or raise its budget.";
    MEMORY = "LUA", 6, Content, Error, "The Lua script {script} went over its memory limit of {limit} bytes", "Keep fewer or smaller tables and strings alive, or raise the limit.";
    FAILED = "LUA", 7, Content, Error, "The Lua script {script} failed: {reason}", "Fix the error at the line the message names; the entity keeps what it had and the run goes on.";
    READ_ONLY = "LUA", 8, Content, Error, "The Lua script {script} writes {component}, which its access declares read-only", "Move {component} from `reads` to `writes` in the script's `access` table, or do not assign to it.";
    UNDECLARED = "LUA", 9, Content, Error, "The Lua script {script} uses {component}, which its access does not declare", "Add {component} to `reads` or `writes` in the script's `access` table.";
    BAD_VALUE = "LUA", 10, Content, Error, "The Lua script {script} set {field} to {found}, which is not {expected}", "Assign a value of the field's type (a number, an integer or a boolean).";
    LOCAL_STATE = "LUA", 11, Content, Warning, "The Lua script {script} keeps `{name}` in a local of the file (line {line}), which a saved game does not hold", "Make it a global of the script, which is saved, or write `local {name} <const>` when it is not state.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
