//! Error registry for the `FORMAT` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    SYNTAX = "FORMAT", 1, Content, Error, "Syntax error in `{file}`: expected {expected}, found {found}", "Fix the text at the marked place; `atlas-explain ATL-FORMAT-0001` lists the grammar.";
    LIMIT_EXCEEDED = "FORMAT", 2, Content, Error, "`{file}` exceeds the limit of {limit}: {detail}", "Split the document, or raise the limit if the source is trusted.";
    BAD_HEADER = "FORMAT", 3, Content, Error, "Bad header in `{file}`: {reason}", "The first line must be `//! atlas <type> <version> [schema=<16 hex digits>]`.";
    DUPLICATE_FIELD = "FORMAT", 4, Content, Error, "Field `{name}` appears twice in one struct of `{file}`", "Keep one of the two fields; the first one is marked.";
    SCHEMA_MISMATCH = "FORMAT", 5, Content, Error, "`{file}` was written for schema {found}, but this build expects {expected} (`{type_name}`)", "Migrate the document, or open it with the build that wrote it.";
    BAD_NUMBER = "FORMAT", 6, Content, Error, "Bad number `{text}` in `{file}`: {reason}", "Write integers as digits and floats with a point or an exponent.";
    NEWER_VERSION = "FORMAT", 7, Content, Error, "`{file}` has version {found}, newer than the {supported} this build reads", "Update Atlas, or export the document from the build that wrote it.";
    NOT_A_CONFIG = "FORMAT", 9, Content, Error, "`{file}` is not a parameter file: {reason}", "A parameter file is a `config` document whose nested structs name the parameters (`gfx: { vsync: false }` sets `gfx.vsync`) and whose values are single booleans, numbers or texts.";
    CYCLE = "FORMAT", 10, Content, Error, "The documents extend each other in a cycle: {cycle}", "Remove one of the `extends` lines of the cycle.";
    PATH_ESCAPES = "FORMAT", 11, Content, Error, "The path `{path}` is not allowed: {reason}", "Use a relative path with `/` that stays inside the project.";
    BAD_EDIT = "FORMAT", 12, Content, Error, "The edit of `{path}` in `{file}` cannot be applied: {reason}", "Fix the path, or define the field in a parent first.";
    EXTENDS_MISMATCH = "FORMAT", 13, Content, Error, "`{file}` is a `{found}` but extends `{parent}`, a `{expected}`", "A document can only extend documents of its own type.";
    SOURCE = "FORMAT", 14, Environment, Error, "Cannot read `{path}`: {reason}", "Check the path of the `extends` line and that the file exists in the project.";
    MISSING_MIGRATION = "FORMAT", 15, Content, Error, "`{file}` is a `{doc_type}` at version {from}, and there is no migration from version {from} to {to}", "Register the migration from version {from}, or open the document with the build that wrote it.";
    DUPLICATE_MIGRATION = "FORMAT", 16, Usage, Error, "A migration of `{doc_type}` from version {from} is already registered", "Keep one migration per document type and version.";
    WRITE_FAILED = "FORMAT", 17, Environment, Error, "Cannot write `{path}`: {reason}", "Check that the folder exists and that the disk is not full or read-only.";
    BAD_ID = "FORMAT", 18, Content, Error, "`{id}` is not a stable identifier: {reason}", "A stable identifier is a lowercase prefix of 1 to 8 letters, an underscore, then 5 to 16 lowercase letters or digits, such as `ent_9q2x8`.";
    DUPLICATE_ID = "FORMAT", 19, Content, Error, "Identifier `{id}` is used twice in `{file}`: at `{first}` and at `{second}`", "Give one of the two elements another identifier; an identifier is unique in its document.";
    UNRESOLVED_REF = "FORMAT", 20, Content, Error, "`{path}` in `{file}` refers to `{id}`, which no element of the document has", "Fix the identifier, or add the element it names (it may be defined in a document this one extends).";
    BAD_USE = "FORMAT", 21, Content, Error, "The `use` of `{fragment}` in `{file}` is not valid: {reason}", "A `use` may only give values to fields the fragment defines; check the spelling of the argument.";
    UNKNOWN_TYPE = "FORMAT", 22, Content, Warning, "`{path}` in `{file}` has the unknown type `{type_name}`; its data is kept as written", "Load the module that defines the type, or remove the element; saving the document does not change its data.";
    UNWRITABLE = "FORMAT", 8, Usage, Error, "Cannot write the document: {reason}", "Use lowercase letters, digits and underscores for the type, and identifiers for field names.";
}

#[cfg(test)]
mod tests {
    /// MF-3 (skill refresh 2026-12-04): a hint names a command that exists; `atlas explain` is
    /// not one (`atlas` refuses it with exit 2), the `atlas-explain` tool is.
    #[test]
    fn the_hints_name_atlas_explain_not_an_atlas_subcommand() {
        assert!(
            super::SYNTAX
                .hint
                .contains("`atlas-explain ATL-FORMAT-0001`"),
            "{}",
            super::SYNTAX.hint
        );
        for info in super::REGISTRY {
            assert!(!info.hint.contains("atlas explain"), "{}", info.code);
        }
    }
}
