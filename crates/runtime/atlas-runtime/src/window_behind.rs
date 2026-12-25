//! The colour behind a game's picture, which Windows may show for a moment where a window that
//! grows has no picture yet (L-runtime-86).

use atlas_platform::Window;

/// Black: what a run clears its picture to (`project::build`) and the colour of the bars
/// ([`crate::bars`]). Neither changes in a run, so a window takes it once.
pub(crate) const BEHIND: [u8; 3] = [0, 0, 0]; // fixed: the bars and the empty picture are black

/// Gives a new `window` the colour. A refusal leaves the system's own; the game is the same.
pub(crate) fn paint(window: &Window) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(RawWindowHandle::Win32(win32)) = window.window_handle().map(|h| h.as_raw()) {
            let _ = atlas_platform_glue::set_window_background(win32.hwnd.get(), BEHIND);
        }
    }
    #[cfg(not(windows))]
    let _ = (window, BEHIND);
}
