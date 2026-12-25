//! A window that is drawn while its size changes (owner's report: white parts while an edge is
//! dragged).
//!
//! While an edge or the title bar is held, Windows runs a loop of its own inside the event loop.
//! The windowing library still gives every new size at once, but it calls `about_to_wait` no more,
//! so a frame that waits for that comes when the drag ends, and one that waits for the repaint
//! comes after the window was already shown at its new size with the old picture. So a new size
//! is drawn before its event returns ([`LiveResize`] decides); an app whose frames are slow draws
//! at the repaint, which comes when no more sizes wait.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::event_loop::ActiveEventLoop;

use super::{Runner, Window, WindowApp};

/// The longest frame that is drawn inside the event of a new size.
pub(super) const STALL: Duration = Duration::from_millis(100); // fixed: ten sizes a second, below it the drag itself stutters

/// What came of the sizes a shown window was given after its first frame ([`Window::resize_count`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResizeCount {
    /// New sizes.
    pub sizes: u64,
    /// Those with no frame of that size when their event ended.
    pub late: u64,
}

/// The counts, shared between the loop and its window.
#[derive(Clone, Debug, Default)]
pub(super) struct SharedCount(Arc<[AtomicU64; 2]>);

impl SharedCount {
    pub(super) fn get(&self) -> ResizeCount {
        let [sizes, late] = [0, 1].map(|n: usize| self.0[n].load(Ordering::Relaxed));
        ResizeCount { sizes, late }
    }

    fn size(&self) {
        self.0[0].fetch_add(1, Ordering::Relaxed);
    }

    fn late(&self) {
        self.0[1].fetch_add(1, Ordering::Relaxed);
    }
}

/// When a window whose size changes is drawn.
#[derive(Debug, Default)]
pub(super) struct LiveResize {
    /// The size of the last frame; `None` before the first, which the loop draws.
    drawn: Option<(u32, u32)>,
    /// How long that frame took.
    took: Duration,
    /// A size was just drawn in its event: the repaint the system asks for after it is spared.
    spare: bool,
    counts: SharedCount,
}

impl LiveResize {
    /// The counts, for the window.
    pub(super) fn shared(&self) -> SharedCount {
        self.counts.clone()
    }

    #[cfg(test)]
    fn count(&self) -> ResizeCount {
        self.counts.get()
    }

    /// The window has `size` now, `shown` on a screen or not: whether to draw a frame before the
    /// event returns. Not for a size already drawn, for a window nobody sees, or for an app
    /// whose last frame took longer than [`STALL`].
    pub(super) fn sized(&mut self, shown: bool, size: (u32, u32)) -> bool {
        let seen = shown && size.0 > 0 && size.1 > 0;
        if !seen || self.drawn.is_none_or(|drawn| drawn == size) {
            return false;
        }
        self.counts.size();
        let now = self.took <= STALL;
        if !now {
            self.counts.late();
        }
        now
    }

    /// A frame of `size` was drawn and took `took`.
    pub(super) fn ran(&mut self, size: (u32, u32), took: Duration) {
        (self.drawn, self.took, self.spare) = (Some(size), took, false);
    }

    /// The frame [`Self::sized`] asked for was drawn; the window has size `window` after it.
    pub(super) fn settled(&mut self, window: (u32, u32)) {
        self.spare = true;
        if self.drawn != Some(window) {
            self.counts.late();
        }
    }

    /// Whether a repaint of the system draws a frame; `due`: the app or an event wants one now.
    /// The repaint after a size drawn in its event has nothing new, and its frame would hold the
    /// next size for one more refresh.
    pub(super) fn repaints(&mut self, due: bool) -> bool {
        !std::mem::take(&mut self.spare) || due
    }
}

impl Window {
    /// How many new sizes the window was given and how many had no frame in time.
    #[must_use]
    pub fn resize_count(&self) -> ResizeCount {
        self.resizes.get()
    }
}

impl<A: WindowApp> Runner<A> {
    /// The window has a new `size`: draws it before the event returns when it can.
    pub(super) fn resized(&mut self, event_loop: &ActiveEventLoop, size: (u32, u32)) {
        if event_loop.exiting() || !self.resize.sized(self.shown(), size) {
            return;
        }
        // The frame cap is not waited for: the drag stands still while this runs.
        let delta = self.pacer.skip();
        self.draw_frame(event_loop, delta);
        if let Some(window) = &self.window {
            self.resize.settled(window.size());
        }
    }

    /// The system asks for the window's picture.
    pub(super) fn repaint(&mut self, event_loop: &ActiveEventLoop) {
        let due = self.demand.due(Instant::now(), self.driver.has_events());
        if self.resize.repaints(due) {
            self.run_frame(event_loop);
        }
    }
}

#[cfg(test)]
#[path = "resize_tests.rs"]
mod tests;
