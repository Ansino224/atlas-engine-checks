//! The sample rows of the `LANG` domain: the code, a one-line title and the program that
//! provokes it. One file per error domain, rows in code order, so packages adding codes of
//! different domains add rows in different files. The `sample!` macro is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the rows name every program of the domain and a list of names would hide them"
    )
)]
use super::*;

pub(super) const ROWS: &[Sample] = &[
    sample!(
        "ATL-LANG-0001",
        "A character that is not part of the language",
        lang_0001
    ),
    sample!("ATL-LANG-0002", "A string with no closing quote", lang_0002),
    sample!(
        "ATL-LANG-0003",
        "A block comment with no closing mark",
        lang_0003
    ),
    sample!(
        "ATL-LANG-0004",
        "A hexadecimal prefix with no digits",
        lang_0004
    ),
    sample!(
        "ATL-LANG-0005",
        "A declaration with no closing semicolon",
        lang_0005
    ),
    sample!("ATL-LANG-0006", "An else with no if", lang_0006),
    sample!(
        "ATL-LANG-0007",
        "A function body that is never closed",
        lang_0007
    ),
    sample!(
        "ATL-LANG-0008",
        "Parentheses nested two hundred deep",
        lang_0008
    ),
    sample!(
        "ATL-LANG-0009",
        "Formatting a file with a syntax error",
        lang_0009
    ),
    sample!("ATL-LANG-0010", "A name that is never declared", lang_0010),
    sample!(
        "ATL-LANG-0011",
        "A double where an int is declared",
        lang_0011
    ),
    sample!("ATL-LANG-0012", "A class, beyond level L1", lang_0012),
    sample!(
        "ATL-LANG-0013",
        "Two functions with the same name",
        lang_0013
    ),
    sample!(
        "ATL-LANG-0014",
        "A call with one argument too few",
        lang_0014
    ),
    sample!("ATL-LANG-0015", "Assigning to a const variable", lang_0015),
    sample!("ATL-LANG-0016", "Adding a bool and an int", lang_0016),
    sample!("ATL-LANG-0017", "A break outside any loop", lang_0017),
    sample!(
        "ATL-LANG-0018",
        "An int function with a path that returns nothing",
        lang_0018
    ),
    sample!("ATL-LANG-0019", "The same case label twice", lang_0019),
    sample!("ATL-LANG-0020", "Calling a variable", lang_0020),
    sample!(
        "ATL-LANG-0021",
        "A number larger than any integer type",
        lang_0021
    ),
    sample!(
        "ATL-LANG-0022",
        "An attribute the analyser does not know",
        lang_0022
    ),
    sample!("ATL-LANG-0023", "An exported local variable", lang_0023),
    sample!("ATL-LANG-0024", "An exported string", lang_0024),
    sample!(
        "ATL-LANG-0025",
        "An exported field with a computed default",
        lang_0025
    ),
    sample!(
        "ATL-LANG-0026",
        "A range with its minimum above its maximum",
        lang_0026
    ),
    sample!(
        "ATL-LANG-0027",
        "An exported field without a behaviour tick",
        lang_0027
    ),
    sample!("ATL-LANG-0028", "A range with one number", lang_0028),
    sample!(
        "ATL-LANG-0029",
        "A function that returns a vector",
        lang_0029
    ),
];
