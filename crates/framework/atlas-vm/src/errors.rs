//! Error registry for the `SCR` domain: refusals of the script VM and of its bytecode verifier
//! (numbers as reserved by script-vm-and-runtime section 13).

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    STEP_BUDGET = "SCR", 1, Content, Error, "The script ran out of its step budget of {limit} in {function}", "Raise the budget of this call, or make the script do less per call (a loop that never ends also stops here).";
    ARITHMETIC = "SCR", 2, Content, Error, "Arithmetic error in {function}: {what}", "Check the divisor (or the exponent) before the operation.";
    UNDECLARED_WRITE = "SCR", 11, Content, Error, "The script {script} writes {component}, which its tick declares read-only", "Declare the parameter without const (for example `LocalTransform& t`) to write the component, or do not assign to it.";
    UNDECLARED_COMPONENT = "SCR", 12, Content, Error, "The script {script} uses {component}, which its tick does not declare", "Add a parameter to tick for it: `const {component}& name` to read it, `{component}& name` to write it.";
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
