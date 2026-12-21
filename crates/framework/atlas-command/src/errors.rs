//! Error registry for the `CMD` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    UNKNOWN_COMMAND = "CMD", 1, Usage, Error, "No command is registered with the id `{id}`", "Search with cmd.find to see the ids that exist.";
    DUPLICATE_ID = "CMD", 2, Usage, Error, "A command with the id `{id}` is already registered", "Every command id is unique; choose another id.";
    INVALID_COMMAND = "CMD", 3, Usage, Error, "The command `{id}` cannot be registered: {reason}", "Fix the declaration: a command needs a dotted lowercase id, a summary, schemas and a valid example.";
    BAD_ARGUMENTS = "CMD", 4, Usage, Error, "Bad arguments for `{id}`: {reason}", "Check the argument schema with cmd.find at the schema level and send arguments that match it.";
    TIER_DENIED = "CMD", 5, Environment, Error, "`{id}` needs the {tier} grant, which `{actor}` does not have", "Ask the owner of the project to grant that tier to the actor.";
    APPROVAL_REQUIRED = "CMD", 6, Environment, Error, "`{id}` is dangerous and needs an approval for this use", "Ask the person to approve this single use and call again with the approval.";
    NEEDS_EDITOR = "CMD", 7, Environment, Error, "`{id}` needs the editor host; this host runs without one", "Use a command that works headless, or open the project in Atlas Studio.";
    BAD_RESULT = "CMD", 8, Bug, Error, "`{id}` returned a result that does not match its schema: {reason}", "This is a defect of the command; report it.";
    MISSING_INVERSE = "CMD", 9, Bug, Error, "`{id}` is declared undoable but returned no inverse", "This is a defect of the command; report it.";
    BATCH_FAILED = "CMD", 10, Usage, Error, "Step {step} (`{id}`) failed and the whole batch was rolled back: {reason}", "Fix the failing step, or run the batch in best-effort mode to keep the steps that work.";
    UNKNOWN_UNDO = "CMD", 11, Usage, Error, "`{actor}` cannot undo `{undo}`: {reason}", "Undo ids belong to one actor and only the latest step can be undone.";
    BAD_ACTOR = "CMD", 12, Usage, Error, "Not a valid actor: {reason}", "An actor id is 1 to 64 visible ASCII characters with no spaces.";
    NOT_ATOMIC = "CMD", 13, Usage, Error, "`{id}` cannot be part of an atomic batch: it changes state and cannot be undone", "Run it on its own, or use best-effort mode.";
    ROLLBACK_FAILED = "CMD", 14, Bug, Error, "Rolling back step {step} failed ({reason}); the state may be partly changed", "Reopen the project from the last saved version.";
    UNKNOWN_LINE_ID = "CMD", 15, Usage, Error, "`{id}` has the form of a command id but names no command", "Check the spelling with help; a script snippet starts with a capitalised name such as Mover.count.";
    BAD_WORD = "CMD", 16, Usage, Error, "`{id}`, `{field}`: {reason}", "Write each word as the type of its field: an integer, a number, true or false, text, or a list such as [a, b]; help with the command id shows its fields.";
    LINE_SYNTAX = "CMD", 17, Usage, Error, "The console line cannot be read at byte {at}: {reason}", "Close every quote and bracket you open; inside quotes a backslash escapes a quote or a backslash.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
