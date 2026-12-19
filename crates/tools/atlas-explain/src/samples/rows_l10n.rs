//! The sample rows of the `L10N` domain: the code, a one-line title and the program that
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
    sample!("ATL-L10N-0001", "A locale tag that is not a tag", l10n_0001),
    sample!("ATL-L10N-0002", "A locale that no table covers", l10n_0002),
    sample!(
        "ATL-L10N-0003",
        "A key no table of the chain defines",
        l10n_0003
    ),
    sample!(
        "ATL-L10N-0004",
        "A catalogue with no messages list",
        l10n_0004
    ),
    sample!(
        "ATL-L10N-0005",
        "A key defined twice in one catalogue",
        l10n_0005
    ),
    sample!(
        "ATL-L10N-0006",
        "A message with an unclosed placeholder",
        l10n_0006
    ),
    sample!(
        "ATL-L10N-0007",
        "A placeholder whose argument is not given",
        l10n_0007
    ),
];
