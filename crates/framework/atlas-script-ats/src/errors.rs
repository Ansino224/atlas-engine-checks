//! Error registry for the `ATS` domain: what the front end of `AtlasScript` says.
//!
//! The rule of a message (language page, section 8.2): what is wrong in the person's words, then
//! what to write. Each one has a wrong file, its text and the fixed file in `tests/corpus`.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    MISSING_HEADER = "ATS", 1, Content, Warning, "The first line does not say which AtlasScript this is", "Write `#! atlas script 1` on the first line; until then the file is read as the newest edition.";
    BAD_HEADER = "ATS", 2, Content, Error, "This is not how an AtlasScript file begins", "The first line is `#! atlas script 1`, and nothing stands before it.";
    UNKNOWN_EDITION = "ATS", 3, Content, Error, "The file asks for edition {edition} of AtlasScript, and this engine reads up to {known}", "Open the project with a newer engine, or write the edition this one reads.";
    TAB_INDENT = "ATS", 4, Content, Error, "This line starts with a tab; blocks use four spaces", "Apply the fix, and set the editor to write four spaces for the tab key.";
    BAD_INDENT = "ATS", 5, Content, Error, "This line starts with {found}, and here a line starts with {expected}", "A block is four spaces deeper than the line that opens it, and a line that opens nothing has no deeper line under it.";
    UNKNOWN_CHARACTER = "ATS", 6, Content, Error, "{character} is not part of AtlasScript", "Remove it, or put it inside a text or a comment.";
    OTHER_SIGN = "ATS", 7, Content, Error, "AtlasScript has no {found}: {instead}", "Apply the fix, or write it as the message says.";
    SPLIT_LETTER = "ATS", 8, Content, Error, "A letter of this name is written as two characters", "Write it as one letter, so two names that look the same are the same.";
    BAD_NUMBER = "ATS", 9, Content, Error, "{text} is not a number", "Write 12, 1_000, 0xFF, 0b1010, 1.5, 2.0e-3, 1.5s or 90deg: digits on both sides of a point, and no exponent in a time.";
    UNTERMINATED_TEXT = "ATS", 10, Content, Error, "This text has no closing quote", "Close it on the same line; `\\n` inside a text starts a new line.";
    BAD_ESCAPE = "ATS", 11, Content, Error, "{escape} means nothing inside a text", "Write `\\n`, `\\t`, `\\\"`, `\\\\` or the number of a character, as in `\\u{E9}`.";
    LONE_BRACE = "ATS", 12, Content, Error, "The {brace} in this text has no partner", "A value stands between two braces, with no quote inside them; write the brace twice to show one.";
    BAD_FORMAT = "ATS", 13, Content, Error, "{format} does not say how to write a value", "`:.2` gives two decimals, `:02` fills two digits with a zero, `:+` always shows the sign.";
    EXPECTED = "ATS", 14, Content, Error, "Expected {expected}, found {found}", "Write what is expected, or remove what stands in its place.";
    MISPLACED = "ATS", 15, Content, Error, "{found} does not belong {place}", "Move it, or complete the line it is part of.";
    UNCLOSED = "ATS", 16, Content, Error, "The {open} opened here is never closed", "Add the closing one where the group ends.";
    TOO_DEEP = "ATS", 17, Content, Error, "This is nested more than {limit} levels deep", "Give a part a name with `let`, or move it to a function.";
    EQUALS_STORES = "ATS", 18, Content, Error, "`=` stores a value. To compare, write {instead}", "One `=` stores, two compare.";
    COMPARED_TWICE = "ATS", 19, Content, Error, "Two comparisons in a row do not compare three values. Write {instead}", "Compare two values at a time and join the answers with `and`.";
    EMPTY_BLOCK = "ATS", 20, Content, Error, "Nothing stands under this line", "Write its lines with four spaces more, or `pass` to do nothing.";
    NEVER_RUNS = "ATS", 21, Content, Error, "This line never runs: {word} before it leaves", "Remove it, or check its spaces: it may belong to the block outside.";
    LOOSE_DOC = "ATS", 22, Content, Error, "This `##` comment has nothing under it to describe", "Put it right above a declaration, or write `#` for a plain comment.";
    RESERVED_NAME = "ATS", 23, Content, Error, "{word} is a word of the language, so it cannot name {what}", "Choose another name.";
    NAME_CASE = "ATS", 24, Content, Error, "{name} names {what}, so it begins with {letter}", "Types, cases, events and constants begin with a capital; everything else does not.";
    ARGUMENT_ORDER = "ATS", 25, Content, Error, "An argument without a name comes after one that has a name", "Write the arguments without a name first, or name this one.";
    MIXED_WAIT = "ATS", 26, Content, Error, "One `wait` joins calls with `and` or with `or`, not with both", "`and` waits for all of them and `or` for the first; put one of the two groups in a function of its own.";
    MUST_LEAVE = "ATS", 27, Content, Error, "The value of {name} is missing here, so these lines must leave", "End them with `return`, `fail`, `stop` or `skip`.";
    OUTSIDE_LOOP = "ATS", 28, Content, Error, "{word} is outside a loop", "`stop` ends a loop and `skip` goes to its next turn; `return` leaves a function, a handler or a system.";
    OUTSIDE_FUNCTION = "ATS", 29, Content, Error, "{what} cannot stand on its own in a file", "Put it in a function or in a component; a value for the whole file is a `const` or a `shared var`.";
    UNUSED_VALUE = "ATS", 30, Content, Error, "This line makes a value and does nothing with it", "Keep it with `let name = ...`, or remove the line.";
    OTHER_LANGUAGE = "ATS", 31, Content, Error, "This text is not AtlasScript: its lines end with `;` and its blocks stand between braces", "If it is AngelScript, give the file the extension `.as`.";
    NOT_FORMATTED = "ATS", 32, Usage, Error, "The file has {count} errors and is not formatted", "Correct the errors first; the formatter changes only files that can be read whole.";
    NOT_BUILT = "ATS", 33, Usage, Error, "{what} is not built yet: package {package} brings it", "The engine reads and formats it already, and cannot run it.";
    UNKNOWN_NAME = "ATS", 34, Content, Error, "Nothing here is named {name}{guess}", "Declare it first, or check how it is written: `Speed` and `speed` are two names.";
    NOT_A_CONDITION = "ATS", 35, Content, Error, "A condition is true or false, and {what} is {type}. Write {instead}", "Compare the value with another one; no value counts as true by itself.";
    NAME_TWICE = "ATS", 36, Content, Error, "Line {line} names {name} again, and line {first} already did", "Give one of the two another name, so a line never means another value than it seems.";
    OTHER_TYPE = "ATS", 37, Content, Error, "{what} is {found}, and here goes {wanted}{instead}", "Give a value of that type; only an `int` turns into a `float` by itself.";
    HAS_FRACTION = "ATS", 38, Content, Error, "{name} is {type} and {number} has a fraction. Use `float`, or {instead}", "A whole number keeps no fraction, so the program says how to round it.";
    DOES_NOT_CHANGE = "ATS", 39, Content, Error, "{name} {why}, so it does not change. {instead}", "Only a `var`, a `shared var` and a field of a `var` component change.";
    READ_ONLY = "ATS", 40, Content, Error, "{component} is only read here. To change it, write {instead}", "What only reads a component can run at the same time, so a system or a component says what it changes.";
    NO_FIELD = "ATS", 41, Content, Error, "{owner} has no {name}{guess}", "Check the name against the fields the inspector shows.";
    ARGUMENT_COUNT = "ATS", 42, Content, Error, "{call} takes {expected}, and here it gets {found}", "Give one value for each argument.";
    NO_OPERATION = "ATS", 43, Content, Error, "{sign} does not work on {types}. {instead}", "Write what the message says.";
    STORAGE_ONLY = "ATS", 44, Content, Error, "{type} only says how a field keeps its number. Here use {instead}", "Calculations are always in `int` and `float`; the short types are for fields and for `shared var`.";
    MISSING_RETURN = "ATS", 45, Content, Error, "{name} gives {type}, and one way through it ends without `return`", "End every way through the function with `return` and a value.";
    UNKNOWN_COMPONENT = "ATS", 46, Content, Error, "The project has no component {name}{guess}", "Use a component of the engine or of the project, as the inspector names it.";
    NOT_CONSTANT = "ATS", 47, Content, Error, "{name} is worked out before the game runs, and {what} is known only while it runs", "Use numbers, texts, other constants and the calls of `math`.";
    CONSTANT_FAILS = "ATS", 48, Content, Error, "{name} has no value: {why}", "Correct the calculation; it is the one the game would do.";
    NO_STEP = "ATS", 49, Content, Error, "`dt` is the length of a step, and only a `system` and `on tick` have one", "Give the function the time it needs as an argument, for example `dt.seconds`.";
    GIVES_NOTHING = "ATS", 50, Content, Error, "{call} gives no value", "Write it on a line of its own.";
    TOO_LARGE = "ATS", 51, Content, Error, "{number} does not fit in {type}", "An `int` goes from -9_223_372_036_854_775_808 to 9_223_372_036_854_775_807, and a `float` holds every whole number up to 9_007_199_254_740_992.";
    ENGINE_NAME = "ATS", 52, Content, Error, "{name} is already a name of the engine", "Choose another name; the short names of the engine mean the same in every file.";
    UNKNOWN_TYPE = "ATS", 53, Content, Error, "There is no type {name}{guess}", "The types are `int`, `float`, `bool`, `text` and `u64`.";
    OTHER_RETURN = "ATS", 54, Content, Error, "{name} gives {gives}, and this `return` has {has}", "Say what a function gives after `->`; a system gives nothing.";
    COMPONENT_TWICE = "ATS", 55, Content, Error, "{component} is asked for twice", "Name each component once; `var` both reads and changes it.";
    NOT_A_FUNCTION = "ATS", 56, Content, Error, "{name} is {what}, so it cannot be called", "Only a function of the file and a call of the engine take arguments.";
    NOT_READ = "ATS", 57, Content, Error, "A script cannot read {field}: {reason}", "Keep the value in a field of a type a script has: numbers, `bool`, vectors, `Quat` and `Color`.";
    UNKNOWN_ATTRIBUTE = "ATS", 58, Content, Error, "There is no {name}{guess}", "A field takes `@range(0, 20)`, `@step(0.5)`, `@unit(\"m/s\")`, `@group(\"Movement\")`, `@hidden`, `@advanced` and `@was(\"old_name\")`.";
    ATTRIBUTE_PLACE = "ATS", 59, Content, Error, "{name} does nothing here: {why}", "Put it above an `export var` of a component, or remove it; `@was` goes above any field.";
    ATTRIBUTE_ARGUMENTS = "ATS", 60, Content, Error, "{name} takes {expected}", "Write it as in `@range(0, 20)`, `@step(0.5)`, `@unit(\"m/s\")` or `@was(\"old_name\")`.";
    NO_FIRST_VALUE = "ATS", 61, Content, Error, "{name} has no first value", "Give it one after `=`; only an `export var` may have none, because the scene gives it.";
    USED_TOO_EARLY = "ATS", 62, Content, Error, "The first value of {name} uses {what}, which has none yet", "Fields get their first values from the first line to the last: move the line down, or give the value in `on start`.";
    HANDLER_TWICE = "ATS", 63, Content, Error, "{component} already has {handler} on line {first}", "Join the lines of the two in one handler.";
    NO_ENTITY = "ATS", 64, Content, Error, "{what} is known only in a component or a system", "A function of the file belongs to no entity: give it the value as an argument, or move it into the component.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
