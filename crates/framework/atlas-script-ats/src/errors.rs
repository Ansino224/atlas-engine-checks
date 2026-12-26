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
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
