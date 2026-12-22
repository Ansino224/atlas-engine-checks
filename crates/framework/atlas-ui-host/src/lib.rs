//! A host for one `atlas-ui` surface, for any app that shows an interface (an editor, a game):
//! platform events in, pixels out, no window and no GPU in the core.
//!
//! - [`events`]: [`EventMapper`], platform events to interface events (scale, wheel lines,
//!   modifiers).
//! - [`host`]: [`UiHost`] owns the tree, router, paint state, software surface and text; per
//!   frame it applies the app's declaration, runs reconcile, style, layout and the paint pass,
//!   paints the damage and returns it. The app is a [`UiApp`]: it declares, configures and
//!   receives the router's actions (no closure is stored in the tree).
//! - [`roots`]: [`Root`], a part of the interface declared again only when something it read
//!   changed ([`Watched`] values of the model, the answers of the tree).
//! - [`script`]: interaction scripts as platform events, so a tool can drive the host with no
//!   window.
//! - [`present`]: the pure rules of showing the surface (clamping, upload plan); with the Cargo
//!   feature `present`, `Presenter` draws it into a window through `atlas-rhi`.
//!
//! No global state, nothing is printed, no system font is read: the caller gives the text system.

pub mod events;
pub mod host;
pub mod present;
#[cfg(feature = "present")]
mod present_gpu;
mod present_shaders;
pub mod roots;
pub mod script;
mod threads;

pub use events::{EventMapper, Mapped, WHEEL_LINE_PX};
pub use host::{FrameReport, HostConfig, Ui, UiApp, UiHost, View};
#[cfg(feature = "present")]
pub use present_gpu::{Layer, PresentStats, Presenter};
pub use present_shaders::shader_modules;
pub use roots::{Input, Model, Root, Seen, Watched};

#[cfg(test)]
mod events_tests;
#[cfg(test)]
mod hooks_tests;
#[cfg(test)]
mod host_tests;
#[cfg(test)]
mod keep_tests;
#[cfg(test)]
mod leak_tests;
#[cfg(all(test, feature = "present"))]
mod present_gpu_tests;
#[cfg(test)]
mod present_tests;
#[cfg(test)]
mod roots_tests;
#[cfg(test)]
mod script_tests;
#[cfg(test)]
mod scroll_tests;
#[cfg(test)]
mod threads_tests;
#[cfg(test)]
mod walk_tests;

/// Counts what is alive for the leak checks.
#[cfg(test)]
#[global_allocator]
static COUNTING: atlas_memtrack_alloc::Counting = atlas_memtrack_alloc::Counting;
