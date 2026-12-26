//! The Recycle Bin call: the invalid-argument surface of ADR 0040 decision 3, and a real move on
//! Windows. The two real tests are ignored, because a CI run on the owner's machine would fill the
//! Recycle Bin: run them by hand with `cargo test -p atlas-platform-glue recycle -- --ignored`.
//! They put a few small files of their own (named with the process id and the test name) there.

use std::path::{Path, PathBuf};

#[cfg(windows)]
use crate::recycle::{checked, recycle_by, size_of, Bin, DRIVE_FIXED, MAX_PATH_UNITS};
use crate::recycle::{recycle, recycle_or_delete, RecycleError};

/// A fresh folder of this test under the temporary folder, named with the process id.
fn folder(test: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("atlas-glue-recycle-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn an_empty_list_is_refused() {
    let none: [&Path; 0] = [];
    assert_eq!(recycle(&none), Err(RecycleError::Empty));
    assert_eq!(recycle_or_delete(&none), Err(RecycleError::Empty));
}

#[cfg(windows)]
#[test]
#[ignore = "moves files to the user's Recycle Bin; run by hand"]
fn files_moved_to_the_recycle_bin_leave_their_folder() {
    let dir = folder("files_moved_to_the_recycle_bin_leave_their_folder");
    let file = dir.join("a.txt");
    std::fs::write(&file, b"a").unwrap();
    let sub = dir.join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("b.txt"), b"b").unwrap();
    let keep = dir.join("keep.txt");
    std::fs::write(&keep, b"keep").unwrap();

    let moved = recycle(&[&file, &sub]);
    assert_eq!(moved, Ok(vec![file.clone(), sub.clone()]));
    assert!(!file.exists());
    assert!(!sub.exists());
    assert!(keep.exists(), "a file not listed stays");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(windows)]
#[test]
fn a_missing_path_is_a_coded_error_naming_it() {
    let dir = folder("a_missing_path_is_a_coded_error_naming_it");
    let real = dir.join("real.txt");
    std::fs::write(&real, b"r").unwrap();
    let missing = dir.join("missing.txt");
    assert_eq!(
        recycle(&[&real, &missing]),
        Err(RecycleError::Missing(missing.clone()))
    );
    assert!(real.exists(), "nothing moves when one path is refused");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(windows)]
#[test]
#[ignore = "moves files to the user's Recycle Bin; run by hand"]
fn a_listed_path_twice_moves_once() {
    let dir = folder("a_listed_path_twice_moves_once");
    let file = dir.join("twice.txt");
    std::fs::write(&file, b"t").unwrap();
    assert_eq!(recycle(&[&file, &file]), Ok(vec![file.clone()]));
    assert!(!file.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// ADR 0040 decision 3: a path the shell must not get is refused before the call, naming it.
#[cfg(windows)]
#[test]
fn recycle_refuses_roots_shares_nul_and_long_paths() {
    for root in [r"C:\", r"\\?\C:\", r"C:\.."] {
        assert!(
            matches!(checked(Path::new(root)), Err(RecycleError::BadPath(_))),
            "{root}"
        );
    }
    for share in [r"\\server\share\file.txt", r"\\?\UNC\server\share\file.txt"] {
        assert_eq!(
            checked(Path::new(share)),
            Err(RecycleError::NoRecycleBin(PathBuf::from(share)))
        );
    }
    let nul = PathBuf::from("C:\\a\0b.txt");
    assert_eq!(checked(&nul), Err(RecycleError::BadPath(nul.clone())));
    let longest = format!(r"C:\{}", "a".repeat(MAX_PATH_UNITS - 3));
    assert_eq!(checked(Path::new(&longest)), Ok(PathBuf::from(&longest)));
    let long = format!(r"C:\{}", "a".repeat(MAX_PATH_UNITS - 2));
    assert_eq!(
        checked(Path::new(&long)),
        Err(RecycleError::TooLong(PathBuf::from(&long)))
    );
    assert_eq!(MAX_PATH_UNITS, 259, "MAX_PATH without its NUL");
}

/// The shell takes no `\\?\` prefix: a verbatim drive path is given back plain, and a relative
/// path is made absolute against the current folder, with `..` resolved.
#[cfg(windows)]
#[test]
fn recycle_paths_are_made_absolute_and_plain() {
    assert_eq!(
        checked(Path::new(r"\\?\C:\x\y.txt")),
        Ok(PathBuf::from(r"C:\x\y.txt"))
    );
    assert_eq!(
        checked(Path::new(r"C:\x\..\y.txt")),
        Ok(PathBuf::from(r"C:\y.txt"))
    );
    let here = std::env::current_dir().unwrap();
    assert_eq!(checked(Path::new("z.txt")), Ok(here.join("z.txt")));
}

#[cfg(not(windows))]
#[test]
fn elsewhere_there_is_no_recycle_bin() {
    assert!(!crate::recycle::has_recycle_bin());
    let dir = folder("elsewhere_there_is_no_recycle_bin");
    let file = dir.join("a.txt");
    std::fs::write(&file, b"a").unwrap();
    assert_eq!(recycle(&[&file]), Err(RecycleError::Unsupported));
    assert_eq!(recycle_or_delete(&[&file]), Err(RecycleError::Unsupported));
    assert!(file.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(windows)]
#[test]
fn windows_has_a_recycle_bin() {
    assert!(crate::recycle::has_recycle_bin());
}

/// A fixed drive whose bin is on and holds `capacity` bytes.
#[cfg(windows)]
fn bin(capacity: Option<u64>) -> Bin {
    Bin {
        root: PathBuf::from("C:/"),
        kind: DRIVE_FIXED,
        off: false,
        capacity,
    }
}

/// [`recycle_by`] over a drive that answers `bin` and a shell that only counts its calls: what it
/// gives and how often the shell was called.
#[cfg(windows)]
fn asked(
    paths: &[&Path],
    for_good: bool,
    bin: Option<&Bin>,
) -> (Result<Vec<PathBuf>, RecycleError>, usize) {
    let mut calls = 0;
    let result = recycle_by(paths, for_good, &|_| bin.cloned(), &mut |_| {
        calls += 1;
        Ok(())
    });
    (result, calls)
}

/// L-platform-glue-04: the shell deletes for good, without asking, where the bin keeps nothing.
#[cfg(windows)]
#[test]
fn recycle_refuses_what_the_bin_would_not_keep() {
    let dir = folder("recycle_refuses_what_the_bin_would_not_keep");
    let file = dir.join("a.txt");
    std::fs::write(&file, b"only copy").unwrap();
    let off = Bin {
        off: true,
        ..bin(None)
    };
    // Unknown, no root, removable, network, optical, memory: the kinds of GetDriveTypeW.
    let others = [0, 1, 2, 4, 5, 6].map(|kind| Bin { kind, ..bin(None) });
    let bins = others.iter().chain([&off]).map(Some).chain([None]);
    for bin in bins {
        let refused = Err(RecycleError::NoRecycleBin(file.clone()));
        assert_eq!(asked(&[&file], false, bin), (refused, 0), "{bin:?}");
        assert!(file.exists());
        // The caller says a delete for good is accepted: the shell gets the list. It did nothing
        // here, so the file is named as still there.
        let left = Err(RecycleError::NotMoved(file.clone()));
        assert_eq!(asked(&[&file], true, bin), (left, 1), "{bin:?}");
    }
    let (result, calls) = asked(&[&file], false, Some(&bin(None)));
    assert_eq!(
        (result, calls),
        (Err(RecycleError::NotMoved(file.clone())), 1)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(windows)]
#[test]
fn recycle_refuses_more_than_the_bin_takes() {
    let dir = folder("recycle_refuses_more_than_the_bin_takes");
    let sub = dir.join("sub");
    std::fs::create_dir_all(sub.join("deep")).unwrap();
    std::fs::write(sub.join("b.txt"), b"12345").unwrap();
    std::fs::write(sub.join("deep/c.txt"), b"1234").unwrap();
    let file = dir.join("a.txt");
    std::fs::write(&file, b"123").unwrap();
    assert_eq!((size_of(&sub), size_of(&file)), (9, 3));
    let small = |capacity, for_good| asked(&[&sub, &file], for_good, Some(&bin(Some(capacity))));
    assert_eq!(small(12, false).1, 1, "just enough for both");
    assert_eq!(
        small(11, false),
        (Err(RecycleError::BinTooSmall(file.clone())), 0),
        "the two together do not fit"
    );
    assert_eq!(
        small(8, false),
        (Err(RecycleError::BinTooSmall(sub.clone())), 0)
    );
    assert_eq!(small(8, true).1, 1, "accepted for good");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The real calls that ask a drive: the one Windows is on has its bin, a share is no drive.
#[cfg(windows)]
#[test]
fn this_machine_s_own_drive_has_a_bin() {
    let dir = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap();
    let bin = crate::recycle::windows::bin_of(&dir).unwrap();
    assert_eq!(bin.kind, DRIVE_FIXED);
    assert_eq!(bin.root.components().count(), 2, "{bin:?}");
    assert!(dir.starts_with(&bin.root));
}
