//! The process application id (`AppUserModelID`, AUMID) that Windows groups and pins taskbar
//! buttons by (beta-installer design section 2.4, WID-1).
//!
//! An unpackaged program that sets an explicit id must set it before it shows a window; every
//! window of the process then groups under that id. [`set_app_id`] validates the id first (the
//! invalid-argument surface of ADR 0040 decision 3: empty, longer than [`MAX_APP_ID`], or holding
//! a space or a control character), so the operating system only ever sees a well-formed,
//! NUL-terminated string. [`app_id`] reads the id back.
//!
//! Each window also carries what the taskbar's right-click menu shows and starts (WID-3,
//! section 10.1): [`set_window_relaunch`] writes the window's id, the relaunch command (the
//! running executable and its arguments), the display name and the icon (the executable's first
//! icon, only when it holds one: a development build holds none, and the taskbar then keeps the
//! window's own icon) on the window's property store, so a development build with no version
//! resource and no shortcut is named as an installed one. [`window_relaunch`] reads them back and
//! [`clear_window_relaunch`] removes them.

/// The longest id Windows takes, in UTF-16 units: the documented 128 counts the closing NUL
/// (measured 2026-12-06, Windows 11 build 26100: 128 units is refused with `E_INVALIDARG`).
pub const MAX_APP_ID: usize = 127; // fixed: the documented limit of an AppUserModelID, less its NUL

/// The longest relaunch command, name or icon, in UTF-16 units: the longest command line Windows
/// starts (`CreateProcessW`, 32767 units with its NUL).
pub const MAX_RELAUNCH: usize = 32_766; // fixed: the command-line limit of CreateProcessW, less its NUL

/// Why an id or a window's relaunch values were not set or read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppIdError {
    /// The id or the name is empty.
    Empty,
    /// The id is longer than [`MAX_APP_ID`], or a relaunch value longer than [`MAX_RELAUNCH`],
    /// UTF-16 units (its length).
    TooLong(usize),
    /// The id holds a space or a control character.
    Blank,
    /// A name or an argument holds a NUL, where Windows would cut it.
    Nul,
    /// The window handle is zero or names no window (closed).
    NoWindow,
    /// The running executable's path is unknown or not Unicode.
    NoExecutable,
    /// The operating system refused (its `HRESULT`).
    Os(i32),
    /// Not Windows: there is no process id to set.
    Unsupported,
}

/// What a window's property store holds for the taskbar menu; `None` for a value not set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowRelaunch {
    /// The window's `AppUserModelID`.
    pub app_id: Option<String>,
    /// The command the menu's entry starts.
    pub command: Option<String>,
    /// The entry's name.
    pub name: Option<String>,
    /// The entry's icon, `<file>,<index>`.
    pub icon: Option<String>,
}

/// The command line that starts `exe` with `args`, quoted so `CommandLineToArgvW` gives back
/// the same words: the executable always quoted, a word quoted when it is empty or holds a space,
/// a tab or a quote, with the backslashes before a quote doubled.
#[must_use]
pub fn command_line(exe: &str, args: &[String]) -> String {
    let mut line = format!("\"{exe}\"");
    for arg in args {
        line.push(' ');
        if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
            line.push_str(arg);
            continue;
        }
        line.push('"');
        let mut slashes = 0;
        for c in arg.chars() {
            if c == '\\' {
                slashes += 1;
                continue;
            }
            let doubled = if c == '"' { 2 * slashes + 1 } else { slashes };
            line.extend(std::iter::repeat_n('\\', doubled));
            slashes = 0;
            line.push(c);
        }
        line.extend(std::iter::repeat_n('\\', 2 * slashes));
        line.push('"');
    }
    line
}

/// The relaunch icon of `exe` holding `icons` icons: its first icon, or `None` when it holds
/// none. The taskbar draws a window that has its own id with this icon instead of the window's
/// own, so naming an icon a development build does not hold showed the system's blank one
/// (owner bug 2026-12-11); with none named, the window's own icon (LOGO-3) shows.
pub(crate) fn relaunch_icon(exe: &str, icons: u32) -> Option<String> {
    (icons > 0).then(|| format!("{exe},0"))
}

/// How many icons the file at `path` holds; 0 for a file that is missing or holds none.
pub(crate) fn executable_icons(path: &std::path::Path) -> u32 {
    #[cfg(windows)]
    return windows::icons(path);
    #[cfg(not(windows))]
    {
        let _ = path;
        0
    }
}

/// A relaunch value as the wide, NUL-terminated string Windows takes, or what is wrong with it.
fn relaunch_text(text: &str) -> Result<Vec<u16>, AppIdError> {
    if text.is_empty() {
        return Err(AppIdError::Empty);
    }
    if text.contains('\0') {
        return Err(AppIdError::Nul);
    }
    let mut units: Vec<u16> = text.encode_utf16().collect();
    if units.len() > MAX_RELAUNCH {
        return Err(AppIdError::TooLong(units.len()));
    }
    units.push(0);
    Ok(units)
}

/// Sets on `window` (its `HWND`) the id `app_id`, the menu entry's `name`, its command (this
/// executable with `args`) and its icon (this executable's first icon; none
/// when the executable holds no icon). Call it before the window is shown; a second call
/// replaces every value.
///
/// # Errors
/// What is wrong with a value, a window that does not exist, or the operating system's refusal.
pub fn set_window_relaunch(
    window: isize,
    app_id: &str,
    name: &str,
    args: &[String],
) -> Result<(), AppIdError> {
    let id = wide(app_id)?;
    let name = relaunch_text(name)?;
    if args.iter().any(|a| a.contains('\0')) {
        return Err(AppIdError::Nul);
    }
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(str::to_owned))
        .ok_or(AppIdError::NoExecutable)?;
    let command = relaunch_text(&command_line(&exe, args))?;
    let icons = executable_icons(std::path::Path::new(&exe));
    let icon = relaunch_icon(&exe, icons)
        .map(|icon| relaunch_text(&icon))
        .transpose()?;
    if window == 0 {
        return Err(AppIdError::NoWindow);
    }
    #[cfg(windows)]
    return windows::write(
        window,
        [
            Some(&command[..]),
            icon.as_deref(),
            Some(&name[..]),
            Some(&id[..]),
        ],
    );
    #[cfg(not(windows))]
    {
        let _ = (id, name, command, icon);
        Err(AppIdError::Unsupported)
    }
}

/// What `window`'s property store holds for the taskbar menu.
///
/// # Errors
/// A window that does not exist, or the operating system's refusal.
pub fn window_relaunch(window: isize) -> Result<WindowRelaunch, AppIdError> {
    if window == 0 {
        return Err(AppIdError::NoWindow);
    }
    #[cfg(windows)]
    return windows::read(window);
    #[cfg(not(windows))]
    Err(AppIdError::Unsupported)
}

/// Removes the values [`set_window_relaunch`] wrote on `window`.
///
/// # Errors
/// A window that does not exist, or the operating system's refusal.
pub fn clear_window_relaunch(window: isize) -> Result<(), AppIdError> {
    if window == 0 {
        return Err(AppIdError::NoWindow);
    }
    #[cfg(windows)]
    return windows::write(window, [None; 4]);
    #[cfg(not(windows))]
    Err(AppIdError::Unsupported)
}

/// The id as the wide, NUL-terminated string Windows takes, or what is wrong with it.
fn wide(id: &str) -> Result<Vec<u16>, AppIdError> {
    if id.is_empty() {
        return Err(AppIdError::Empty);
    }
    if id.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppIdError::Blank);
    }
    let mut units: Vec<u16> = id.encode_utf16().collect();
    if units.len() > MAX_APP_ID {
        return Err(AppIdError::TooLong(units.len()));
    }
    units.push(0);
    Ok(units)
}

/// Sets the id of this process. Call it before the first window.
///
/// # Errors
/// What is wrong with `id`, or the operating system's refusal.
pub fn set_app_id(id: &str) -> Result<(), AppIdError> {
    let units = wide(id)?;
    #[cfg(windows)]
    return windows::set(&units);
    #[cfg(not(windows))]
    {
        let _ = units;
        Err(AppIdError::Unsupported)
    }
}

/// The id of this process, `None` when none was set.
///
/// # Errors
/// The operating system's refusal.
pub fn app_id() -> Result<Option<String>, AppIdError> {
    #[cfg(windows)]
    return windows::get();
    #[cfg(not(windows))]
    Err(AppIdError::Unsupported)
}

#[cfg(test)]
#[cfg(windows)]
pub(crate) use windows::key_ids;

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    use super::{AppIdError, MAX_APP_ID};

    /// The `HRESULT` of the getter in a process with no explicit id (`E_FAIL`).
    const NOT_SET: i32 = 0x8000_4005_u32.cast_signed(); // fixed: E_FAIL of the Windows API

    #[link(name = "shell32")]
    extern "system" {
        fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32;
        fn GetCurrentProcessExplicitAppUserModelID(id: *mut *mut u16) -> i32;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoTaskMemFree(memory: *mut c_void);
    }

    #[link(name = "shell32")]
    extern "system" {
        fn ExtractIconExW(
            file: *const u16,
            index: i32,
            large: *mut isize,
            small: *mut isize,
            count: u32,
        ) -> u32;
    }

    /// How many icons the file at `path` holds (`ExtractIconExW` with index -1 and no output
    /// arrays counts them and extracts none); 0 for a path with a NUL, a missing file or a
    /// failure.
    #[expect(unsafe_code, reason = "the shell32 call of this FFI shell (ADR 0040)")]
    pub(super) fn icons(path: &std::path::Path) -> u32 {
        use std::os::windows::ffi::OsStrExt;
        let mut file: Vec<u16> = path.as_os_str().encode_wide().collect();
        if file.contains(&0) {
            return 0;
        }
        file.push(0);
        // SAFETY: `file` is a NUL-terminated UTF-16 path alive for the call; with index -1 and
        // both icon arrays null the function only counts the icons and writes nothing. Tests:
        // executable_icons_counts_the_icons_of_a_file,
        // relaunch_icon_is_left_to_the_window_when_the_executable_has_none.
        let count = unsafe {
            ExtractIconExW(
                file.as_ptr(),
                -1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        // A failure is documented as 0 and seen as u32::MAX on some systems.
        if count == u32::MAX {
            0
        } else {
            count
        }
    }

    #[expect(unsafe_code, reason = "the shell32 call of this FFI shell (ADR 0040)")]
    pub(super) fn set(units: &[u16]) -> Result<(), AppIdError> {
        // SAFETY: `units` is a NUL-terminated UTF-16 string of at most MAX_APP_ID units plus the
        // NUL, built and checked by `wide`, alive for the whole call; the function copies it and
        // keeps no pointer. Tests: process_reads_back_its_app_id,
        // app_id_rejects_an_empty_or_long_id.
        let hr = unsafe { SetCurrentProcessExplicitAppUserModelID(units.as_ptr()) };
        if hr < 0 {
            return Err(AppIdError::Os(hr));
        }
        Ok(())
    }

    #[expect(
        unsafe_code,
        reason = "the shell32 and ole32 calls of this FFI shell (ADR 0040)"
    )]
    pub(super) fn get() -> Result<Option<String>, AppIdError> {
        let mut out: *mut u16 = std::ptr::null_mut();
        // SAFETY: the function writes one pointer into `out`, a valid local; on success it is a
        // NUL-terminated string the caller owns and frees with CoTaskMemFree. Test:
        // process_reads_back_its_app_id.
        let hr = unsafe { GetCurrentProcessExplicitAppUserModelID(&raw mut out) };
        if hr == NOT_SET {
            return Ok(None);
        }
        if hr < 0 {
            return Err(AppIdError::Os(hr));
        }
        if out.is_null() {
            return Ok(None);
        }
        let mut units = Vec::new();
        // The read stops at the string's NUL, and never past a bound well above the longest id
        // the system takes.
        for i in 0..=4 * MAX_APP_ID {
            // SAFETY: `out` points to a NUL-terminated string from the system, and `i` never
            // passes its NUL, where the loop stops. Test: process_reads_back_its_app_id (the
            // longest id reads back whole).
            let unit = unsafe { *out.add(i) };
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        // SAFETY: `out` was allocated by the system for this caller (documented: free it with
        // CoTaskMemFree), is freed once, and is not read after. Test:
        // process_reads_back_its_app_id.
        unsafe { CoTaskMemFree(out.cast()) };
        Ok(Some(String::from_utf16_lossy(&units)))
    }

    /// A GUID as Windows lays it out.
    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    /// A `PROPERTYKEY`: a property set and a property id in it.
    #[repr(C)]
    struct PropertyKey {
        set: Guid,
        id: u32,
    }

    /// A `PROPVARIANT` holding a string or nothing: the type, three reserved words, then the
    /// value; `rest` pads it to the system's size (24 bytes on 64-bit, 16 on 32-bit).
    #[repr(C)]
    struct PropVariant {
        kind: u16,
        reserved: [u16; 3],
        text: *mut u16,
        rest: usize,
    }

    /// `VT_EMPTY` and `VT_LPWSTR` of the Windows API.
    const VT_EMPTY: u16 = 0; // fixed: VARENUM of the Windows API
    const VT_LPWSTR: u16 = 31; // fixed: VARENUM of the Windows API

    /// `IID_IPropertyStore`, {886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99}.
    const IID_PROPERTY_STORE: Guid = Guid {
        data1: 0x886D_8EEB,
        data2: 0x8CF2,
        data3: 0x4446,
        data4: [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99],
    }; // fixed: the interface id of the Windows API

    /// The `System.AppUserModel` property set, {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}, with the
    /// ids of its relaunch command (2), relaunch icon (3), relaunch name (4) and id (5), in the
    /// order [`write`] takes the values: the id last, so the taskbar reads the others with it.
    const KEYS: [PropertyKey; 4] = {
        const fn key(id: u32) -> PropertyKey {
            PropertyKey {
                set: Guid {
                    data1: 0x9F4C_2855,
                    data2: 0x9F79,
                    data3: 0x4B39,
                    data4: [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
                },
                id,
            }
        }
        [key(2), key(3), key(4), key(5)]
    }; // fixed: PKEY_AppUserModel_RelaunchCommand, _RelaunchIconResource, _RelaunchDisplayNameResource, _ID

    /// The property ids of [`KEYS`], in order, for the test that pins them to the documented
    /// ones (a write and a read with the same wrong key would still agree).
    #[cfg(test)]
    pub(crate) fn key_ids() -> [u32; 4] {
        KEYS.map(|k| k.id)
    }

    /// The first methods of `IPropertyStore` (after `IUnknown`); `usize` for the ones not called.
    #[repr(C)]
    struct StoreMethods {
        query_interface: usize,
        add_ref: usize,
        release: unsafe extern "system" fn(*mut Store) -> u32,
        get_count: usize,
        get_at: usize,
        get_value:
            unsafe extern "system" fn(*mut Store, *const PropertyKey, *mut PropVariant) -> i32,
        set_value:
            unsafe extern "system" fn(*mut Store, *const PropertyKey, *const PropVariant) -> i32,
        commit: unsafe extern "system" fn(*mut Store) -> i32,
    }

    /// An `IPropertyStore` object.
    #[repr(C)]
    struct Store {
        methods: *const StoreMethods,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHGetPropertyStoreForWindow(
            window: isize,
            iid: *const Guid,
            out: *mut *mut c_void,
        ) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn IsWindow(window: isize) -> i32;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn PropVariantClear(value: *mut PropVariant) -> i32;
    }

    /// A window's property store, released when dropped. It needs no COM start on the calling
    /// thread (measured 2026-12-11, Windows 11 build 26100: the tests pass on a thread that
    /// never started COM).
    struct WindowStore {
        ptr: *mut Store,
    }

    impl Drop for WindowStore {
        #[expect(unsafe_code, reason = "the COM call of this FFI shell (ADR 0040)")]
        fn drop(&mut self) {
            // SAFETY: the pointer is the live store `open` checked as non-null; Release is
            // called once for the one reference the system gave. Test:
            // window_relaunch_name_reads_back_atlas_studio.
            unsafe { ((*(*self.ptr).methods).release)(self.ptr) };
        }
    }

    /// Whether `window` names a window now.
    #[expect(unsafe_code, reason = "the user32 call of this FFI shell (ADR 0040)")]
    fn exists(window: isize) -> bool {
        // SAFETY: IsWindow takes any value and only answers whether it is a window handle.
        // Test: relaunch_calls_reject_a_closed_window.
        unsafe { IsWindow(window) != 0 }
    }

    /// The property store of `window`.
    #[expect(unsafe_code, reason = "the shell32 call of this FFI shell (ADR 0040)")]
    fn open(window: isize) -> Result<WindowStore, AppIdError> {
        if !exists(window) {
            return Err(AppIdError::NoWindow);
        }
        let mut out: *mut c_void = std::ptr::null_mut();
        let iid = IID_PROPERTY_STORE;
        // SAFETY: the interface id is a valid local for the call, and the function writes one
        // interface pointer into `out`, a valid local. Tests:
        // window_relaunch_name_reads_back_atlas_studio, relaunch_calls_reject_a_closed_window.
        let hr = unsafe { SHGetPropertyStoreForWindow(window, &raw const iid, &raw mut out) };
        if hr < 0 || out.is_null() {
            return Err(if exists(window) {
                AppIdError::Os(hr)
            } else {
                AppIdError::NoWindow
            });
        }
        Ok(WindowStore { ptr: out.cast() })
    }

    /// Writes the command, icon, name and id (each a NUL-terminated wide string, or `None` to
    /// remove it) on `window`'s property store and commits them.
    #[expect(unsafe_code, reason = "the COM calls of this FFI shell (ADR 0040)")]
    pub(super) fn write(window: isize, values: [Option<&[u16]>; 4]) -> Result<(), AppIdError> {
        let store = open(window)?;
        for (key, value) in KEYS.iter().zip(values) {
            let variant = PropVariant {
                kind: if value.is_some() { VT_LPWSTR } else { VT_EMPTY },
                reserved: [0; 3],
                // The store copies the string and never writes through this pointer.
                text: value.map_or(std::ptr::null_mut(), |v| v.as_ptr().cast_mut()),
                rest: 0,
            };
            // SAFETY: `store.ptr` is the live store `open` returned; the key and the value are
            // valid locals for the call, and a string value is NUL-terminated (built by
            // `wide` or `relaunch_text`) and alive for the call, which copies it. Tests:
            // window_relaunch_name_reads_back_atlas_studio,
            // relaunch_icon_is_left_to_the_window_when_the_executable_has_none.
            let hr =
                unsafe { ((*(*store.ptr).methods).set_value)(store.ptr, key, &raw const variant) };
            if hr < 0 {
                return Err(AppIdError::Os(hr));
            }
        }
        // SAFETY: as above, the live store. Test: window_relaunch_name_reads_back_atlas_studio.
        let hr = unsafe { ((*(*store.ptr).methods).commit)(store.ptr) };
        if hr < 0 {
            return Err(AppIdError::Os(hr));
        }
        Ok(())
    }

    /// Reads the command, icon, name and id from `window`'s property store.
    #[expect(
        unsafe_code,
        reason = "the COM and ole32 calls of this FFI shell (ADR 0040)"
    )]
    pub(super) fn read(window: isize) -> Result<super::WindowRelaunch, AppIdError> {
        let store = open(window)?;
        let mut texts: [Option<String>; 4] = Default::default();
        for (key, text) in KEYS.iter().zip(texts.iter_mut()) {
            let mut variant = PropVariant {
                kind: VT_EMPTY,
                reserved: [0; 3],
                text: std::ptr::null_mut(),
                rest: 0,
            };
            // SAFETY: `store.ptr` is the live store `open` returned; the key is a valid local and
            // `variant` a valid local of the system's size that the call fills. Test:
            // window_relaunch_name_reads_back_atlas_studio.
            let hr =
                unsafe { ((*(*store.ptr).methods).get_value)(store.ptr, key, &raw mut variant) };
            if hr < 0 {
                return Err(AppIdError::Os(hr));
            }
            if variant.kind == VT_LPWSTR && !variant.text.is_null() {
                let mut units = Vec::new();
                // The read stops at the string's NUL, and never past the longest value written.
                for i in 0..=super::MAX_RELAUNCH {
                    // SAFETY: a VT_LPWSTR value points to a NUL-terminated string the variant
                    // owns until it is cleared below, and `i` never passes its NUL, where the
                    // loop stops. Test: window_relaunch_name_reads_back_atlas_studio.
                    let unit = unsafe { *variant.text.add(i) };
                    if unit == 0 {
                        break;
                    }
                    units.push(unit);
                }
                *text = Some(String::from_utf16_lossy(&units));
            }
            // SAFETY: `variant` was filled by GetValue and is cleared once (documented: the
            // caller frees it with PropVariantClear); it is not read after. Test:
            // window_relaunch_name_reads_back_atlas_studio.
            unsafe { PropVariantClear(&raw mut variant) };
        }
        let [command, icon, name, app_id] = texts;
        Ok(super::WindowRelaunch {
            app_id,
            command,
            name,
            icon,
        })
    }
}
