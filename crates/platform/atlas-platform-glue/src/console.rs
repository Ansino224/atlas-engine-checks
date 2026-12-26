//! The console of a Windows-subsystem program.
//!
//! A Windows-subsystem program (the Studio) opens no console window when Explorer or a shortcut
//! starts it, but it has no console either: a terminal that starts it would not see its text.
//! Measured on 2026-12-05 (Windows 11, a test program built both ways): with the window subsystem,
//! output redirected to a pipe or a file arrives; output to a terminal does not, whether the
//! terminal's console handles are handed over or the program is typed at a prompt. Attaching to
//! the console of the parent process makes both terminal cases print.
//!
//! [`attach_parent_console`] attaches, and then gives back every standard handle that was set
//! before: a command line that redirected the output to a file (`> out.txt` at a `cmd` prompt)
//! keeps its file, because attaching replaces the handles a starter did not hand over explicitly.
//! A stream that had no handle (a program typed at the prompt) writes to the terminal.

/// What [`attach_parent_console`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attach {
    /// The process writes to the console of its starter (a terminal).
    Attached,
    /// Not attached: the starter has no console (Explorer, a window program), this process has
    /// one already, or the process named has none. The operating system's error code.
    NotAttached(i32),
    /// Not Windows: a program's streams are always the terminal's.
    Unsupported,
}

/// The process id that names the parent process (`ATTACH_PARENT_PROCESS`).
#[cfg(windows)]
const PARENT: u32 = u32::MAX; // fixed: ATTACH_PARENT_PROCESS of the Windows API, (DWORD)-1

/// Attaches this process to the console of the process that started it, keeping every standard
/// handle that was set (see the module). Call it first in `main`, before anything prints.
pub fn attach_parent_console() -> Attach {
    #[cfg(windows)]
    return attach_console(PARENT);
    #[cfg(not(windows))]
    return Attach::Unsupported;
}

/// Attaches this process to the console of process `pid`, keeping every standard handle that was
/// set. Public for the invalid-argument tests of ADR 0040; programs call
/// [`attach_parent_console`].
pub fn attach_console(pid: u32) -> Attach {
    #[cfg(windows)]
    return windows::attach(pid);
    #[cfg(not(windows))]
    {
        let _ = pid;
        Attach::Unsupported
    }
}

/// True when a standard handle value is set: neither null nor `INVALID_HANDLE_VALUE`. The safe
/// decision of the shell: only such a handle is given back after attaching.
#[cfg(any(windows, test))]
pub(crate) fn kept(raw: usize) -> bool {
    raw != 0 && raw != usize::MAX
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    use super::{kept, Attach};

    /// `STD_INPUT_HANDLE`, `STD_OUTPUT_HANDLE` and `STD_ERROR_HANDLE`: (DWORD)-10, -11 and -12.
    const STREAMS: [u32; 3] = [u32::MAX - 9, u32::MAX - 10, u32::MAX - 11]; // fixed: the Windows API values

    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn SetStdHandle(which: u32, handle: *mut c_void) -> i32;
        fn AttachConsole(process: u32) -> i32;
    }

    #[expect(
        unsafe_code,
        reason = "the three Windows API calls of this FFI shell (ADR 0040)"
    )]
    pub(super) fn attach(pid: u32) -> Attach {
        let saved = STREAMS.map(|which| {
            // SAFETY: GetStdHandle takes one of the three documented stream constants and returns
            // a handle value (possibly null or INVALID_HANDLE_VALUE); nothing is dereferenced or
            // closed. Test: a_process_without_a_console_attaches_to_its_parents.
            let handle = unsafe { GetStdHandle(which) };
            (which, handle)
        });
        // SAFETY: AttachConsole takes any process id and only reads it; an id that names no
        // process, a process with no console, or a call from a process that has one fails with
        // an error code and changes nothing. Test:
        // attaching_where_no_console_can_be_had_fails_with_a_code.
        let attached = unsafe { AttachConsole(pid) } != 0;
        if !attached {
            let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(-1);
            return Attach::NotAttached(code);
        }
        for (which, handle) in saved {
            if kept(handle.addr()) {
                // SAFETY: the handle is the value GetStdHandle gave for the same stream a moment
                // ago, still owned by this process (nothing closed it); SetStdHandle only stores
                // it. Test: a_process_without_a_console_attaches_to_its_parents (the leaf's pipe).
                let _ = unsafe { SetStdHandle(which, handle) };
            }
        }
        Attach::Attached
    }
}
