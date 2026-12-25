//! Window, events and input of Atlas.
//!
//! The windowless core (events, coalescing, input state, frame pacing, the frame driver) is plain
//! Rust and fully tested; a window backend only feeds it events (see ADR 0019: the windowing
//! library is named only inside this crate, behind the `window` feature).

mod capabilities;
mod clipboard;
mod cursor;
mod dialogs;
#[cfg(test)]
mod dialogs_tests;
mod display;
#[cfg(test)]
mod display_tests;
mod driver;
pub mod errors;
mod event;
#[cfg(feature = "gamepad")]
mod gamepad;
#[cfg(all(test, feature = "gamepad"))]
mod gamepad_map_tests;
#[cfg(test)]
mod gamepad_tests;
mod input;
mod pacing;
mod queue;
mod rest;
#[cfg(test)]
mod tests;
#[cfg(feature = "window")]
mod window;

pub use capabilities::Capabilities;
#[cfg(feature = "clipboard")]
pub use clipboard::SystemClipboard;
pub use clipboard::{Clipboard, MemoryClipboard};
pub use cursor::CursorShape;
#[cfg(feature = "message")]
pub use dialogs::message_dialogs;
#[cfg(feature = "dialogs")]
pub use dialogs::system_dialogs;
pub use dialogs::{
    DialogBackend, DialogKind, DialogRequest, Dialogs, FakeDialogs, FileFilter, NoDialogs, Pick,
    ShowCommand,
};
pub use display::{
    best_mode, closest_mode, display_specs, fake_monitor, primary, resolve, select_monitor,
    select_video_mode, Applied, DisplayState, DisplaySupport, FakeDisplay, Fallback,
    FallbackReason, FallbackStep, HdrSupport, ModeKind, Monitor, MonitorChoice, MonitorId,
    MonitorKey, PixelRect, VideoMode, VideoModeChoice, WindowMode,
};
pub use driver::{
    run_scripted, run_scripted_display, App, Flow, FrameContext, FrameDriver, ScriptedFrame,
    ScriptedRun,
};
pub use event::{
    ButtonState, GamepadAxis, GamepadButton, GamepadId, Key, MouseButton, PlatformEvent,
};
#[cfg(feature = "gamepad")]
pub use gamepad::GamepadBackend;
pub use input::InputState;
pub use pacing::{Clock, FramePacer, SystemClock};
pub use queue::EventQueue;
pub use rest::{Demand, NextFrame};
#[cfg(feature = "window")]
pub use window::{
    capabilities, run_window, IconPicture, ResizeCount, VsyncMode, Waker, Window, WindowApp,
    WindowConfig, WindowIcon, HEADLESS_WINDOWS_VAR, OFF_SCREEN,
};
