//! The sample rows of the `ATS` domain: the code, a one-line title and the program that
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
    sample!("ATL-ATS-0001", "A file without its first line", ats_0001),
    sample!(
        "ATL-ATS-0002",
        "A first line that is not the one of the language",
        ats_0002
    ),
    sample!(
        "ATL-ATS-0003",
        "An edition this engine does not know",
        ats_0003
    ),
    sample!("ATL-ATS-0004", "A block that starts with a tab", ats_0004),
    sample!("ATL-ATS-0005", "A block of two spaces", ats_0005),
    sample!(
        "ATL-ATS-0006",
        "A character that is not part of the language",
        ats_0006
    ),
    sample!("ATL-ATS-0007", "A sign of another language", ats_0007),
    sample!(
        "ATL-ATS-0008",
        "A letter written as two characters",
        ats_0008
    ),
    sample!(
        "ATL-ATS-0009",
        "A number that begins with its point",
        ats_0009
    ),
    sample!("ATL-ATS-0010", "A text without its last quote", ats_0010),
    sample!("ATL-ATS-0011", "A path of Windows inside a text", ats_0011),
    sample!("ATL-ATS-0012", "A brace alone in a text", ats_0012),
    sample!("ATL-ATS-0013", "Decimals written with a comma", ats_0013),
    sample!("ATL-ATS-0014", "A head without its colon", ats_0014),
    sample!("ATL-ATS-0015", "An `else` with no `if`", ats_0015),
    sample!("ATL-ATS-0016", "A bracket that is never closed", ats_0016),
    sample!("ATL-ATS-0017", "Brackets two hundred deep", ats_0017),
    sample!("ATL-ATS-0018", "One `=` in a condition", ats_0018),
    sample!("ATL-ATS-0019", "Three values compared at once", ats_0019),
    sample!("ATL-ATS-0020", "A loop with nothing under it", ats_0020),
    sample!("ATL-ATS-0021", "A line after `return`", ats_0021),
    sample!("ATL-ATS-0022", "A `##` comment inside a function", ats_0022),
    sample!("ATL-ATS-0023", "A word of the language as a name", ats_0023),
    sample!("ATL-ATS-0024", "A function with a capital letter", ats_0024),
    sample!(
        "ATL-ATS-0025",
        "An argument without a name after one with a name",
        ats_0025
    ),
    sample!("ATL-ATS-0026", "`and` and `or` in one `wait`", ats_0026),
    sample!(
        "ATL-ATS-0027",
        "A missing value whose lines go on",
        ats_0027
    ),
    sample!("ATL-ATS-0028", "`stop` with no loop around it", ats_0028),
    sample!("ATL-ATS-0029", "A `let` outside every function", ats_0029),
    sample!("ATL-ATS-0030", "A sum that nobody keeps", ats_0030),
    sample!(
        "ATL-ATS-0031",
        "A file of AngelScript with the wrong extension",
        ats_0031
    ),
    sample!("ATL-ATS-0032", "Formatting a file with an error", ats_0032),
    sample!(
        "ATL-ATS-0033",
        "A function, which the engine cannot run yet",
        ats_0033
    ),
];
