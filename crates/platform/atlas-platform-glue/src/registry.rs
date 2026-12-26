//! Values under `HKEY_CURRENT_USER` (beta-installer design section 5, INS-3): the uninstall key
//! of Settings > Apps and the other per-user registrations of the installer.
//!
//! Only the current user's hive is reachable: a [`UserKey`] is a path under `HKCU`, and
//! [`UserKey::parse`] refuses every other hive (`HKLM`, `HKU`, `HKCR`) and a path with no hive, so
//! no function here can name a machine key. A key has at least two parts (`Software\<name>`), so
//! neither the hive nor a key straight under it is ever a target. Every argument is checked in
//! safe code before the call (ADR 0040 decision 3): key parts, value names and text values.
//!
//! One machine-wide place is read, never written: [`machine_class`], which program every account
//! opens an extension with, so the installer does not take `.atl` from it (INS-10).
//! [`associations_changed`] tells the shell to draw the icons of files again.

/// The longest key name part Windows takes, in characters.
pub const MAX_KEY_PART: usize = 255; // fixed: the documented limit of a registry key name
/// The longest value name Windows takes, in UTF-16 units.
pub const MAX_VALUE_NAME: usize = 16_383; // fixed: the documented limit of a registry value name
/// The longest text value written or read, in UTF-16 units: far above the longest path or
/// command line the installer records.
pub const MAX_TEXT: usize = 32_767; // fixed: the longest Windows path, a bound for every text value

/// Why a registry call was refused or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistryError {
    /// The location is not a key under `HKCU\` (or `HKEY_CURRENT_USER\`).
    NotCurrentUser,
    /// A key part is empty, `.`, `..`, longer than [`MAX_KEY_PART`] or holds a control
    /// character, or the key has fewer than two parts.
    BadKey,
    /// The value name is longer than [`MAX_VALUE_NAME`] or holds a control character.
    BadName,
    /// The text value holds a NUL or is longer than [`MAX_TEXT`].
    BadText,
    /// The value exists with a type other than text or a 32-bit number (the type's code).
    OtherType(u32),
    /// The operating system refused (its error code).
    Os(i32),
    /// Not Windows: there is no registry.
    Unsupported,
}

/// A value the installer writes: text (`REG_SZ`) or a 32-bit number (`REG_DWORD`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegValue {
    /// Text.
    Text(String),
    /// A 32-bit number.
    Number(u32),
}

/// A key under `HKEY_CURRENT_USER`, checked once.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UserKey {
    path: String,
}

/// The hive prefixes a location may start with, compared ignoring letter case.
const HIVES: [&str; 2] = ["HKCU\\", "HKEY_CURRENT_USER\\"]; // fixed: the two names of the current user's hive

impl UserKey {
    /// The key at `location`, written `HKCU\<path>` or `HKEY_CURRENT_USER\<path>`.
    ///
    /// # Errors
    /// [`RegistryError::NotCurrentUser`] for any other hive or none; [`RegistryError::BadKey`]
    /// for a bad path.
    pub fn parse(location: &str) -> Result<Self, RegistryError> {
        let rest = HIVES
            .iter()
            .find_map(|hive| {
                let head = location.get(..hive.len())?;
                head.eq_ignore_ascii_case(hive)
                    .then(|| &location[hive.len()..])
            })
            .ok_or(RegistryError::NotCurrentUser)?;
        Self::under(rest)
    }

    /// The key at `path` under `HKCU` (no hive in `path`).
    ///
    /// # Errors
    /// [`RegistryError::BadKey`] for a bad path or one of fewer than two parts.
    pub fn under(path: &str) -> Result<Self, RegistryError> {
        let parts: Vec<&str> = path.split('\\').collect();
        if parts.len() < 2 || !parts.iter().all(|part| part_ok(part)) {
            return Err(RegistryError::BadKey);
        }
        Ok(Self {
            path: path.to_owned(),
        })
    }

    /// The subkey `name` of this key.
    ///
    /// # Errors
    /// [`RegistryError::BadKey`] when `name` is not one plain key part.
    pub fn child(&self, name: &str) -> Result<Self, RegistryError> {
        if !part_ok(name) {
            return Err(RegistryError::BadKey);
        }
        Ok(Self {
            path: format!("{}\\{name}", self.path),
        })
    }

    /// The path under `HKCU`, without the hive.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The location as the install manifest writes it: `HKCU\<path>`.
    #[must_use]
    pub fn location(&self) -> String {
        format!("HKCU\\{}", self.path)
    }
}

/// Whether `part` is one plain key name.
fn part_ok(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.contains('\\')
        && part.chars().count() <= MAX_KEY_PART
        && !part.chars().any(char::is_control)
}

/// `text` as a wide string with its closing NUL.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The value name as a wide string, or why it is refused.
fn wide_name(name: &str) -> Result<Vec<u16>, RegistryError> {
    let units = wide(name);
    if units.len() - 1 > MAX_VALUE_NAME || name.chars().any(char::is_control) {
        return Err(RegistryError::BadName);
    }
    Ok(units)
}

/// The bytes Windows stores for `value`, with its type code.
fn value_bytes(value: &RegValue) -> Result<(u32, Vec<u8>), RegistryError> {
    match value {
        RegValue::Text(text) => {
            let units = wide(text);
            if units.len() - 1 > MAX_TEXT || text.contains('\0') {
                return Err(RegistryError::BadText);
            }
            Ok((REG_SZ, units.iter().flat_map(|u| u.to_le_bytes()).collect()))
        }
        RegValue::Number(number) => Ok((REG_DWORD, number.to_le_bytes().to_vec())),
    }
}

/// The value read back from its type code and bytes.
fn read_value(kind: u32, bytes: &[u8]) -> Result<RegValue, RegistryError> {
    match kind {
        REG_SZ | REG_EXPAND_SZ => {
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .take_while(|&unit| unit != 0)
                .collect();
            Ok(RegValue::Text(String::from_utf16_lossy(&units)))
        }
        REG_DWORD => match <[u8; 4]>::try_from(bytes) {
            Ok(four) => Ok(RegValue::Number(u32::from_le_bytes(four))),
            Err(_) => Err(RegistryError::OtherType(kind)),
        },
        other => Err(RegistryError::OtherType(other)),
    }
}

/// `REG_SZ`: text with its NUL.
const REG_SZ: u32 = 1; // fixed: the Windows value type code
/// `REG_EXPAND_SZ`: text with environment references, read as it is.
const REG_EXPAND_SZ: u32 = 2; // fixed: the Windows value type code
/// `REG_DWORD`: a little-endian 32-bit number.
const REG_DWORD: u32 = 4; // fixed: the Windows value type code

/// Sets the value `name` of `key` (empty for the key's default value), creating the key and the
/// keys above it when needed.
///
/// # Errors
/// A bad name or text, or the operating system's refusal.
pub fn set_value(key: &UserKey, name: &str, value: &RegValue) -> Result<(), RegistryError> {
    let name = wide_name(name)?;
    let (kind, bytes) = value_bytes(value)?;
    os::set(key, &name, kind, &bytes)
}

/// The value `name` of `key`; `None` when the key or the value does not exist.
///
/// # Errors
/// A bad name, a value of another type, or the operating system's refusal.
pub fn value(key: &UserKey, name: &str) -> Result<Option<RegValue>, RegistryError> {
    let name = wide_name(name)?;
    match os::get(key, &name)? {
        Some((kind, bytes)) => read_value(kind, &bytes).map(Some),
        None => Ok(None),
    }
}

/// The names of the values of `key`, sorted; `None` when the key does not exist.
///
/// # Errors
/// The operating system's refusal.
pub fn value_names(key: &UserKey) -> Result<Option<Vec<String>>, RegistryError> {
    let mut names = os::names(key)?;
    if let Some(names) = &mut names {
        names.sort();
    }
    Ok(names)
}

/// Removes the value `name` of `key`; `false` when it was not there.
///
/// # Errors
/// A bad name, or the operating system's refusal.
pub fn delete_value(key: &UserKey, name: &str) -> Result<bool, RegistryError> {
    let name = wide_name(name)?;
    os::delete_value(key, &name)
}

/// Removes `key` with its values and subkeys; `false` when it was not there.
///
/// # Errors
/// The operating system's refusal.
pub fn delete_tree(key: &UserKey) -> Result<bool, RegistryError> {
    os::delete_tree(key)
}

/// Removes `key` when it holds no value and no subkey; `false` when it holds one or is not there.
///
/// # Errors
/// The operating system's refusal.
pub fn delete_empty_key(key: &UserKey) -> Result<bool, RegistryError> {
    os::delete_empty_key(key)
}

/// The class (`ProgID`) that opens files ending in `extension` (with its dot) for every account
/// of the machine: the default value of `HKLM\Software\Classes\<extension>`, read only; `None`
/// when no program registered one.
///
/// # Errors
/// [`RegistryError::BadKey`] when `extension` is not one key part that starts with a dot, a value
/// of another type, or the operating system's refusal.
pub fn machine_class(extension: &str) -> Result<Option<String>, RegistryError> {
    if !extension.starts_with('.') || !part_ok(extension) {
        return Err(RegistryError::BadKey);
    }
    let found = os::machine_value(&format!("Software\\Classes\\{extension}"), "")?;
    match found.map(|(kind, bytes)| read_value(kind, &bytes)) {
        Some(Ok(RegValue::Text(class))) => Ok(Some(class)),
        Some(Ok(RegValue::Number(_))) => Err(RegistryError::OtherType(REG_DWORD)),
        Some(Err(error)) => Err(error),
        None => Ok(None),
    }
}

/// Whether the number `name` of the key `path` is set (there and not 0) for this user or for the
/// whole machine, read only. A value that cannot be read counts as set: the caller asks whether a
/// safety is turned off.
#[cfg(windows)]
pub(crate) fn turned_on(path: &str, name: &str) -> bool {
    let on = |found: Result<Option<(u32, Vec<u8>)>, RegistryError>| match found {
        Ok(Some((kind, bytes))) => read_value(kind, &bytes) != Ok(RegValue::Number(0)),
        Ok(None) => false,
        Err(_) => true,
    };
    on(os::machine_value(path, name))
        || UserKey::under(path).map_or(true, |key| on(os::get(&key, &wide(name))))
}

/// Tells the shell that a file association changed, so Explorer reads the classes again and draws
/// the icons of the files. Nothing is written. Nothing happens where there is no such shell.
pub fn associations_changed() {
    os::associations_changed();
}

#[cfg(not(windows))]
mod os {
    use super::{RegistryError, UserKey};

    pub(super) fn delete_empty_key(_: &UserKey) -> Result<bool, RegistryError> {
        Err(RegistryError::Unsupported)
    }

    pub(super) fn machine_value(_: &str, _: &str) -> Result<Option<(u32, Vec<u8>)>, RegistryError> {
        Err(RegistryError::Unsupported)
    }

    pub(super) fn associations_changed() {}

    pub(super) fn set(_: &UserKey, _: &[u16], _: u32, _: &[u8]) -> Result<(), RegistryError> {
        Err(RegistryError::Unsupported)
    }

    pub(super) fn get(_: &UserKey, _: &[u16]) -> Result<Option<(u32, Vec<u8>)>, RegistryError> {
        Err(RegistryError::Unsupported)
    }

    pub(super) fn names(_: &UserKey) -> Result<Option<Vec<String>>, RegistryError> {
        Err(RegistryError::Unsupported)
    }

    pub(super) fn delete_value(_: &UserKey, _: &[u16]) -> Result<bool, RegistryError> {
        Err(RegistryError::Unsupported)
    }

    pub(super) fn delete_tree(_: &UserKey) -> Result<bool, RegistryError> {
        Err(RegistryError::Unsupported)
    }
}

#[cfg(windows)]
mod os {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use super::{wide, RegistryError, UserKey, MAX_VALUE_NAME};

    /// A registry key handle (`HKEY`), pointer-sized.
    type Hkey = isize;

    /// The predefined handle of the current user's hive, sign-extended as Windows defines it.
    const HKEY_CURRENT_USER: Hkey = 0x8000_0001_u32.cast_signed() as Hkey; // fixed: the Windows API value
    /// The predefined handle of the machine's hive, only ever opened to read.
    const HKEY_LOCAL_MACHINE: Hkey = 0x8000_0002_u32.cast_signed() as Hkey; // fixed: the Windows API value
    /// The shell event: a file association changed.
    const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000; // fixed: the Windows API value
    /// The items of the event are item ID lists (none is given).
    const SHCNF_IDLIST: u32 = 0; // fixed: the Windows API value
    /// Access to read values.
    const KEY_QUERY_VALUE: u32 = 0x0001; // fixed: the Windows API value
    /// Access to write and remove values.
    const KEY_SET_VALUE: u32 = 0x0002; // fixed: the Windows API value
    /// The key or value does not exist.
    const ERROR_FILE_NOT_FOUND: i32 = 2; // fixed: the Windows API value
    /// The value grew between the size query and the read.
    const ERROR_MORE_DATA: i32 = 234; // fixed: the Windows API value
    /// The enumeration is over.
    const ERROR_NO_MORE_ITEMS: i32 = 259; // fixed: the Windows API value
    /// Reads of a value that keeps growing before the call gives up.
    const READ_TRIES: usize = 4; // fixed: a bound for a value another program rewrites while it is read

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            key: Hkey,
            sub_key: *const u16,
            reserved: u32,
            class: *const u16,
            options: u32,
            access: u32,
            security: *const c_void,
            result: *mut Hkey,
            disposition: *mut u32,
        ) -> i32;
        fn RegOpenKeyExW(
            key: Hkey,
            sub_key: *const u16,
            options: u32,
            access: u32,
            result: *mut Hkey,
        ) -> i32;
        fn RegCloseKey(key: Hkey) -> i32;
        fn RegSetValueExW(
            key: Hkey,
            name: *const u16,
            reserved: u32,
            kind: u32,
            data: *const u8,
            size: u32,
        ) -> i32;
        fn RegQueryValueExW(
            key: Hkey,
            name: *const u16,
            reserved: *mut u32,
            kind: *mut u32,
            data: *mut u8,
            size: *mut u32,
        ) -> i32;
        fn RegEnumValueW(
            key: Hkey,
            index: u32,
            name: *mut u16,
            name_len: *mut u32,
            reserved: *mut u32,
            kind: *mut u32,
            data: *mut u8,
            size: *mut u32,
        ) -> i32;
        fn RegDeleteValueW(key: Hkey, name: *const u16) -> i32;
        fn RegDeleteTreeW(key: Hkey, sub_key: *const u16) -> i32;
        fn RegDeleteKeyW(key: Hkey, sub_key: *const u16) -> i32;
        fn RegQueryInfoKeyW(
            key: Hkey,
            class: *mut u16,
            class_len: *mut u32,
            reserved: *mut u32,
            sub_keys: *mut u32,
            longest_sub_key: *mut u32,
            longest_class: *mut u32,
            values: *mut u32,
            longest_name: *mut u32,
            longest_value: *mut u32,
            security: *mut u32,
            written: *mut c_void,
        ) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(event: i32, flags: u32, item1: *const c_void, item2: *const c_void);
    }

    /// A key this module opened, closed once when dropped.
    struct Open(Hkey);

    impl Drop for Open {
        #[expect(unsafe_code, reason = "the advapi32 call of this FFI shell (ADR 0040)")]
        fn drop(&mut self) {
            // SAFETY: `self.0` is the handle RegOpenKeyExW or RegCreateKeyExW gave this value on
            // success; it is closed here once and never used after. Tests:
            // registry_value_round_trips_under_hkcu, registry_tree_delete_leaves_nothing.
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    fn check(status: i32) -> Result<(), RegistryError> {
        if status == 0 {
            Ok(())
        } else {
            Err(RegistryError::Os(status))
        }
    }

    /// Opens `key` with `access`; `None` when it does not exist.
    fn open(key: &UserKey, access: u32) -> Result<Option<Open>, RegistryError> {
        open_in(HKEY_CURRENT_USER, key.path(), access)
    }

    /// Opens the key `path` of the predefined `hive` with `access`; `None` when it does not exist.
    #[expect(unsafe_code, reason = "the advapi32 call of this FFI shell (ADR 0040)")]
    fn open_in(hive: Hkey, path: &str, access: u32) -> Result<Option<Open>, RegistryError> {
        let path = wide(path);
        let mut handle: Hkey = 0;
        // SAFETY: `path` is a NUL-terminated wide string alive for the call (checked by
        // `UserKey` or `machine_class`), `handle` a valid local the function writes on success; a
        // predefined hive handle needs no opening. Tests: registry_value_round_trips_under_hkcu
        // (an absent key reads as `None`), machine_class_only_reads.
        let status = unsafe { RegOpenKeyExW(hive, path.as_ptr(), 0, access, &raw mut handle) };
        match status {
            0 => Ok(Some(Open(handle))),
            ERROR_FILE_NOT_FOUND => Ok(None),
            other => Err(RegistryError::Os(other)),
        }
    }

    #[expect(
        unsafe_code,
        reason = "the advapi32 calls of this FFI shell (ADR 0040)"
    )]
    pub(super) fn set(
        key: &UserKey,
        name: &[u16],
        kind: u32,
        bytes: &[u8],
    ) -> Result<(), RegistryError> {
        let path = wide(key.path());
        let size = u32::try_from(bytes.len()).map_err(|_| RegistryError::BadText)?;
        let mut handle: Hkey = 0;
        // SAFETY: `path` is a NUL-terminated wide string alive for the call; the class, the
        // security attributes and the disposition are optional and passed as null; `handle` is a
        // valid local the function writes on success. Test:
        // registry_value_round_trips_under_hkcu.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                null(),
                0,
                KEY_SET_VALUE,
                null(),
                &raw mut handle,
                null_mut(),
            )
        };
        check(status)?;
        let open = Open(handle);
        // SAFETY: `open.0` is an open key with KEY_SET_VALUE; `name` is a NUL-terminated wide
        // string (checked by `wide_name`); `bytes` is valid for `size` bytes, and the function
        // copies them. Tests: registry_value_round_trips_under_hkcu (text, a number, the default
        // value, the longest text).
        check(unsafe { RegSetValueExW(open.0, name.as_ptr(), 0, kind, bytes.as_ptr(), size) })
    }

    pub(super) fn get(
        key: &UserKey,
        name: &[u16],
    ) -> Result<Option<(u32, Vec<u8>)>, RegistryError> {
        open(key, KEY_QUERY_VALUE)?.map_or(Ok(None), |open| read(&open, name))
    }

    /// The value `name` of the key `path` of the machine's hive, opened to read only.
    pub(super) fn machine_value(
        path: &str,
        name: &str,
    ) -> Result<Option<(u32, Vec<u8>)>, RegistryError> {
        let found = open_in(HKEY_LOCAL_MACHINE, path, KEY_QUERY_VALUE)?;
        found.map_or(Ok(None), |open| read(&open, &wide(name)))
    }

    /// The type and the bytes of the value `name` (NUL-terminated) of an open key.
    #[expect(
        unsafe_code,
        reason = "the advapi32 calls of this FFI shell (ADR 0040)"
    )]
    fn read(open: &Open, name: &[u16]) -> Result<Option<(u32, Vec<u8>)>, RegistryError> {
        for _ in 0..READ_TRIES {
            let mut kind = 0u32;
            let mut size = 0u32;
            // SAFETY: `open.0` is an open key with KEY_QUERY_VALUE; `name` is NUL-terminated;
            // with a null data pointer the function only writes the type and the size into the
            // two valid locals. Test: registry_value_round_trips_under_hkcu.
            let status = unsafe {
                RegQueryValueExW(
                    open.0,
                    name.as_ptr(),
                    null_mut(),
                    &raw mut kind,
                    null_mut(),
                    &raw mut size,
                )
            };
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            check(status)?;
            let mut data = vec![0u8; size as usize];
            let mut read = size;
            // SAFETY: `data` is a buffer of exactly `read` bytes the function writes at most
            // `read` bytes into, and it reports the count in `read`. Tests:
            // registry_value_round_trips_under_hkcu (the longest text reads back whole).
            let status = unsafe {
                RegQueryValueExW(
                    open.0,
                    name.as_ptr(),
                    null_mut(),
                    &raw mut kind,
                    data.as_mut_ptr(),
                    &raw mut read,
                )
            };
            match status {
                0 => {
                    data.truncate(read as usize);
                    return Ok(Some((kind, data)));
                }
                ERROR_FILE_NOT_FOUND => return Ok(None),
                ERROR_MORE_DATA => {}
                other => return Err(RegistryError::Os(other)),
            }
        }
        Err(RegistryError::Os(ERROR_MORE_DATA))
    }

    #[expect(unsafe_code, reason = "the advapi32 call of this FFI shell (ADR 0040)")]
    pub(super) fn names(key: &UserKey) -> Result<Option<Vec<String>>, RegistryError> {
        let Some(open) = open(key, KEY_QUERY_VALUE)? else {
            return Ok(None);
        };
        let mut buffer = vec![0u16; MAX_VALUE_NAME + 1];
        let mut names = Vec::new();
        for index in 0..u32::MAX {
            let mut length = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
            // SAFETY: `buffer` holds `length` wide characters, room for the longest value name
            // and its NUL; the function writes at most that many and the name's length into
            // `length`; the type and data pointers are optional and passed as null. Test:
            // registry_value_round_trips_under_hkcu (four names, one empty).
            let status = unsafe {
                RegEnumValueW(
                    open.0,
                    index,
                    buffer.as_mut_ptr(),
                    &raw mut length,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            match status {
                0 => {
                    let end = (length as usize).min(buffer.len());
                    names.push(String::from_utf16_lossy(&buffer[..end]));
                }
                ERROR_NO_MORE_ITEMS => break,
                other => return Err(RegistryError::Os(other)),
            }
        }
        Ok(Some(names))
    }

    #[expect(unsafe_code, reason = "the advapi32 call of this FFI shell (ADR 0040)")]
    pub(super) fn delete_value(key: &UserKey, name: &[u16]) -> Result<bool, RegistryError> {
        let Some(open) = open(key, KEY_SET_VALUE)? else {
            return Ok(false);
        };
        // SAFETY: `open.0` is an open key with KEY_SET_VALUE and `name` a NUL-terminated wide
        // string alive for the call. Test: registry_value_round_trips_under_hkcu.
        match unsafe { RegDeleteValueW(open.0, name.as_ptr()) } {
            0 => Ok(true),
            ERROR_FILE_NOT_FOUND => Ok(false),
            other => Err(RegistryError::Os(other)),
        }
    }

    #[expect(unsafe_code, reason = "the advapi32 call of this FFI shell (ADR 0040)")]
    pub(super) fn delete_tree(key: &UserKey) -> Result<bool, RegistryError> {
        let path = wide(key.path());
        // SAFETY: `path` is a NUL-terminated wide string of at least two checked parts, never
        // empty, so the call removes that subkey and never the hive's own values. Test:
        // registry_tree_delete_leaves_nothing.
        match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr()) } {
            0 => Ok(true),
            ERROR_FILE_NOT_FOUND => Ok(false),
            other => Err(RegistryError::Os(other)),
        }
    }

    #[expect(
        unsafe_code,
        reason = "the advapi32 calls of this FFI shell (ADR 0040)"
    )]
    pub(super) fn delete_empty_key(key: &UserKey) -> Result<bool, RegistryError> {
        let Some(open) = open(key, KEY_QUERY_VALUE)? else {
            return Ok(false);
        };
        let (mut sub_keys, mut values) = (0u32, 0u32);
        // SAFETY: `open.0` is an open key with KEY_QUERY_VALUE; the two counts are valid locals
        // the function writes; every other output is optional and passed as null. Test:
        // only_an_empty_key_is_removed.
        check(unsafe {
            RegQueryInfoKeyW(
                open.0,
                null_mut(),
                null_mut(),
                null_mut(),
                &raw mut sub_keys,
                null_mut(),
                null_mut(),
                &raw mut values,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        })?;
        if sub_keys != 0 || values != 0 {
            return Ok(false);
        }
        drop(open);
        let path = wide(key.path());
        // SAFETY: `path` is a NUL-terminated wide string of at least two checked parts, never
        // empty; the function refuses a key that has subkeys. Test: only_an_empty_key_is_removed.
        match unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, path.as_ptr()) } {
            0 => Ok(true),
            ERROR_FILE_NOT_FOUND => Ok(false),
            other => Err(RegistryError::Os(other)),
        }
    }

    #[expect(unsafe_code, reason = "the shell32 call of this FFI shell (ADR 0040)")]
    pub(super) fn associations_changed() {
        // SAFETY: this event takes no item: both pointers are null, as its documentation asks,
        // and nothing is returned. Test: the_shell_is_told_of_a_change.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, null(), null()) }
    }
}
