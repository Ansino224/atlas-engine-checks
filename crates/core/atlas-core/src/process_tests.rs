//! Tests of `process`: a program starts by a path of every length around the old limit of
//! Windows, whatever the length of the temporary folder is.

use std::fs;
use std::path::{Path, PathBuf};

use crate::process::command;

/// A temporary folder removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The length of `path` as Windows counts it: UTF-16 units, without the 0 at its end.
fn units(path: &Path) -> usize {
    path.to_str().unwrap().encode_utf16().count()
}

/// A path of exactly `length` units: `file` in folders with accents below `base`.
fn path_of(base: &Path, file: &str, length: usize) -> PathBuf {
    let mut path = base.to_path_buf();
    // Of the folders, each with its separator.
    let mut left = length - file.len() - 1 - units(base);
    while left > 0 {
        // Never 1 unit left over: a separator needs a name.
        let folder = if left <= 60 { left } else { 40 };
        path.push("\u{f3}".repeat(folder - 1));
        left -= folder;
    }
    path.push(file);
    assert_eq!(units(&path), length);
    path
}

#[test]
fn a_program_starts_by_a_path_of_every_length() {
    let scratch = Scratch(std::env::temp_dir().join(format!("atlas-start-{}", std::process::id())));
    fs::create_dir_all(&scratch.0).unwrap();
    // This test program, which lists its tests and ends.
    let program = scratch.0.join("program");
    fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    let suffix = std::env::consts::EXE_SUFFIX;
    let mut failed = Vec::new();
    for length in 240..=270 {
        let whole = path_of(&scratch.0, &format!("whole{suffix}"), length);
        // As a person may name it: Windows adds the `.exe`.
        let bare = path_of(&scratch.0, "bare", length);
        let mut forms = vec![("whole", whole.clone()), ("without .exe", bare.clone())];
        if cfg!(windows) {
            // As `current_exe` may give it.
            let verbatim = format!(r"\\?\{}", whole.display());
            forms.push(("verbatim", verbatim.into()));
        }
        let bare_file = bare.with_file_name(format!("bare{suffix}"));
        for file in [&whole, &bare_file] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::hard_link(&program, file).unwrap();
        }
        for (form, path) in forms {
            match command(&path).arg("--list").output() {
                Ok(output) if output.status.success() => {}
                Ok(output) => failed.push(format!("{length} {form}: {}", output.status)),
                Err(error) => failed.push(format!("{length} {form}: {error}")),
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn a_name_and_a_short_path_stay_as_they_are() {
    let (name, short) = ("some-program", "folder/some-program.exe");
    assert_eq!(command(name).get_program(), name);
    assert_eq!(command(short).get_program(), short);
}

#[cfg(windows)]
#[test]
fn a_long_path_gets_the_prefix_of_its_kind() {
    let long = "a".repeat(100);
    let (disk, share) = (
        format!(r"C:\{long}\{long}\{long}\x.exe"),
        format!(r"\\server\share\{long}\{long}\{long}\x.exe"),
    );
    for (given, wanted) in [
        (disk.clone(), format!(r"\\?\{disk}")),
        (disk.replace('\\', "/"), format!(r"\\?\{disk}")),
        (share.clone(), format!(r"\\?\UNC\{}", &share[2..])),
        (format!(r"\\?\{disk}"), format!(r"\\?\{disk}")),
    ] {
        assert_eq!(command(&given).get_program(), &*wanted, "{given}");
    }
}
