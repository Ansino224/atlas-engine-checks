//! Platform glue: the operating-system calls the windowing library does not cover. This is the
//! confined FFI shell crate "platform glue" of ADR 0040 (ledger: `docs/dependencies.md`, section
//! "Confined unsafe"); every `unsafe` block carries a `SAFETY:` note and a test.
//!
//! It holds the calls for the Windows-subsystem programs of the engine (the Studio):
//! [`attach_parent_console`], so a terminal that starts one still gets its text,
//! [`set_app_id`], the process `AppUserModelID` Windows groups and pins taskbar buttons by, and
//! [`set_window_relaunch`], the name, icon and command of a window's taskbar menu; and, for the
//! installer, the [`registry`] under `HKEY_CURRENT_USER` only and one HTTPS request ([`http`]); and, for the Studio's Files panel,
//! [`recycle()`], the undoable delete to the Recycle Bin, which refuses where the bin would keep nothing;
//! [`set_window_background`], the colour Windows gives the parts of a window nothing drew yet;
//! and [`monitors()`], the monitors of the machine, one that goes while it is read left out, with
//! [`cover`], a window exactly over one.

pub mod background;
pub use background::{set_window_background, window_background, BackgroundError};
#[cfg(test)]
mod background_tests;
pub mod console;
pub use console::{attach_parent_console, Attach};
#[cfg(test)]
mod console_tests;
pub mod http;
#[cfg(test)]
mod http_tests;
pub mod identity;
pub use identity::{
    app_id, clear_window_relaunch, set_app_id, set_window_relaunch, window_relaunch, AppIdError,
    WindowRelaunch,
};
#[cfg(test)]
mod identity_tests;
pub mod monitors;
pub use monitors::{cover, monitor_of, monitors, Area, MonitorError, MonitorFacts, Panel};
#[cfg(test)]
mod monitors_tests;
pub mod recycle;
pub use recycle::{has_recycle_bin, recycle, recycle_or_delete, RecycleError};
#[cfg(test)]
mod recycle_tests;
pub mod registry;
pub use registry::{RegValue, RegistryError, UserKey};
#[cfg(test)]
mod registry_tests;
