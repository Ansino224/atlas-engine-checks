//! The mode, the size and the frame cap of an open window: what the display API decides
//! ([`resolve`]) done to the real window. Exclusive fullscreen is not built (slice D4 of
//! display-and-window-modes), so it opens borderless and says so.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use winit::dpi::LogicalSize;
use winit::monitor::MonitorHandle;
use winit::window::Fullscreen;

use super::{VsyncMode, Window};
use crate::{
    resolve, Applied, DisplaySupport, HdrSupport, Monitor, MonitorChoice, MonitorId, PixelRect,
    WindowMode,
};

/// The frame cap of a window, shared with its loop: the bits of the frames per second, 0 for none.
#[derive(Clone, Debug, Default)]
pub(super) struct FrameCap(Arc<AtomicU64>);

impl FrameCap {
    /// The cap a window opens with.
    pub(super) fn of(fps: Option<f64>) -> Self {
        let cap = Self::default();
        cap.set(fps);
        cap
    }

    /// Changes the cap; the loop takes it at its next frame.
    pub(super) fn set(&self, fps: Option<f64>) {
        let bits = fps.map_or(0, f64::to_bits);
        self.0.store(bits, Ordering::Relaxed);
    }

    /// The cap now.
    pub(super) fn get(&self) -> Option<f64> {
        let bits = self.0.load(Ordering::Relaxed);
        (bits != 0).then(|| f64::from_bits(bits))
    }
}

impl VsyncMode {
    /// The mode `display.vsync` names (`off`, `on`, `mailbox`, `adaptive`); [`VsyncMode::On`] for
    /// any other name.
    #[must_use]
    pub fn named(name: &str) -> Self {
        match name {
            "off" => Self::Off,
            "mailbox" => Self::Mailbox,
            "adaptive" => Self::Adaptive,
            _ => Self::On,
        }
    }
}

/// What this backend does of the window modes.
fn support() -> DisplaySupport {
    DisplaySupport {
        exclusive: false,
        ..DisplaySupport::all()
    }
}

/// The identity of `handle`: its name ([`MonitorId::named`]).
fn identity(handle: &MonitorHandle) -> MonitorId {
    MonitorId::named(&handle.name().unwrap_or_default())
}

/// What the display API knows of `handle`. The windowing library tells no work area, and the video
/// modes belong to exclusive fullscreen.
fn describe(handle: &MonitorHandle, primary: Option<&MonitorHandle>) -> Monitor {
    let (position, size) = (handle.position(), handle.size());
    let (position, size) = ((position.x, position.y), (size.width, size.height));
    Monitor {
        id: identity(handle),
        name: handle.name().unwrap_or_default(),
        is_primary: primary == Some(handle),
        position,
        size,
        work_area: PixelRect { position, size },
        scale_factor: handle.scale_factor(),
        refresh_millihertz: handle.refresh_rate_millihertz(),
        video_modes: Vec::new(),
        hdr: HdrSupport::None,
    }
}

impl Window {
    /// Puts the window in `mode`, or in the nearest one it can have now, with the steps that led
    /// there ([`resolve`]). A window configured hidden (an automated run) stays the window it is.
    pub fn set_mode(&self, mode: WindowMode) -> Applied {
        if !self.may_show {
            return Applied {
                mode: WindowMode::Windowed,
                fallback: None,
            };
        }
        let handles: Vec<MonitorHandle> = self.native.available_monitors().collect();
        let primary = self.native.primary_monitor();
        let monitors: Vec<Monitor> = handles
            .iter()
            .map(|h| describe(h, primary.as_ref()))
            .collect();
        let current = self.native.current_monitor().map(|h| identity(&h));
        let applied = resolve(mode, &monitors, current, &support());
        let full = match applied.mode {
            WindowMode::Borderless(MonitorChoice::Id(id)) => {
                let on = handles.into_iter().find(|h| identity(h) == id);
                Some(Fullscreen::Borderless(on))
            }
            _ => None,
        };
        if self.native.fullscreen() != full {
            self.native.set_fullscreen(full);
        }
        let maximized = applied.mode == WindowMode::Maximized;
        let covers = matches!(applied.mode, WindowMode::Borderless(_));
        if !covers && self.native.is_maximized() != maximized {
            self.native.set_maximized(maximized);
        }
        applied
    }

    /// Asks for a new drawable size in logical pixels, as [`WindowConfig::size`](super::WindowConfig)
    /// gives it.
    pub fn request_logical_size(&self, width: u32, height: u32) {
        let _ = self
            .native
            .request_inner_size(LogicalSize::new(width, height));
    }

    /// Changes the frame cap ([`WindowConfig::target_fps`](super::WindowConfig)) from the next
    /// frame on.
    pub fn set_target_fps(&self, fps: Option<f64>) {
        self.cap.set(fps);
    }
}

#[cfg(test)]
mod tests {
    use super::{support, FrameCap};
    use crate::{ModeKind, VsyncMode};

    #[test]
    fn a_frame_cap_is_shared_with_the_loop() {
        let cap = FrameCap::of(Some(144.0));
        let of_the_loop = cap.clone();
        assert_eq!(of_the_loop.get(), Some(144.0));
        cap.set(None);
        assert_eq!(of_the_loop.get(), None);
        cap.set(Some(30.5));
        assert_eq!(of_the_loop.get(), Some(30.5));
        assert_eq!(FrameCap::default().get(), None);
    }

    #[test]
    fn vertical_sync_is_read_by_name() {
        for (name, mode) in [
            ("off", VsyncMode::Off),
            ("on", VsyncMode::On),
            ("mailbox", VsyncMode::Mailbox),
            ("adaptive", VsyncMode::Adaptive),
            ("other", VsyncMode::On),
        ] {
            assert_eq!(VsyncMode::named(name), mode, "{name}");
        }
    }

    #[test]
    fn the_window_has_every_mode_but_exclusive() {
        for (kind, has) in [
            (ModeKind::Windowed, true),
            (ModeKind::Maximized, true),
            (ModeKind::Borderless, true),
            (ModeKind::Exclusive, false),
        ] {
            assert_eq!(support().supports(kind), has, "{kind:?}");
        }
    }
}
