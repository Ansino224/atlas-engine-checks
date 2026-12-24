//! Error registry for the `SCR` domain: refusals of the script VM and of its bytecode verifier
//! (numbers as reserved by script-vm-and-runtime section 13).

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    STEP_BUDGET = "SCR", 1, Content, Error, "The script ran out of its step budget of {limit} in {function}", "Raise the budget of this call, or make the script do less per call (a loop that never ends also stops here).";
    ARITHMETIC = "SCR", 2, Content, Error, "Arithmetic error in {function}: {what}", "Check the numbers before the operation: the divisor, the exponent, or how large the result can be.";
    UNDECLARED_WRITE = "SCR", 11, Content, Error, "The script {script} writes {component}, which its tick declares read-only", "Declare the parameter without const (for example `LocalTransform& t`) to write the component, or do not assign to it.";
    UNDECLARED_COMPONENT = "SCR", 12, Content, Error, "The script {script} uses {component}, which its tick does not declare", "Add a parameter to tick for it: `const {component}& name` to read it, `{component}& name` to write it.";
    ARGUMENT_RANGE = "SCR", 14, Content, Error, "The call {call} got {value} as {what}, which takes {range}", "Check the value before the call (for an index, against the count the script reads first, such as contact_count()).";
    BODY_REFUSED = "SCR", 15, Content, Error, "The call {call} cannot act on the body of the entity: {reason}", "Call it from `tick` for an entity with a dynamic RigidBody and a Collider; move a kinematic body by its LocalTransform, a character by its input, and any body by teleport.";
    NO_HIT = "SCR", 16, Content, Error, "The call {call} has no hit to read: {reason}", "Read the hit only after a cast that answered true, for example `if (ray_cast(...)) { ... hit_distance() ... }`.";
    HEAP_LIMIT = "SCR", 7, Content, Error, "The script reached its limit of {limit} bytes of text in one call, in {function}", "Make fewer texts in one call (each join makes a new one, and they are freed when the call ends), keep less text in module variables, or raise the limit of this call.";
    TEXT_LIMIT = "SCR", 8, Content, Error, "The script makes a text of {length} bytes in {function}, and the limit is {limit}", "Check the length before the text grows (length()), or raise the limit of this call.";
    CUT_CHARACTER = "SCR", 13, Content, Error, "The call {call} in {function} would cut a character at byte {at} of the text", "Places in a text are bytes, and a letter outside ASCII takes more than one: cut at a place that findFirst gives.";
    LOG_LINES_DROPPED = "SCR", 17, Content, Warning, "The script {script} wrote {count} log lines more than the {limit} a tick keeps; they were dropped", "Write fewer lines in one tick, or ask log_enabled before a line written in a loop.";
    STACK_LIMIT = "SCR", 3, Content, Error, "The script reached its {limit} limit of {value} in {function}", "Raise the limit of this call, or make the recursion shallower.";
    NO_ENTRY = "SCR", 21, Usage, Error, "The module has no function {name} taking ({params})", "Call a function the module defines, with one value of the declared type per parameter.";
    BAD_OPERAND = "SCR", 70, Content, Error, "Bytecode refused: in {function}, {what} {index} is out of range", "Rebuild the module from its source; the bytecode is damaged or was not made by Atlas.";
    BAD_TYPE = "SCR", 71, Content, Error, "Bytecode refused: in {function}, instruction {pc} has operands of the wrong type", "Rebuild the module from its source; the bytecode is damaged or was not made by Atlas.";
    BAD_JUMP = "SCR", 72, Content, Error, "Bytecode refused: in {function}, instruction {pc} jumps outside the function or the code runs past its end", "Rebuild the module from its source; the bytecode is damaged or was not made by Atlas.";
    BAD_CONSTANT = "SCR", 75, Content, Error, "Bytecode refused: in {function}, instruction {pc} holds a constant that is not a value of its type", "Rebuild the module from its source; the bytecode is damaged or was not made by Atlas.";
    NOT_LINKED = "SCR", 77, Content, Error, "The script calls {name}, which this host does not provide", "Use the host functions and the components this project has; the module page of atlas-script-as lists them.";
    BAD_SIGNATURE = "SCR", 76, Content, Error, "Bytecode refused: in {function}, instruction {pc} does not match the signature of {callee}", "Rebuild the module from its source; the bytecode is damaged or was not made by Atlas.";
    BAD_FORMAT = "SCR", 79, Content, Error, "Bytecode refused: {detail}", "Rebuild the module from its source with this version of Atlas.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
