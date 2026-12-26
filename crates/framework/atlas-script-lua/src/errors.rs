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
    BAD_VALUE = "LUA", 10, Content, Error, "The Lua script {script} set {field} to {found}, which is not {expected}", "Assign a value of the field's type (a number, an integer, a boolean or a text).";
    LOCAL_STATE = "LUA", 11, Content, Warning, "The Lua script {script} keeps `{name}` in a local of the file (line {line}), which a saved game does not hold", "Make it a global of the script, which is saved, or write `local {name} <const>` when it is not state.";
    UNKNOWN_ANNOTATION = "LUA", 12, Content, Error, "The Lua script {script} has the annotation `---@{name}`, which the engine does not know", "The annotations of an exported field are range, step, unit, group, hidden, advanced and was; the one of `tick` is behaviour. A comment with two dashes may say anything.";
    BAD_ANNOTATION = "LUA", 13, Content, Error, "The annotation `---@{name}` of the Lua script {script} {reason}", "Write it on a line of its own, with no empty line between it and what it is for.";
    BAD_FIELD = "LUA", 14, Content, Error, "The Lua script {script} cannot export `{name}`: {reason}", "Write each field once, as `export.name = value` at the top level of the file, with a number, a boolean or a text.";
    NOT_BEHAVIOUR = "LUA", 15, Content, Error, "The Lua script {script} exports `{name}` and is not a behaviour", "Write `---@behaviour` on the line above `function tick(e)`: the script then runs for the entities that carry it, each with its own values. A script for every entity keeps its values in globals.";
    NO_FIELD = "LUA", 16, Content, Error, "The Lua script {script} uses `export.{name}`, which it does not export", "Check the name, or write `export.{name} = value` at the top level of the file.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
