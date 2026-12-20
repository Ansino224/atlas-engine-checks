//! Atlas parameters: typed values with metadata, layers with precedence and a known origin.

mod boot;
#[cfg(test)]
mod boot_tests;
mod config;
#[cfg(test)]
mod config_tests;
pub mod errors;
#[cfg(test)]
mod policy_tests;
mod preset;
#[cfg(test)]
mod preset_tests;
mod reference;
#[cfg(test)]
mod reference_tests;
mod save;
#[cfg(test)]
mod save_tests;
mod spec;
#[cfg(test)]
mod tags_tests;
mod value;

pub use boot::{apply_boot, boot_config, boot_specs};
pub use config::{Boundary, Config, DeprecatedUse, Layer, WatchId};
pub use preset::{Configurable, Preset, PresetStatus};
pub use save::SaveDebounce;
pub use spec::{Apply, Authority, Scope, Spec, Status, Visibility};
pub use value::Value;
