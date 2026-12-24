//! The Studio's window while its size changes: the colour behind the interface, which Windows
//! shows where no frame was drawn yet, and the count of what was not shown in time.

use atlas_platform::{PlatformEvent, Window};
use atlas_ui_style::ColorRole;

use super::StudioWindow;
use crate::session::ThemeChoice;

/// The colour behind the interface: the window's own of the theme, red, green and blue.
pub(super) fn background(theme: ThemeChoice) -> [u8; 3] {
    let app = theme.theme().color(ColorRole::BgApp);
    [app.r, app.g, app.b]
}

/// Gives `window` the colour. A refusal leaves the system's own; nothing else changes.
fn give(window: &Window, colour: [u8; 3]) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(RawWindowHandle::Win32(win32)) = window.window_handle().map(|h| h.as_raw()) {
            let _ = atlas_platform_glue::set_window_background(win32.hwnd.get(), colour);
        }
    }
    #[cfg(not(windows))]
    let _ = (window, colour);
}

impl StudioWindow {
    /// The colour behind the interface when it is not the one last given.
    pub(super) fn new_background(&mut self) -> Option<[u8; 3]> {
        let colour = background(self.session.app().theme());
        (self.behind.replace(colour) != Some(colour)).then_some(colour)
    }

    /// Gives the window the theme's colour, at the start and when the theme changed.
    pub(super) fn paint_behind(&mut self) {
        if let (Some(colour), Some(window)) = (self.new_background(), &self.window) {
            give(window, colour);
        }
    }

    /// Counts a frame of a new size that the window did not take; call it after the present.
    pub(super) fn count_unshown(&mut self, events: &[PlatformEvent], minimised: bool) {
        let sized = events
            .iter()
            .any(|e| matches!(e, PlatformEvent::Resized { .. }));
        // What was not shown is offered again: `redraw` stays.
        if sized && !minimised && self.gfx.is_some() && self.redraw {
            self.stats.unshown += 1;
        }
    }

    /// The resize line of `--stats`; `None` for a window that kept its size.
    pub(super) fn resizes(&self) -> Option<String> {
        let count = self.window.as_ref()?.resize_count();
        self.stats.resizes((count.sizes, count.late))
    }
}
