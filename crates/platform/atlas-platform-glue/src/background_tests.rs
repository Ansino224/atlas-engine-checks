//! The colour Windows gives the parts of a window nothing drew yet: a real set and read back on a
//! hidden window of a class of this test's own.

#[cfg(windows)]
use crate::background::colour_ref;
use crate::background::{set_window_background, window_background, BackgroundError};

const DARK: [u8; 3] = [0x12, 0x14, 0x19];

#[test]
fn no_window_has_no_background() {
    assert_eq!(
        set_window_background(0, DARK),
        Err(BackgroundError::NoWindow)
    );
    assert_eq!(window_background(0), Err(BackgroundError::NoWindow));
}

#[cfg(not(windows))]
#[test]
fn elsewhere_there_is_no_background() {
    assert_eq!(
        set_window_background(1, DARK),
        Err(BackgroundError::Unsupported)
    );
    assert_eq!(window_background(1), Err(BackgroundError::Unsupported));
}

#[cfg(windows)]
#[test]
fn a_colour_is_written_blue_first() {
    assert_eq!(colour_ref([0x12, 0x34, 0x56]), 0x0056_3412);
    assert_eq!(colour_ref([255, 0, 0]), 0xFF);
}

#[cfg(windows)]
mod window {
    use std::ffi::c_void;

    use super::*;

    /// `WNDCLASSW` of the Windows API.
    #[repr(C)]
    struct Class {
        style: u32,
        procedure: unsafe extern "system" fn(isize, u32, usize, isize) -> isize,
        spare_bytes: i32,
        spare_bytes_of_window: i32,
        instance: isize,
        icon: isize,
        cursor: isize,
        background: isize,
        menu: *const u16,
        name: *const u16,
    }

    #[link(name = "user32")]
    extern "system" {
        fn DefWindowProcW(window: isize, message: u32, w: usize, l: isize) -> isize;
        fn RegisterClassW(class: *const Class) -> u16;
        fn UnregisterClassW(name: *const u16, instance: isize) -> i32;
        fn CreateWindowExW(
            ex_style: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: isize,
            menu: isize,
            instance: isize,
            param: *mut c_void,
        ) -> isize;
        fn DestroyWindow(window: isize) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
    }

    /// A hidden window of a class with no background, as the windowing library registers its own.
    struct TestWindow {
        handle: isize,
        class: Vec<u16>,
        instance: isize,
    }

    impl TestWindow {
        #[expect(
            unsafe_code,
            reason = "the test's own window and class, user32 (ADR 0040)"
        )]
        fn new(tag: &str) -> Self {
            let name = format!("atlas-glue-{}-{tag}\0", std::process::id());
            let class: Vec<u16> = name.encode_utf16().collect();
            // SAFETY: a null name asks for this executable's own module, which stays loaded.
            let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
            let of = Class {
                style: 0,
                procedure: DefWindowProcW,
                spare_bytes: 0,
                spare_bytes_of_window: 0,
                instance,
                icon: 0,
                cursor: 0,
                background: 0,
                menu: std::ptr::null(),
                name: class.as_ptr(),
            };
            // SAFETY: `of` is a whole `WNDCLASSW` whose name is NUL-terminated and alive for the
            // call; the system copies it. The procedure is the system's own.
            assert_ne!(unsafe { RegisterClassW(&raw const of) }, 0, "no class");
            // SAFETY: the class was just registered, both strings are NUL-terminated and alive for
            // the call, and the style 0 has no `WS_VISIBLE`: the window is never shown.
            let handle = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    class.as_ptr(),
                    0,
                    0,
                    0,
                    100,
                    100,
                    0,
                    0,
                    instance,
                    std::ptr::null_mut(),
                )
            };
            assert_ne!(handle, 0, "the test window was not made");
            Self {
                handle,
                class,
                instance,
            }
        }

        /// Destroys the window now; its handle then names no window.
        #[expect(unsafe_code, reason = "the test's own window, user32 (ADR 0040)")]
        fn close(&mut self) {
            if self.handle != 0 {
                // SAFETY: the handle is a window this thread made and has not destroyed yet.
                unsafe { DestroyWindow(self.handle) };
                self.handle = 0;
            }
        }
    }

    impl Drop for TestWindow {
        #[expect(unsafe_code, reason = "the test's own class, user32 (ADR 0040)")]
        fn drop(&mut self) {
            self.close();
            // SAFETY: the class is this value's own, no window of it is left, and its name is
            // NUL-terminated and alive for the call.
            unsafe { UnregisterClassW(self.class.as_ptr(), self.instance) };
        }
    }

    #[test]
    fn a_window_reads_back_the_last_background_it_was_given() {
        let window = TestWindow::new("reads-back");
        assert_eq!(window_background(window.handle), Ok(None), "none at first");
        for rgb in [DARK, [0xF0, 0xF1, 0xF3], [255, 0, 0], [0, 0, 0], DARK] {
            assert_eq!(set_window_background(window.handle, rgb), Ok(()));
            assert_eq!(window_background(window.handle), Ok(Some(rgb)));
        }
    }

    #[test]
    fn a_closed_window_is_refused() {
        let mut window = TestWindow::new("closed");
        let handle = window.handle;
        window.close();
        assert_eq!(
            set_window_background(handle, DARK),
            Err(BackgroundError::NoWindow)
        );
        assert_eq!(window_background(handle), Err(BackgroundError::NoWindow));
    }

    /// A theme changed again and again leaves nothing behind: the brush before is deleted. A
    /// process may hold 10 000 of them, so a leak ends this loop.
    #[test]
    fn many_changes_leave_no_brush_behind() {
        let window = TestWindow::new("many");
        for n in 0..20_000_u32 {
            let [r, g, b, _] = n.to_le_bytes();
            assert_eq!(set_window_background(window.handle, [r, g, b]), Ok(()));
        }
    }
}
