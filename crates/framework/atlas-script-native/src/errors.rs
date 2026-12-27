//! Error registry of the C interface: what a module may not do and what a call from it may not
//! ask. The refusals of the engine calls themselves are those of every script language (`SCR`).

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    WRONG_VERSION = "CAPI", 1, Content, Error, "The module {library} was built for version {module} of the interface, and this engine has version {engine}", "Build the scripts of the project again with this engine.";
    BAD_DESCRIPTION = "CAPI", 2, Content, Error, "The module {library} describes itself wrongly: {what}", "Build it again with the atlas.h of this engine; a description written by hand follows the comments of that header.";
    MODULE_CHANGED = "CAPI", 3, Content, Error, "The module does not have the script {script} as its description says: {what}", "Build the scripts of the project again, so that the library and its description are of the same text.";
    NO_SUCH_LEAF = "CAPI", 4, Content, Error, "The script {script} asks for `{component}.{path}` as {of}, and there is none", "Name a component of the project and one of its numbers with its type: a real number is f64 or f32, any other has its own type.";
    READ_ONLY_LEAF = "CAPI", 5, Content, Error, "The script {script} writes `{component}.{path}`, but only reads {component}", "Declare the component for writing, or do not write it.";
    BAD_CALL = "CAPI", 6, Usage, Error, "The call {call} is refused: {what}", "Call through the functions atlas.h has for each call: they give the arguments the engine expects.";
    FRAME_ENDED = "CAPI", 7, Usage, Error, "The frame of this call has ended", "Use the frame of the batch while the function that got it runs, and never keep it.";
    OTHER_THREAD = "CAPI", 8, Usage, Error, "The frame of this call belongs to another thread", "Call the engine on the thread that runs the function of the script.";
    NEEDS_ONE_THREAD = "CAPI", 9, Content, Error, "The script {script} says its entities may run on several threads and calls {call}, which needs one", "Take the mark for several threads off the script, or do without the call.";
    SCRIPT_FAILED = "CAPI", 10, Content, Error, "The script failed: {message}", "Look at the line of the script that the message names.";
    MODULE_BROKE_THE_RULES = "CAPI", 11, Usage, Error, "The script {script} broke the rules of the interface: {what}", "Build the script again with the header of this engine; a loop written by hand follows the comments of atlas.h.";
    NO_SUCH_CALL = "CAPI", 14, Usage, Error, "This engine has no call with the number {number}", "Use a number that find_call gave, and look at it when the module loads: 0 says that the engine has no call of that name and shape.";
    ASKED_TWICE = "CAPI", 15, Content, Error, "The script {script} asks for {what} twice", "Declare each component once, with all its numbers in it, and each number once: with two columns for one number, one would undo what the other wrote.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
