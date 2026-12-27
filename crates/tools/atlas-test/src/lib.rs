//! Tests for game authors (design: `docs/design/studio/testing-for-game-authors.md`): the
//! `scenario` document, its headless runner, golden replays and the reports `atlas test` writes.
//!
//! - [`Scenario`]: a test as data (`tests/*.scenario.atl`): input in the project's actions,
//!   waits in ticks, queries and checks of entity fields, log lines, golden replay steps and
//!   pictures compared with their references.
//! - [`Harness`]: runs scenarios on a project folder with the project's own setup, at the run's
//!   fixed seed and rate, and returns a [`Report`] (text, JSON, `JUnit` XML, exit code).
//! - Helpers shared by a Rust test and a scenario: [`InputScript`] (scripted input as a
//!   recording), [`FixedClock`], [`write_project`] (a world to test, built from a scene text)
//!   and [`check_value`] (the assertion with a tolerance).

mod check;
pub mod errors;
mod fixture;
mod golden;
mod harness;
mod input;
#[cfg(test)]
mod input_tests;
mod picture;
mod read;
mod replay_step;
mod report;
mod scenario;
#[cfg(test)]
mod scenario_tests;
mod state;

pub use check::check_value;
pub use fixture::write_project;
pub use golden::{GoldenCheckpoint, GoldenReplay, Row, GOLDEN_TYPE, GOLDEN_VERSION};
pub use harness::{Harness, Options};
pub use input::{FixedClock, InputScript};
pub use picture::{check_picture, Capture, Class};
pub use report::{Case, Report, Status};
pub use scenario::{
    InputValue, Scenario, Step, StepKind, Subject, Target, Trace, MAX_TICKS, SCENARIO_SUFFIX,
    SCENARIO_TYPE, SCENARIO_VERSION,
};
