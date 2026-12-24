//! The colour Windows gives the parts of a window nothing drew yet (owner's report: white parts
//! while the Studio's window is resized).
//!
//! Windows clears a part of a window that must be drawn (`WM_ERASEBKGND`) with the brush of the
//! window's class. Read in the source of `winit` 0.30.13: it registers its class with no brush and
//! leaves that message to the system, so nothing clears the part before a frame covers it. Not
//! confirmed: whether the message comes before or after the new size (`WM_SIZE`), and so for how
//! long the colour is seen; a real window has to show it.
//! [`set_window_background`] gives the class a brush of one colour. The class is shared by every
//! window the library makes in this process, so the last colour given is the one of all of them.

/// Why a background was not set or read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundError {
    /// The window handle is zero or names no window (closed).
    NoWindow,
    /// The operating system refused (its error code).
    Os(i32),
    /// Not Windows: there is no class to give a colour.
    Unsupported,
}

/// Gives the class of `window` (its `HWND`) the background `rgb` (red, green and blue) and has the
/// window clear itself with it at its next repaint.
///
/// # Errors
/// A window that does not exist, or the operating system's refusal.
pub fn set_window_background(window: isize, rgb: [u8; 3]) -> Result<(), BackgroundError> {
    if window == 0 {
        return Err(BackgroundError::NoWindow);
    }
    #[cfg(windows)]
    return windows::set(window, colour_ref(rgb));
    #[cfg(not(windows))]
    {
        let _ = rgb;
        Err(BackgroundError::Unsupported)
    }
}

/// The background of the class of `window`, red, green and blue; `None` when it has none.
///
/// # Errors
/// A window that does not exist.
pub fn window_background(window: isize) -> Result<Option<[u8; 3]>, BackgroundError> {
    if window == 0 {
        return Err(BackgroundError::NoWindow);
    }
    #[cfg(windows)]
    return windows::get(window);
    #[cfg(not(windows))]
    Err(BackgroundError::Unsupported)
}

/// A colour as Windows takes it, `0x00bbggrr`.
#[cfg(windows)]
pub(crate) fn colour_ref([r, g, b]: [u8; 3]) -> u32 {
    u32::from_le_bytes([r, g, b, 0])
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    use super::BackgroundError;

    /// `GCLP_HBRBACKGROUND`: the index of a class's background brush.
    const BRUSH: i32 = -10; // fixed: GCLP_HBRBACKGROUND of the Windows API

    /// The largest value of a class background that names a system colour and not a brush.
    const SYSTEM_COLOURS: isize = 0xFFFF; // fixed: a brush handle is above every COLOR_ index

    /// `LOGBRUSH` of the Windows API.
    #[repr(C)]
    #[derive(Default)]
    struct LogBrush {
        style: u32,
        colour: u32,
        hatch: usize,
    }

    #[link(name = "user32")]
    extern "system" {
        fn IsWindow(window: isize) -> i32;
        fn SetClassLongPtrW(window: isize, index: i32, value: isize) -> isize;
        fn GetClassLongPtrW(window: isize, index: i32) -> isize;
        fn InvalidateRect(window: isize, rect: *const c_void, erase: i32) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateSolidBrush(colour: u32) -> isize;
        fn DeleteObject(object: isize) -> i32;
        fn GetObjectW(object: isize, size: i32, out: *mut c_void) -> i32;
    }

    fn refused() -> BackgroundError {
        let code = std::io::Error::last_os_error().raw_os_error();
        BackgroundError::Os(code.unwrap_or(0))
    }

    #[expect(unsafe_code, reason = "the user32 call of this FFI shell (ADR 0040)")]
    fn alive(window: isize) -> Result<(), BackgroundError> {
        // SAFETY: the function takes any value and only says whether it names a window. Test:
        // a_closed_window_is_refused.
        if unsafe { IsWindow(window) } == 0 {
            return Err(BackgroundError::NoWindow);
        }
        Ok(())
    }

    #[expect(unsafe_code, reason = "the user32 call of this FFI shell (ADR 0040)")]
    fn brush(window: isize) -> isize {
        // SAFETY: the function reads one value of the window's class and takes no pointer; a
        // handle that names no window gives 0. Test:
        // a_window_reads_back_the_last_background_it_was_given.
        unsafe { GetClassLongPtrW(window, BRUSH) }
    }

    #[expect(
        unsafe_code,
        reason = "the user32 and gdi32 calls of this FFI shell (ADR 0040)"
    )]
    pub(super) fn set(window: isize, colour: u32) -> Result<(), BackgroundError> {
        alive(window)?;
        // SAFETY: the function takes a colour and gives a new brush this code owns, or 0. Test:
        // a_window_reads_back_the_last_background_it_was_given.
        let new = unsafe { CreateSolidBrush(colour) };
        if new == 0 {
            return Err(refused());
        }
        // SAFETY: the index names the class's brush and `new` is a live brush, which the class
        // owns from here on; no pointer is passed. The system refuses a window of another
        // process. Test: a_window_reads_back_the_last_background_it_was_given.
        let old = unsafe { SetClassLongPtrW(window, BRUSH, new) };
        if old == 0 && brush(window) != new {
            let error = refused();
            // SAFETY: the class did not take `new`, so this code still owns it and nothing else
            // names it.
            unsafe { DeleteObject(new) };
            return Err(error);
        }
        if !(0..=SYSTEM_COLOURS).contains(&old) {
            // SAFETY: only the class named `old`, and it names `new` now. A value that names no
            // object is refused without effect. Test: many_changes_leave_no_brush_behind.
            unsafe { DeleteObject(old) };
        }
        // SAFETY: a null rectangle means the whole client area; nothing else is passed. The
        // repaint it asks for comes later, through the event loop.
        unsafe { InvalidateRect(window, std::ptr::null(), 1) };
        Ok(())
    }

    #[expect(unsafe_code, reason = "the gdi32 call of this FFI shell (ADR 0040)")]
    pub(super) fn get(window: isize) -> Result<Option<[u8; 3]>, BackgroundError> {
        alive(window)?;
        let brush = brush(window);
        let mut out = LogBrush::default();
        let size = i32::try_from(size_of::<LogBrush>()).unwrap_or(0);
        // SAFETY: `out` is a whole `LOGBRUSH` of `size` bytes, writable for the call; the function
        // writes no more than `size` and gives 0 for a value that names no brush. Test:
        // a_window_reads_back_the_last_background_it_was_given.
        let read = unsafe { GetObjectW(brush, size, (&raw mut out).cast()) };
        if read == 0 {
            return Ok(None);
        }
        let [r, g, b, _] = out.colour.to_le_bytes();
        Ok(Some([r, g, b]))
    }
}
