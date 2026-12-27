//! The one place where the processes of the CI are built. On Windows every one of them is
//! created without a console window, so nothing flashes when `atlas-ci` is started from a parent
//! that has no console (an editor, a scheduler, an agent). A test fails when another source file
//! builds a process by itself (see `quiet_tests`).
//!
//! When a standard stream of `atlas-ci` is a terminal, there is a console the child can share: it
//! gets no window of its own then, so the flag is left off and the Ctrl-C typed in that terminal
//! reaches the child as well (L-ci-14; a child with its own hidden console never sees it).
//! Without a terminal the flag stays.

use std::ffi::OsStr;
use std::io::IsTerminal;
use std::process::Command;

/// `CREATE_NO_WINDOW`: a console program gets no console window.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000; // fixed: the Windows process creation flag

/// `IDLE_PRIORITY_CLASS`: the process runs only when the machine is idle (`ATLAS_LOW=1`).
pub const IDLE_PRIORITY_CLASS: u32 = 0x0000_0040; // fixed: the Windows process creation flag

/// `BELOW_NORMAL_PRIORITY_CLASS`: the process gives way to every program of normal priority.
pub const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000; // fixed: the Windows process creation flag

/// The Windows creation flags of a CI process; `low` adds the idle priority class, and
/// `on_terminal` (a console the child shares) leaves out `CREATE_NO_WINDOW`.
pub fn creation_flags(low: bool, on_terminal: bool) -> u32 {
    let window = if on_terminal { 0 } else { CREATE_NO_WINDOW };
    if low {
        window | IDLE_PRIORITY_CLASS
    } else {
        window
    }
}

/// The creation flags of a CI process that asks for a Windows priority class (`priority`, one of
/// the `*_PRIORITY_CLASS` flags): the priority is added to the console rule of
/// [`creation_flags`], never put in its place (the benchmarks' cargo once ran with the priority
/// alone, and so without `CREATE_NO_WINDOW`). A test fails when a `creation_flags` call takes a
/// value that does not come from here.
pub fn flags_with_priority(priority: u32, on_terminal: bool) -> u32 {
    creation_flags(false, on_terminal) | priority
}

/// True when any of standard input, output and error (in that order) is a terminal.
pub fn on_terminal(streams: [bool; 3]) -> bool {
    streams.contains(&true)
}

/// True when a standard stream of this process is a terminal.
pub fn this_process_on_terminal() -> bool {
    on_terminal([
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
        std::io::stderr().is_terminal(),
    ])
}

/// A process to start, with no console window on Windows unless it shares a terminal's console.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(creation_flags(false, this_process_on_terminal()));
    }
    command
}
