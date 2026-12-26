//! The Recycle Bin: files and folders moved there in one shell call, undo kept, no shell dialog.
//!
//! The Studio's Files panel deletes through [`recycle`] (FB-1, studio-ux section 9.1): a delete
//! is never for good, the Recycle Bin is the second chance. Every path is checked in safe code
//! before the call, and nothing moves when one is refused (ADR 0040 decision 3): the list is not
//! empty, each path exists, has a plain absolute form the shell takes (no `\\?\` prefix, at most
//! [`MAX_PATH_UNITS`] units), is not a drive root, and is not on a network share, which has no
//! Recycle Bin. After the call each path is checked again: one still there is an error naming it.
//!
//! Where the bin would keep nothing the shell deletes for good, and without its dialogs it does not
//! even ask (L-platform-glue-04). So the drive is asked first, and [`recycle`] refuses a file on a
//! removable, network, optical or memory drive, on a drive whose bin is turned off (in its
//! properties or by a policy) and one larger than the bin takes. Only [`recycle_or_delete`], for a
//! caller whose person accepted a delete for good, goes on.

#[cfg(windows)]
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Why [`recycle`] refused or failed. Every variant about one path names it as the caller gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecycleError {
    /// The list is empty.
    Empty,
    /// The path does not exist.
    Missing(PathBuf),
    /// The path holds a NUL, has no plain absolute form, or is a drive root.
    BadPath(PathBuf),
    /// The absolute path is longer than [`MAX_PATH_UNITS`] UTF-16 units.
    TooLong(PathBuf),
    /// The path is on a network share or a drive that has no Recycle Bin, or whose bin is turned
    /// off: it would be deleted for good.
    NoRecycleBin(PathBuf),
    /// The path, with those listed before it on the same drive, is larger than the Recycle Bin of
    /// the drive takes: it would be deleted for good.
    BinTooSmall(PathBuf),
    /// The shell refused the move (its result code).
    Shell(i32),
    /// The shell stopped before moving every path.
    Aborted,
    /// The shell answered but the path is still there.
    NotMoved(PathBuf),
    /// Not Windows: there is no Recycle Bin this crate reaches.
    Unsupported,
}

/// The longest absolute path the shell call takes, in UTF-16 units, without its NUL.
pub const MAX_PATH_UNITS: usize = 259; // fixed: MAX_PATH (260) of the Windows API with its NUL

/// True where [`recycle`] can work; a program offers no Delete elsewhere.
pub fn has_recycle_bin() -> bool {
    cfg!(windows)
}

/// Moves every path (files and folders) to the Recycle Bin in one call and gives back their
/// absolute paths in the order given, a path listed twice once. Nothing moves when a path is
/// refused before the call, and a path the bin would not keep is refused: nothing is deleted for
/// good.
///
/// # Errors
/// [`RecycleError::Empty`]; before the call, naming the path: `Missing`, `BadPath`, `TooLong`,
/// `NoRecycleBin`, `BinTooSmall`; after it: `Shell`, `Aborted`, `NotMoved`; `Unsupported` on other
/// systems.
pub fn recycle<P: AsRef<Path>>(paths: &[P]) -> Result<Vec<PathBuf>, RecycleError> {
    run(paths, false)
}

/// [`recycle`], where a path on a drive whose Recycle Bin would not keep it is deleted **for good**:
/// only for a caller whose person was told so and accepted it. A path on a network share is still
/// refused.
///
/// # Errors
/// Those of [`recycle`], without `BinTooSmall`.
pub fn recycle_or_delete<P: AsRef<Path>>(paths: &[P]) -> Result<Vec<PathBuf>, RecycleError> {
    run(paths, true)
}

fn run<P: AsRef<Path>>(paths: &[P], for_good: bool) -> Result<Vec<PathBuf>, RecycleError> {
    if paths.is_empty() {
        return Err(RecycleError::Empty);
    }
    #[cfg(windows)]
    return recycle_by(paths, for_good, &windows::bin_of, &mut windows::delete);
    #[cfg(not(windows))]
    {
        let _ = for_good;
        Err(RecycleError::Unsupported)
    }
}

/// `GetDriveTypeW`: a drive that stays in the machine, the only kind with a Recycle Bin.
#[cfg(windows)]
pub(crate) const DRIVE_FIXED: u32 = 3; // fixed: the Windows API value

/// What a drive says of its Recycle Bin.
#[cfg(windows)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bin {
    /// The root of the drive (`C:\`, or the folder it is mounted in).
    pub(crate) root: PathBuf,
    /// Its kind, as `GetDriveTypeW` gives it.
    pub(crate) kind: u32,
    /// The bin is turned off, in its properties or by a policy.
    pub(crate) off: bool,
    /// The most bytes the bin holds, when its properties say it.
    pub(crate) capacity: Option<u64>,
}

#[cfg(windows)]
impl Bin {
    /// Whether the drive has a Recycle Bin that is on.
    pub(crate) fn is_on(&self) -> bool {
        self.kind == DRIVE_FIXED && !self.off
    }
}

/// The bytes of the file or folder `path`, a link counted as itself.
#[cfg(windows)]
pub(crate) fn size_of(path: &Path) -> u64 {
    let mut left = vec![path.to_path_buf()];
    let mut size = 0u64;
    while let Some(path) = left.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            let inside = std::fs::read_dir(&path).into_iter().flatten().flatten();
            left.extend(inside.map(|entry| entry.path()));
        } else {
            size = size.saturating_add(meta.len());
        }
    }
    size
}

/// [`recycle`] over what asks a path's drive for its bin (`None`: it does not answer, so it keeps
/// nothing) and what hands the shell its list.
#[cfg(windows)]
pub(crate) fn recycle_by<P: AsRef<Path>>(
    paths: &[P],
    for_good: bool,
    bin_of: &dyn Fn(&Path) -> Option<Bin>,
    delete: &mut dyn FnMut(&[u16]) -> Result<(), RecycleError>,
) -> Result<Vec<PathBuf>, RecycleError> {
    use std::os::windows::ffi::OsStrExt;

    let mut list: Vec<PathBuf> = Vec::with_capacity(paths.len());
    let mut held: BTreeMap<PathBuf, u64> = BTreeMap::new();
    for given in paths {
        let given = given.as_ref();
        let absolute = checked(given)?;
        if std::fs::symlink_metadata(&absolute).is_err() {
            return Err(RecycleError::Missing(given.to_path_buf()));
        }
        if list.contains(&absolute) {
            continue;
        }
        if !for_good {
            let bin = bin_of(&absolute)
                .filter(Bin::is_on)
                .ok_or_else(|| RecycleError::NoRecycleBin(given.to_path_buf()))?;
            if let Some(capacity) = bin.capacity {
                let held = held.entry(bin.root).or_default();
                *held = held.saturating_add(size_of(&absolute));
                if *held > capacity {
                    return Err(RecycleError::BinTooSmall(given.to_path_buf()));
                }
            }
        }
        list.push(absolute);
    }
    // The shell's list: each path with its NUL, and one more NUL at the end.
    let mut from: Vec<u16> = Vec::new();
    for path in &list {
        from.extend(path.as_os_str().encode_wide());
        from.push(0);
    }
    from.push(0);
    delete(&from)?;
    if let Some(left) = list
        .iter()
        .find(|path| std::fs::symlink_metadata(path).is_ok())
    {
        return Err(RecycleError::NotMoved(left.clone()));
    }
    Ok(list)
}

/// The plain absolute form of `path` the shell takes, refused when it cannot be recycled safely.
/// It reads no file (the existence check is the caller's).
#[cfg(windows)]
pub(crate) fn checked(path: &Path) -> Result<PathBuf, RecycleError> {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Prefix};

    let bad = || RecycleError::BadPath(path.to_path_buf());
    if path.as_os_str().encode_wide().any(|unit| unit == 0) {
        return Err(bad());
    }
    let mut absolute = std::path::absolute(path).map_err(|_| bad())?;
    let Some(Component::Prefix(prefix)) = absolute.components().next() else {
        return Err(bad());
    };
    match prefix.kind() {
        Prefix::Disk(_) => {}
        Prefix::VerbatimDisk(drive) => {
            // The shell takes no `\\?\` path: the same path written plainly, then made absolute
            // again, because a verbatim path keeps its `..` parts.
            let mut plain = PathBuf::from(format!("{}:\\", char::from(drive)));
            plain.extend(
                absolute
                    .components()
                    .skip_while(|part| matches!(part, Component::Prefix(_) | Component::RootDir)),
            );
            absolute = std::path::absolute(&plain).map_err(|_| bad())?;
        }
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => {
            return Err(RecycleError::NoRecycleBin(path.to_path_buf()));
        }
        Prefix::Verbatim(_) | Prefix::DeviceNS(_) => return Err(bad()),
    }
    if absolute.parent().is_none() {
        return Err(bad());
    }
    if absolute.as_os_str().encode_wide().count() > MAX_PATH_UNITS {
        return Err(RecycleError::TooLong(path.to_path_buf()));
    }
    Ok(absolute)
}

#[cfg(windows)]
pub(crate) mod windows {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use super::{Bin, RecycleError, MAX_PATH_UNITS};
    use crate::registry::{turned_on, value, RegValue, UserKey};

    /// Where the shell keeps the properties of each drive's bin, by the id of the volume.
    const BINS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume"; // fixed: the key Explorer writes
    /// The policies of the shell.
    const POLICIES: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer"; // fixed: the documented key of the shell's policies
    /// The longest volume name, in UTF-16 units, with its NUL.
    const VOLUME_UNITS: usize = 50; // fixed: the size the Windows documentation gives for `\\?\Volume{guid}\`

    /// `FO_DELETE` of `SHFileOperationW`.
    const FO_DELETE: u32 = 3; // fixed: the Windows API value
    /// `FOF_SILENT | FOF_NOCONFIRMATION | FOF_ALLOWUNDO | FOF_NOERRORUI`: no progress, no question,
    /// no error dialog, and the Recycle Bin instead of a delete for good.
    const FLAGS: u16 = 0x0004 | 0x0010 | 0x0040 | 0x0400; // fixed: the Windows API values

    /// `SHFILEOPSTRUCTW`: packed to one byte on 32-bit Windows (`shellapi.h` includes
    /// `pshpack1.h` there), natural alignment on 64-bit.
    #[cfg_attr(target_arch = "x86", repr(C, packed(1)))]
    #[cfg_attr(not(target_arch = "x86"), repr(C))]
    struct FileOp {
        window: *mut c_void,
        func: u32,
        from: *const u16,
        to: *const u16,
        flags: u16,
        aborted: i32,
        mappings: *mut c_void,
        title: *const u16,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetVolumePathNameW(path: *const u16, root: *mut u16, room: u32) -> i32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumeNameForVolumeMountPointW(root: *const u16, volume: *mut u16, room: u32) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHFileOperationW(op: *mut FileOp) -> i32;
    }

    /// What the drive that holds `path` says of its Recycle Bin; `None` when it cannot be asked
    /// (a drive letter that is another folder's name, for one).
    #[expect(
        unsafe_code,
        reason = "the kernel32 calls that name a drive in this FFI shell (ADR 0040)"
    )]
    pub(crate) fn bin_of(path: &Path) -> Option<Bin> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut root = [0u16; MAX_PATH_UNITS + 1];
        let units = u32::try_from(root.len()).ok()?;
        // SAFETY: `wide` is a NUL-terminated wide string alive for the call; `root` is writable for
        // the `units` given, its NUL included, and stays so. Tests:
        // this_machine_s_own_drive_has_a_bin, recycle_refuses_what_the_bin_would_not_keep.
        if unsafe { GetVolumePathNameW(wide.as_ptr(), root.as_mut_ptr(), units) } == 0 {
            return None;
        }
        // SAFETY: `root` was filled with a NUL-terminated root by the call above, which fails when
        // it does not fit; the function only reads it. Test: this_machine_s_own_drive_has_a_bin.
        let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
        let mut volume = [0u16; VOLUME_UNITS];
        let units = u32::try_from(volume.len()).ok()?;
        // SAFETY: `root` is the NUL-terminated root, with its closing separator, that
        // GetVolumePathNameW wrote; `volume` is writable for the `units` given, its NUL
        // included. Test: this_machine_s_own_drive_has_a_bin.
        let named =
            unsafe { GetVolumeNameForVolumeMountPointW(root.as_ptr(), volume.as_mut_ptr(), units) };
        if named == 0 {
            return None;
        }
        let volume = text(&volume);
        // `\\?\Volume{guid}\`: the shell keeps the bin's properties under the `{guid}`.
        let id = &volume[volume.find('{')?..=volume.find('}')?];
        let key = format!("{BINS}\\{id}");
        let capacity = UserKey::under(&key)
            .ok()
            .and_then(|key| value(&key, "MaxCapacity").ok()?)
            .and_then(|value| match value {
                RegValue::Number(megabytes) => Some(u64::from(megabytes) << 20),
                RegValue::Text(_) => None,
            });
        Some(Bin {
            root: PathBuf::from(text(&root)),
            kind,
            off: turned_on(&key, "NukeOnDelete") || turned_on(POLICIES, "NoRecycleFiles"),
            capacity,
        })
    }

    /// The text of a NUL-terminated buffer.
    fn text(units: &[u16]) -> String {
        let end = units.iter().position(|&unit| unit == 0);
        String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
    }

    #[expect(
        unsafe_code,
        reason = "the one shell32 call of the Recycle Bin in this FFI shell (ADR 0040)"
    )]
    pub(crate) fn delete(from: &[u16]) -> Result<(), RecycleError> {
        let mut op = FileOp {
            window: std::ptr::null_mut(),
            func: FO_DELETE,
            from: from.as_ptr(),
            to: std::ptr::null(),
            flags: FLAGS,
            aborted: 0,
            mappings: std::ptr::null_mut(),
            title: std::ptr::null(),
        };
        // SAFETY: `op` is a live SHFILEOPSTRUCTW with the layout of `shellapi.h` for this target;
        // `from` outlives the call and is the double-NUL-terminated list the API reads, built from
        // checked, existing, absolute paths with no NUL inside; `to`, the window, the name
        // mappings and the title are null, which FO_DELETE allows; no dialog can show
        // (FOF_SILENT, FOF_NOCONFIRMATION, FOF_NOERRORUI). The call writes only `aborted`. Tests:
        // files_moved_to_the_recycle_bin_leave_their_folder, a_listed_path_twice_moves_once.
        let code = unsafe { SHFileOperationW(&raw mut op) };
        if code != 0 {
            return Err(RecycleError::Shell(code));
        }
        let aborted = op.aborted;
        if aborted != 0 {
            return Err(RecycleError::Aborted);
        }
        Ok(())
    }
}
