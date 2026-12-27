//! The C interface as a module sees it: the suite of every script language, the rules of a batch,
//! everything a module can do wrong, and a module in C.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test stops where its own setup fails"
)]
#![expect(
    clippy::float_cmp,
    clippy::cast_possible_wrap,
    clippy::too_many_lines,
    reason = "the numbers are exact and small, and a table of refusals is long"
)]

#[macro_use]
mod support;

mod batches;
mod floats;
mod hostile;
mod library;
mod refusals;
mod suite;
