//! Atlas core: errors, fixed time, events, resources, modules and the application.

mod app;
mod boot;
mod colour;
mod diag;
mod duration;
#[cfg(test)]
mod duration_tests;
mod envelope;
mod error;
pub mod errors;
mod event;
pub mod fs;
#[cfg(test)]
mod fs_tests;
pub mod fuzz;
mod hub;
mod log;
mod log_file;
#[cfg(test)]
mod log_file_tests;
mod log_filter;
#[cfg(test)]
mod log_filter_tests;
mod module;
pub mod process;
#[cfg(test)]
mod process_tests;
mod resources;
mod tail;
#[cfg(test)]
mod tail_tests;
mod time;

pub use app::{App, AppBuilder, BootReport, ExitReason, ExitStatus};
pub use boot::{BootConfig, ClockMode, Profile};
pub use colour::{strip_sgr, ColourMode, Environment};
pub use diag::{validate_registry, Diagnostic, ErrorCode, ErrorInfo, Kind, Location, Severity};
pub use duration::{Period, SimDuration};
pub use envelope::{apply_edits, line_of, Applicability, Edit, Fix, Label, Span, JSON_VERSION};
pub use error::{AtlasError, Result};
pub use event::EventQueue;
pub use hub::{DiagnosticSink, Diagnostics};
pub use log::{LogSink, Logger};
pub use log_file::LogFile;
pub use log_filter::{is_category_name, LogFilter, Route};
#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod lifecycle_tests;
pub use module::{Context, Module};
pub use resources::Resources;
pub use tail::{line_code, LogLine, LogTail};
pub use time::FixedTime;
