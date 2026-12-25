//! The display API without an operating system: window modes, monitors, video modes, the choice
//! of a monitor and a mode, the fallback ladder and the state machine that applies them (slice
//! D1 of `docs/design/foundations/display-and-window-modes.md`). A backend maps the result to
//! real windows; tests and tools drive the same code with [`FakeDisplay`].

mod fake;
mod ladder;
mod select;
mod specs;
mod state;
mod types;

pub use fake::{fake_monitor, FakeDisplay};
pub use ladder::resolve;
pub use select::{best_mode, closest_mode, primary, select_monitor, select_video_mode};
pub use specs::display_specs;
pub use state::DisplayState;
pub use types::{
    Applied, DisplaySupport, Fallback, FallbackReason, FallbackStep, HdrSupport, ModeKind, Monitor,
    MonitorChoice, MonitorId, MonitorKey, PixelRect, VideoMode, VideoModeChoice, WindowMode,
};
