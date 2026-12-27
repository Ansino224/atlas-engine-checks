//! Opening the library of a module with the calls of the operating system.
//!
//! A library stays open as long as the program runs: closing one whose code something still
//! holds ends the program, and an exported game opens each once (languages-for-game-logic
//! decision 6). So each file is opened, and its entry called, only once. While it is open Windows
//! lets nobody write over the file, and a library built again at the same path would give the
//! module that is there: who loads a new build gives it a file name of its own.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use atlas_core::{err, Result};

use crate::errors::{NOT_A_MODULE, NOT_OPENED};
use crate::floats::module_runs;
use crate::module::{AtlasModuleEntry, NativeModule};
use crate::table::copy;

/// The function a module exports.
pub const ENTRY: &str = "atlas_native_module_entry"; // fixed: part of the interface

/// What the entry of each library that is open gave, its module or its refusal, by the file of
/// the library, as the operating system keeps its own list of them.
// fixed: a second call of the entry of a library would write what its functions read on other
// threads, so who opens it again gets the module that is there
static OPEN: Mutex<BTreeMap<PathBuf, Result<Arc<NativeModule>>>> = Mutex::new(BTreeMap::new());

/// Opens the module in the library `path`, or gives it again when it is open: a file that changed
/// since is not read, so a new build needs a new file name. The code of a project is trusted: it
/// runs with the rights of the program.
///
/// # Errors
/// `ATL-CAPI-0012` for a file that is no library of this machine, `ATL-CAPI-0013` for one without
/// the entry of a module, and the refusals of [`NativeModule::from_entry`], which are the same when it is
/// opened again.
pub fn open(path: &Path) -> Result<Arc<NativeModule>> {
    let library = path.display().to_string();
    let refused = |reason: String| err!(NOT_OPENED, library = library, reason = reason);
    // Whole, so that nothing with the same name in another folder is opened in its place.
    let whole = path.canonicalize().map_err(|e| refused(e.to_string()))?;
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = open.get(&whole) {
        return known.as_ref().map(Arc::clone).map_err(copy);
    }
    // The code a library runs as it loads may change how the thread computes too.
    let entry = module_runs(|| system::entry(&whole)).map_err(refused)?;
    let entry = entry.ok_or_else(|| err!(NOT_A_MODULE, library = library, entry = ENTRY))?;
    let module = from_symbol(&library, entry).map(Arc::new);
    let given = module.as_ref().map(Arc::clone).map_err(copy);
    open.insert(whole, module);
    given
}

#[expect(
    unsafe_code,
    reason = "a function of a library is an address (ADR 0040)"
)]
fn from_symbol(library: &str, entry: std::ptr::NonNull<c_void>) -> Result<NativeModule> {
    // SAFETY: the address is what the system gives for the name of the entry in an open library
    // that is never closed; a library that exports the name follows atlas.h, whose type this is.
    // Test `a_library_is_opened_once_and_runs`.
    unsafe {
        let entry = std::mem::transmute::<*mut c_void, AtlasModuleEntry>(entry.as_ptr());
        NativeModule::from_entry(library, entry)
    }
}

#[cfg(windows)]
mod system {
    use std::ffi::{c_void, CString};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::NonNull;

    /// The folder of the library is where what it needs is looked for first.
    const ALTERED_SEARCH_PATH: u32 = 8; // fixed: LOAD_WITH_ALTERED_SEARCH_PATH

    #[link(name = "kernel32")]
    #[expect(unsafe_code, reason = "calls of the operating system (ADR 0040)")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(library: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
    }

    /// The longest path the system takes without `\\?\`, with the zero at its end.
    const PLAIN_PATH: usize = 260; // fixed: MAX_PATH

    /// `path` without the `\\?\` that `canonicalize` puts in front, which the loader does not
    /// take for a path whose folder it has to search. A long path needs it, and so does a name
    /// that is no text, which cannot be cut here: they keep it.
    pub(super) fn plain(path: &Path) -> &Path {
        let short = path.to_str().and_then(|whole| whole.strip_prefix(r"\\?\"));
        short
            .filter(|plain| !plain.starts_with(r"UNC\"))
            .filter(|plain| plain.encode_utf16().count() < PLAIN_PATH)
            .map_or(path, Path::new)
    }

    /// The address of the entry in the library `path`; `None` when it has none.
    #[expect(unsafe_code, reason = "calls of the operating system (ADR 0040)")]
    pub(super) fn entry(path: &Path) -> Result<Option<NonNull<c_void>>, String> {
        let path = plain(path);
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a text of 16-bit units with its zero, which stays while the call runs; the file
        // has to be null. Test `a_file_that_is_no_library_is_refused`.
        let library =
            unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), ALTERED_SEARCH_PATH) };
        if library.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let name = CString::new(super::ENTRY).map_err(|e| e.to_string())?;
        // SAFETY: the library is open and the name ends with a zero. Test
        // `a_library_without_the_entry_is_refused`.
        Ok(NonNull::new(unsafe {
            GetProcAddress(library, name.as_ptr())
        }))
    }
}

#[cfg(unix)]
mod system {
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::NonNull;

    /// Every symbol is found when the library opens, so a missing one is a refusal and not the
    /// end of the program later.
    const NOW: c_int = 2; // fixed: RTLD_NOW

    #[cfg_attr(target_os = "linux", link(name = "dl"))]
    #[expect(unsafe_code, reason = "calls of the operating system (ADR 0040)")]
    unsafe extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
        fn dlerror() -> *const c_char;
    }

    /// The address of the entry in the library `path`; `None` when it has none.
    #[expect(unsafe_code, reason = "calls of the operating system (ADR 0040)")]
    pub(super) fn entry(path: &Path) -> Result<Option<NonNull<c_void>>, String> {
        let name = CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        // SAFETY: the name ends with a zero and stays while the call runs. Test
        // `a_file_that_is_no_library_is_refused`.
        let library = unsafe { dlopen(name.as_ptr(), NOW) };
        if library.is_null() {
            // SAFETY: it answers null or a text with its zero that is good until the next of
            // these calls on this thread. Test `a_file_that_is_no_library_is_refused`.
            let words = unsafe {
                let words = dlerror();
                (!words.is_null()).then(|| CStr::from_ptr(words))
            };
            return Err(words.map_or_else(String::new, |w| w.to_string_lossy().into_owned()));
        }
        let name = CString::new(super::ENTRY).map_err(|e| e.to_string())?;
        // SAFETY: the library is open and the name ends with a zero. Test
        // `a_library_without_the_entry_is_refused`.
        Ok(NonNull::new(unsafe { dlsym(library, name.as_ptr()) }))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::path::Path;

    use super::system::plain;

    #[test]
    fn only_a_short_path_goes_to_the_loader_without_its_mark() {
        let path = |name: usize| format!(r"\\?\C:\{}", "a".repeat(name));
        assert_eq!(plain(Path::new(&path(4))), Path::new(r"C:\aaaa"));
        // 259 units and the zero.
        assert_eq!(plain(Path::new(&path(256))).as_os_str().len(), 259);
        for kept in [
            path(257),
            r"\\?\UNC\there\a.dll".to_owned(),
            r"C:\a.dll".to_owned(),
        ] {
            assert_eq!(plain(Path::new(&kept)), Path::new(&kept));
        }
    }
}
