//! Error registry for the `LANG` domain: syntax diagnostics of the script front end.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    UNKNOWN_CHARACTER = "LANG", 1, Content, Error, "The character {character} is not part of the script language", "Remove it, or put it inside a string or a comment.";
    UNTERMINATED_STRING = "LANG", 2, Content, Error, "This string has no closing {quote}", "Close the string on the same line, or use a heredoc string (three double quotes) for text across lines.";
    UNTERMINATED_COMMENT = "LANG", 3, Content, Error, "This block comment has no closing */", "Close the comment with */; block comments do not nest.";
    BAD_NUMBER = "LANG", 4, Content, Error, "The number {text} is malformed", "Write digits that match the prefix (0x hexadecimal, 0b binary, 0o octal, 0d decimal) and at most one exponent.";
    EXPECTED = "LANG", 5, Content, Error, "Expected {expected}, found {found}", "Insert what is expected, or remove the extra text before it.";
    UNEXPECTED = "LANG", 6, Content, Error, "{found} cannot start {place} here", "Remove it, or complete the declaration or statement it belongs to.";
    UNCLOSED = "LANG", 7, Content, Error, "The {open} opened here is never closed", "Add the matching closing bracket where the group ends.";
    TOO_DEEP = "LANG", 8, Content, Error, "Nesting deeper than {limit} levels", "Split the expression or the nested blocks into smaller functions or variables.";
    FORMAT_ERRORS = "LANG", 9, Usage, Error, "The file has {count} syntax errors and is not formatted", "Fix the syntax errors first; the formatter changes only files that parse.";
    UNDEFINED_NAME = "LANG", 10, Content, Error, "{name} is not defined", "Declare it before this use, or check the spelling.";
    TYPE_MISMATCH = "LANG", 11, Content, Error, "Expected {expected}, found {found}", "Convert the value explicitly, for example int(x) or double(x), or change the declared type.";
    BEYOND_L1 = "LANG", 12, Content, Error, "{feature} is beyond level L1 of the analyser", "Use only primitives, functions, variables, control flow and operators here; the rest of the language comes in later slices.";
    DUPLICATE = "LANG", 13, Content, Error, "{name} is already defined in this scope", "Rename one of them; functions cannot be overloaded at level L1.";
    ARGUMENT_COUNT = "LANG", 14, Content, Error, "{name} takes {expected} arguments, {found} given", "Pass one argument per parameter.";
    NOT_ASSIGNABLE = "LANG", 15, Content, Error, "{what} cannot be assigned", "Assign to a variable that is not const.";
    BAD_OPERANDS = "LANG", 16, Content, Error, "The operator {op} is not defined for {operands}", "Convert an operand explicitly so both have a type the operator accepts.";
    OUTSIDE_LOOP = "LANG", 17, Content, Error, "{word} is outside a loop or switch", "Use it only inside a loop (or, for break, a switch).";
    MISSING_RETURN = "LANG", 18, Content, Error, "Not every path of {name} returns a value", "Add a return statement at the end of the function.";
    BAD_CASE = "LANG", 19, Content, Error, "The case value {value} is not a unique integer constant of the switch", "Write each case as a different integer literal.";
    NOT_CALLABLE = "LANG", 20, Content, Error, "{name} is not a function", "Call a function, or remove the argument list.";
    NUMBER_RANGE = "LANG", 21, Content, Error, "The number {text} does not fit any integer type", "Write a smaller number, or a real number (with a decimal point).";
    UNKNOWN_ATTRIBUTE = "LANG", 22, Content, Error, "The attribute {name} is not known", "Use export, behaviour, range, step, unit, group, hidden, advanced or was.";
    MISPLACED_ATTRIBUTE = "LANG", 23, Content, Error, "{attribute} cannot go on {place}", "Put export and the field attributes on a module variable that is not const, behaviour on the tick function, and each attribute once.";
    EXPORT_TYPE = "LANG", 24, Content, Error, "A field of type {type} cannot be exported until {slice}", "Export a bool, an integer, a float, a double or a string for now.";
    NOT_CONSTANT = "LANG", 25, Content, Error, "The default of the exported field {name} is not a constant", "Write a literal or a negated literal; compute other values in a function.";
    BAD_RANGE = "LANG", 26, Content, Error, "The range {min} to {max} has its minimum above its maximum", "Write the smaller value first: range(min, max).";
    NO_BEHAVIOUR = "LANG", 27, Content, Error, "{name} is exported, but the script has no [behaviour] tick", "Add [behaviour] before void tick(...), so each entity that carries the script has its own values.";
    ATTRIBUTE_ARGUMENTS = "LANG", 28, Content, Error, "The attribute {name} takes {expected}", "Write range(min, max), step(size), unit(\"..\"), group(\"..\") and was(\"old_name\"); the other attributes take no arguments.";
    RETURNS_WHOLE = "LANG", 29, Content, Error, "The function {name} cannot return a {type} until {slice}", "Return its numbers one at a time, or write the value to a module variable that the caller reads.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
