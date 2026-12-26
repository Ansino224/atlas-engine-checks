//! Starting a program by its path. Every place of the engine that starts a program a person has
//! somewhere (an exported game, the Studio, the uninstaller) does it with [`command`].

use std::ffi::OsStr;
#[cfg(windows)]
use std::ffi::OsString;
#[cfg(windows)]
use std::path::Path;
use std::process::Command;

/// A [`Command`] that starts `program`: a path of any length, or a name to look for in `PATH`.
///
/// Windows starts a program by a path of 260 UTF-16 units or more only in its `\\?\` form (or
/// when the program that starts it asks for long paths and the system allows them). The standard
/// library gives that form to a path of 247 to 259 units and hands over a longer one as it is
/// (Rust 1.97, `to_user_path`), so such a path gets it here.
#[must_use]
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let program = program.as_ref();
    #[cfg(windows)]
    if let Some(long) = long_form(Path::new(program)) {
        return Command::new(long);
    }
    Command::new(program)
}

/// The longest path left to the standard library: with the `.exe` it may add, it is 259 units.
#[cfg(windows)]
const LONGEST_PLAIN: usize = 255; // fixed: MAX_PATH less the 0 at its end and `.exe`

/// The `\\?\` form of `program` when its full path is over [`LONGEST_PLAIN`]; `None` for a
/// shorter one, a bare name (looked for in `PATH`) and a path that has the form already.
#[cfg(windows)]
fn long_form(program: &Path) -> Option<OsString> {
    use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
    use std::path::{Component, Prefix};

    if program.components().count() < 2 {
        return None;
    }
    // Full and with `\` only: nothing in the long form is resolved.
    let full = std::path::absolute(program).ok()?;
    if full.as_os_str().encode_wide().count() <= LONGEST_PLAIN {
        return None;
    }
    let Some(Component::Prefix(prefix)) = full.components().next() else {
        return None;
    };
    let mut long = OsString::from(r"\\?\");
    match prefix.kind() {
        Prefix::Disk(_) => long.push(&full),
        // `\\server\share\...` keeps one of its two first `\`.
        Prefix::UNC(..) => {
            let units: Vec<u16> = full.as_os_str().encode_wide().skip(1).collect();
            long.push("UNC");
            long.push(OsString::from_wide(&units));
        }
        _ => return None,
    }
    Some(long)
}
