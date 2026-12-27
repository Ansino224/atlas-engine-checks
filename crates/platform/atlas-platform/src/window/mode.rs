//! The mode, the size and the frame cap of an open window: what the display API decides
//! ([`resolve`]) done to the real window. Exclusive fullscreen is not built (slice D4 of
//! display-and-window-modes), so it opens borderless and says so.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use winit::dpi::LogicalSize;

use super::{VsyncMode, Window};
use crate::{
    resolve, Applied, DisplaySupport, Fallback, FallbackReason, FallbackStep, MonitorChoice,
    MonitorId, WindowMode,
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

/// `applied` when the window could not go to its monitor after all: it covers the one it is on,
/// `current`.
fn stays(applied: Applied, current: Option<MonitorId>) -> Applied {
    let to = WindowMode::Borderless(current.map_or(MonitorChoice::Current, MonitorChoice::Id));
    let step = FallbackStep {
        from: applied.mode,
        to,
        reason: FallbackReason::Refused,
    };
    let mut fallback = applied.fallback.unwrap_or(Fallback {
        requested: applied.mode,
        steps: Vec::new(),
    });
    fallback.steps.push(step);
    Applied {
        mode: to,
        fallback: Some(fallback),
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
        let (monitors, current) = (self.monitors(), self.monitor());
        let applied = resolve(mode, &monitors, current, &support());
        if let WindowMode::Borderless(MonitorChoice::Id(id)) = applied.mode {
            let on = monitors.iter().find(|m| m.id == id);
            return if on.is_some_and(|m| self.cover(m)) {
                applied
            } else {
                stays(applied, current)
            };
        }
        if self.native.fullscreen().is_some() {
            self.native.set_fullscreen(None);
        }
        let maximized = applied.mode == WindowMode::Maximized;
        if self.native.is_maximized() != maximized {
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
    use super::{stays, support, FrameCap};
    use crate::{
        fake_monitor, resolve, FallbackReason, ModeKind, MonitorChoice, MonitorId, VsyncMode,
        WindowMode,
    };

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

    #[test]
    fn a_window_that_could_not_go_to_a_monitor_says_where_it_stays() {
        let on = |id| WindowMode::Borderless(MonitorChoice::Id(MonitorId(id)));
        let monitors = [1, 2].map(|id| fake_monitor(id, (1920, 1080), id == 1, 1.0));
        let asked = resolve(on(2), &monitors, None, &support());
        let applied = stays(asked, Some(MonitorId(1)));
        assert_eq!(applied.mode, on(1));
        let fallback = applied.fallback.unwrap();
        assert_eq!(fallback.requested, on(2));
        assert_eq!(fallback.reason(), Some(FallbackReason::Refused));

        // The steps before it are kept, and it follows them.
        let asked = resolve(on(9), &monitors, None, &support());
        let fallback = stays(asked, Some(MonitorId(2))).fallback.unwrap();
        assert_eq!(fallback.requested, on(9));
        assert_eq!(fallback.reason(), Some(FallbackReason::MonitorNotFound));
        let last = fallback.steps.last().unwrap();
        assert_eq!((last.from, last.to), (on(1), on(2)));
    }
}
