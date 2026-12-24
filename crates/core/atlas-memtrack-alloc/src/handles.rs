//! How many handles of the system the process holds.

/// The open handles of this process (files, threads, events, sockets), `None` where the system
/// has no such count.
#[must_use]
pub fn process_handles() -> Option<u32> {
    #[cfg(windows)]
    return windows::count();
    #[cfg(not(windows))]
    None
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessHandleCount(process: *mut c_void, count: *mut u32) -> i32;
    }

    #[expect(unsafe_code, reason = "two calls of kernel32 (ADR 0040)")]
    pub fn count() -> Option<u32> {
        let mut count = 0_u32;
        // SAFETY: the first call takes nothing and gives a constant that names this process and
        // is never closed; the second writes one u32 to `count`, which is alive
        // (`an_open_file_is_one_handle_more`).
        let read = unsafe { GetProcessHandleCount(GetCurrentProcess(), &raw mut count) };
        (read != 0).then_some(count)
    }
}
