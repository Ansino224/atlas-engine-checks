//! Our own Windows shortcut (`.lnk`) writer and reader (beta-installer design sections 5 and 9,
//! INS-3), safe Rust with no operating-system call.
//!
//! The file follows the open format of MS-SHLLINK: the 76-byte header, the target's item ID list
//! (the Computer folder, the drive, one file-system item per part with its long name), a
//! `LinkInfo` that names the target by its local path (the Unicode form beside the ANSI one), the
//! working folder and icon location strings, and, when the shortcut carries an `AppUserModelID`,
//! a property store block (MS-PROPSTORE) with `System.AppUserModel.ID`, so a pinned Start menu
//! entry matches the running window's taskbar button. The shell resolves the target from the item
//! list (checked by `shortcut_target_resolves_in_the_shell`). The same shortcut gives the same
//! bytes: every time stamp is zero.
//!
//! The reader takes what the writer writes and what the shell saves (it skips an item ID list and
//! unknown blocks); every length it reads is checked against the bytes before use.

use std::path::Path;

use atlas_core::{err, AtlasError, Result};

use crate::errors::{BAD_SHORTCUT, UNREADABLE_SHORTCUT};
use crate::flush::write_flushed;
use crate::sentinel::io_error;

/// A Windows shortcut: what the installer's Start menu entry holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    /// The full path of the program, on a drive (`C:\...`).
    pub target: String,
    /// The folder the program starts in, a full path on a drive.
    pub working_dir: String,
    /// The index of the icon in the target's resources.
    pub icon_index: i32,
    /// The `AppUserModelID` the shell groups and pins by (`AtlasEngine.Hub`), if any.
    pub app_id: Option<String>,
}

/// The longest path the shortcut names, in UTF-16 units (`MAX_PATH` less its NUL).
const MAX_PATH_UNITS: usize = 259; // fixed: MAX_PATH of the Windows API less its closing NUL
/// The longest `AppUserModelID`, in UTF-16 units (as `atlas-platform-glue` checks it).
const MAX_APP_ID: usize = 127; // fixed: the documented limit of an AppUserModelID, less its NUL

/// `HeaderSize` of MS-SHLLINK.
const HEADER_SIZE: u32 = 0x4C; // fixed: the format's header size
/// `LinkCLSID`, {00021401-0000-0000-C000-000000000046}, as stored.
const LINK_CLSID: [u8; 16] = [1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46]; // fixed: the format's class id

/// `LinkFlags` bits of MS-SHLLINK.
const HAS_ID_LIST: u32 = 0x01; // fixed: format flag HasLinkTargetIDList
const HAS_LINK_INFO: u32 = 0x02; // fixed: format flag HasLinkInfo
const HAS_NAME: u32 = 0x04; // fixed: format flag HasName
const HAS_RELATIVE_PATH: u32 = 0x08; // fixed: format flag HasRelativePath
const HAS_WORKING_DIR: u32 = 0x10; // fixed: format flag HasWorkingDir
const HAS_ARGUMENTS: u32 = 0x20; // fixed: format flag HasArguments
const HAS_ICON_LOCATION: u32 = 0x40; // fixed: format flag HasIconLocation
const IS_UNICODE: u32 = 0x80; // fixed: format flag IsUnicode

/// The shell item of a root folder, sorted as the Computer folder.
const ROOT_ITEM: u8 = 0x1F; // fixed: the shell item type of a root folder
const COMPUTER_SORT: u8 = 0x50; // fixed: the sort index of the Computer folder
/// The Computer folder, {20D04FE0-3AEA-1069-A2D8-08002B30309D}, as stored.
const COMPUTER_CLSID: [u8; 16] = [
    0xE0, 0x4F, 0xD0, 0x20, 0xEA, 0x3A, 0x69, 0x10, 0xA2, 0xD8, 0x08, 0x00, 0x2B, 0x30, 0x30, 0x9D,
]; // fixed: the documented class id of the Computer folder
/// The shell item of a drive, followed by its name (`C:\`) in a fixed field.
const DRIVE_ITEM: u8 = 0x2F; // fixed: the shell item type of a drive
const DRIVE_NAME: usize = 22; // fixed: the size of a drive item's name field
/// The shell items of a folder and of a file.
const FOLDER_ITEM: u8 = 0x31; // fixed: the shell item type of a file-system folder
const FILE_ITEM: u8 = 0x32; // fixed: the shell item type of a file-system file
/// The file entry extension block (version 3) that holds the long name.
const EXTENSION_SIGNATURE: u32 = 0xBEEF_0004; // fixed: the extension block signature
const EXTENSION_VERSION: u16 = 3; // fixed: the oldest version that holds a long name
const EXTENSION_IDENTIFIER: u16 = 0x14; // fixed: the version identifier of a version-3 block

/// `ShowCommand` `SW_SHOWNORMAL`.
const SHOW_NORMAL: u32 = 1; // fixed: the Windows API value
/// `LinkInfoHeaderSize` with the Unicode path offsets.
const LINK_INFO_HEADER: u32 = 0x24; // fixed: the format's LinkInfo header size with Unicode offsets
/// `LinkInfoFlags` `VolumeIDAndLocalBasePath`.
const VOLUME_AND_BASE_PATH: u32 = 1; // fixed: format flag of LinkInfo
/// `DriveType` `DRIVE_FIXED`.
const DRIVE_FIXED: u32 = 3; // fixed: the Windows API value
/// `VolumeLabelOffset` of a `VolumeID` with an ANSI label.
const VOLUME_LABEL_OFFSET: u32 = 0x10; // fixed: the format's VolumeID header size

/// `BlockSignature` of the property store data block.
const PROPERTY_STORE_BLOCK: u32 = 0xA000_0009; // fixed: the format's block signature
/// `Version` of a serialized property storage, `1SPS`.
const STORAGE_VERSION: u32 = 0x5350_5331; // fixed: the MS-PROPSTORE magic
/// The format id of `System.AppUserModel.ID`, {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}, as stored.
const APP_ID_FORMAT: [u8; 16] = [
    0x55, 0x28, 0x4C, 0x9F, 0x79, 0x9F, 0x39, 0x4B, 0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3,
]; // fixed: the documented property key's format id
/// The property id of `System.AppUserModel.ID` in its format.
const APP_ID_PROPERTY: u32 = 5; // fixed: the documented property key's id
/// `VT_LPWSTR`: a NUL-terminated UTF-16 string.
const VT_LPWSTR: u16 = 0x1F; // fixed: the variant type code

impl Shortcut {
    /// The bytes of the `.lnk` file.
    ///
    /// # Errors
    /// `ATL-INSTALL-0012` when a path is not a full path on a drive of at most 259 characters
    /// (with no `.` or `..` part, no control character and no character Windows refuses in a
    /// name), or the app id is empty, longer than 127 characters or holds a space or a control
    /// character.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let target = self.checked_path(&self.target)?;
        let working_dir = self.checked_path(&self.working_dir)?;
        if let Some(id) = &self.app_id {
            if id.is_empty()
                || id.encode_utf16().count() > MAX_APP_ID
                || id.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                return Err(
                    self.refused("the app id is one word of at most 127 characters with no space")
                );
            }
        }
        let mut out = Vec::with_capacity(512);
        put32(&mut out, HEADER_SIZE);
        out.extend_from_slice(&LINK_CLSID);
        put32(
            &mut out,
            HAS_ID_LIST | HAS_LINK_INFO | HAS_WORKING_DIR | HAS_ICON_LOCATION | IS_UNICODE,
        );
        put32(&mut out, 0); // FileAttributes
        out.extend_from_slice(&[0; 24]); // creation, access and write times: zero, so the bytes repeat
        put32(&mut out, 0); // FileSize
        out.extend_from_slice(&self.icon_index.to_le_bytes());
        put32(&mut out, SHOW_NORMAL);
        out.extend_from_slice(&[0; 2 + 2 + 4 + 4]); // HotKey, Reserved1 to Reserved3
        id_list(&mut out, target);
        link_info(&mut out, target);
        put_string(&mut out, working_dir);
        put_string(&mut out, target);
        if let Some(id) = &self.app_id {
            app_id_block(&mut out, id);
        }
        put32(&mut out, 0); // TerminalBlock
        Ok(out)
    }

    /// The shortcut in `bytes`; `file` names it in an error.
    ///
    /// # Errors
    /// `ATL-INSTALL-0013` when the bytes are not a shortcut that names a target path.
    pub fn parse(file: &str, bytes: &[u8]) -> Result<Self> {
        let damaged = |reason: &str| err!(UNREADABLE_SHORTCUT, file = file, reason = reason);
        let mut at = Bytes { bytes, at: 0 };
        let header = at
            .take(HEADER_SIZE as usize)
            .ok_or_else(|| damaged("it is shorter than its header"))?;
        if read32(header, 0) != Some(HEADER_SIZE) || header.get(4..20) != Some(&LINK_CLSID[..]) {
            return Err(damaged("it does not start with the shell link header"));
        }
        let flags = read32(header, 20).unwrap_or(0);
        let icon_index = read32(header, 56).map_or(0, u32::cast_signed);
        if flags & HAS_ID_LIST != 0 {
            let size = at
                .u16()
                .ok_or_else(|| damaged("its item list is cut short"))?;
            at.take(usize::from(size))
                .ok_or_else(|| damaged("its item list is cut short"))?;
        }
        let mut target = None;
        if flags & HAS_LINK_INFO != 0 {
            let size = at
                .peek32()
                .ok_or_else(|| damaged("its link information is cut short"))?;
            let info = at
                .take(size as usize)
                .ok_or_else(|| damaged("its link information is cut short"))?;
            let path =
                local_path(info).ok_or_else(|| damaged("its link information is damaged"))?;
            target = Some(path).filter(|path| !path.is_empty());
        }
        let unicode = flags & IS_UNICODE != 0;
        let mut working_dir = String::new();
        for flag in [
            HAS_NAME,
            HAS_RELATIVE_PATH,
            HAS_WORKING_DIR,
            HAS_ARGUMENTS,
            HAS_ICON_LOCATION,
        ] {
            if flags & flag != 0 {
                let text = at
                    .string(unicode)
                    .ok_or_else(|| damaged("a string of it is cut short"))?;
                if flag == HAS_WORKING_DIR {
                    working_dir = text;
                }
            }
        }
        let mut app_id = None;
        loop {
            let size = at
                .peek32()
                .ok_or_else(|| damaged("it has no terminal block"))?;
            if size < 4 {
                break;
            }
            let block = at
                .take(size as usize)
                .ok_or_else(|| damaged("a data block is cut short"))?;
            if size >= 8 && read32(block, 4) == Some(PROPERTY_STORE_BLOCK) {
                let id = stored_app_id(&block[8..])
                    .ok_or_else(|| damaged("its property store is damaged"))?;
                app_id = Some(id).filter(|id| !id.is_empty());
            }
        }
        let target = target.ok_or_else(|| damaged("it names no target path"))?;
        Ok(Self {
            target,
            working_dir,
            icon_index,
            app_id,
        })
    }

    /// Writes the shortcut to `path`: a temporary file beside it renamed over it, so a crash
    /// leaves the old shortcut or the new one.
    ///
    /// # Errors
    /// `ATL-INSTALL-0012` for a refused shortcut, `ATL-INSTALL-0007` when the file cannot be
    /// written.
    pub fn write(&self, path: &Path) -> Result<()> {
        let bytes = self.to_bytes()?;
        let mut temporary = path.as_os_str().to_os_string();
        temporary.push(".tmp");
        let temporary = Path::new(&temporary);
        let written = write_flushed(temporary, &bytes).and_then(|()| {
            std::fs::rename(temporary, path).map_err(|error| io_error("write", path, &error))
        });
        written.inspect_err(|_| {
            let _ = std::fs::remove_file(temporary);
        })
    }

    /// Reads the shortcut at `path`.
    ///
    /// # Errors
    /// `ATL-INSTALL-0007` when the file cannot be read, `ATL-INSTALL-0013` when it is not a
    /// shortcut Atlas reads.
    pub fn read(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(|error| io_error("read", path, &error))?;
        Self::parse(&path.display().to_string(), &bytes)
    }

    /// `text` as a full path on a drive, without a `\\?\` prefix, or why it is refused.
    fn checked_path<'a>(&self, text: &'a str) -> Result<&'a str> {
        let plain = text
            .strip_prefix(r"\\?\")
            .filter(|rest| drive_of(rest).is_some())
            .unwrap_or(text);
        let refused = || self.refused(PATH_RULE);
        let rest = drive_of(plain).ok_or_else(refused)?;
        let parts_ok = rest.is_empty()
            || rest.split('\\').all(|part| {
                !part.is_empty()
                    && part != "."
                    && part != ".."
                    && !part
                        .chars()
                        .any(|c| c.is_control() || "<>:\"/|?*".contains(c))
            });
        if !parts_ok || plain.encode_utf16().count() > MAX_PATH_UNITS {
            return Err(refused());
        }
        Ok(plain)
    }

    fn refused(&self, reason: &str) -> AtlasError {
        let target: String = self
            .target
            .chars()
            .map(|c| if c.is_control() { '?' } else { c })
            .collect();
        err!(BAD_SHORTCUT, target = target, reason = reason)
    }
}

/// Why a path is refused.
const PATH_RULE: &str = "a path is a full path that starts with a drive letter, of at most 259 \
                         characters with plain names"; // fixed: the text of a refusal

/// What follows `X:\` in `text`, when it starts with a drive.
fn drive_of(text: &str) -> Option<&str> {
    let mut chars = text.chars();
    let letter = chars.next()?;
    (letter.is_ascii_alphabetic() && chars.next()? == ':' && chars.next()? == '\\')
        .then(|| &text[3..])
}

fn put32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// The length of a checked part, which the writer's limits keep far below `u32::MAX`.
fn len32(bytes: usize) -> u32 {
    u32::try_from(bytes).unwrap_or(u32::MAX)
}

/// A counted UTF-16 string of `StringData` (the path limit keeps the count within `u16`).
fn put_string(out: &mut Vec<u8>, text: &str) {
    let units: Vec<u16> = text.encode_utf16().collect();
    out.extend_from_slice(&u16::try_from(units.len()).unwrap_or(u16::MAX).to_le_bytes());
    out.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
}

/// `LinkInfo` naming `target` on a fixed local volume, its path in ANSI (`?` for what is not
/// ASCII) and in Unicode.
fn link_info(out: &mut Vec<u8>, target: &str) {
    let mut volume = Vec::new();
    put32(&mut volume, 0); // VolumeIDSize, set below
    put32(&mut volume, DRIVE_FIXED);
    put32(&mut volume, 0); // DriveSerialNumber
    put32(&mut volume, VOLUME_LABEL_OFFSET);
    volume.push(0); // an empty ANSI label
    let volume_size = len32(volume.len());
    volume[..4].copy_from_slice(&volume_size.to_le_bytes());
    let ansi: Vec<u8> = target
        .chars()
        .map(|c| if c.is_ascii() { c as u8 } else { b'?' })
        .chain([0])
        .collect();
    let unicode: Vec<u8> = target
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let volume_at = LINK_INFO_HEADER;
    let ansi_at = volume_at + volume_size;
    let suffix_at = ansi_at + len32(ansi.len());
    let unicode_at = suffix_at + 1;
    let unicode_suffix_at = unicode_at + len32(unicode.len());
    let size = unicode_suffix_at + 2;
    for field in [
        size,
        LINK_INFO_HEADER,
        VOLUME_AND_BASE_PATH,
        volume_at,
        ansi_at,
        0, // CommonNetworkRelativeLinkOffset
        suffix_at,
        unicode_at,
        unicode_suffix_at,
    ] {
        put32(out, field);
    }
    out.extend_from_slice(&volume);
    out.extend_from_slice(&ansi);
    out.push(0); // an empty common path suffix
    out.extend_from_slice(&unicode);
    out.extend_from_slice(&[0, 0]); // an empty Unicode common path suffix
}

/// Appends one shell item: its `u16` size, counting itself, then `data`.
fn put_item(out: &mut Vec<u8>, data: &[u8]) {
    let size = u16::try_from(data.len() + 2).unwrap_or(u16::MAX);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(data);
}

/// The item ID list of `target` (a checked path `X:\...`): the Computer folder, the drive, then
/// one file-system item per part, each with the version-3 extension block that holds its long
/// name in UTF-16 (measured 2026-12-07, Windows 11 build 26100: from the `LinkInfo` alone, or an
/// environment-variable block, `WScript.Shell` reads an empty target; items without the
/// extension block give `?` for a name outside ASCII). The path limit keeps every size within
/// `u16`.
fn id_list(out: &mut Vec<u8>, target: &str) {
    let mut items = Vec::new();
    let mut computer = vec![ROOT_ITEM, COMPUTER_SORT];
    computer.extend_from_slice(&COMPUTER_CLSID);
    put_item(&mut items, &computer);
    let mut drive = vec![DRIVE_ITEM];
    drive.extend_from_slice(&target.as_bytes()[..3]);
    drive.resize(1 + DRIVE_NAME, 0);
    put_item(&mut items, &drive);
    let rest = &target[3..];
    let parts: Vec<&str> = if rest.is_empty() {
        Vec::new()
    } else {
        rest.split('\\').collect()
    };
    for (index, part) in parts.iter().enumerate() {
        let file = index + 1 == parts.len();
        let mut data = vec![if file { FILE_ITEM } else { FOLDER_ITEM }, 0];
        data.extend_from_slice(&[0; 4 + 4]); // file size and modification time: zero
        let attributes: u16 = if file { 0x20 } else { 0x10 }; // archive or directory
        data.extend_from_slice(&attributes.to_le_bytes());
        data.extend(
            part.chars()
                .map(|c| if c.is_ascii() { c as u8 } else { b'?' }),
        );
        data.push(0);
        if !data.len().is_multiple_of(2) {
            data.push(0);
        }
        // Where the extension block starts in the item, counting the item's size field.
        let block_at = u16::try_from(data.len() + 2).unwrap_or(u16::MAX);
        let mut block = Vec::new();
        block.extend_from_slice(&[0, 0]); // the block's size, set below
        block.extend_from_slice(&EXTENSION_VERSION.to_le_bytes());
        put32(&mut block, EXTENSION_SIGNATURE);
        block.extend_from_slice(&[0; 4 + 4]); // creation and access times: zero
        block.extend_from_slice(&EXTENSION_IDENTIFIER.to_le_bytes());
        block.extend_from_slice(&[0, 0]); // no localized name
        block.extend(part.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        block.extend_from_slice(&block_at.to_le_bytes());
        let block_size = u16::try_from(block.len()).unwrap_or(u16::MAX);
        block[..2].copy_from_slice(&block_size.to_le_bytes());
        data.extend_from_slice(&block);
        put_item(&mut items, &data);
    }
    items.extend_from_slice(&[0, 0]); // TerminalID
    let size = u16::try_from(items.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&items);
}

/// The property store data block holding `System.AppUserModel.ID` = `id`.
fn app_id_block(out: &mut Vec<u8>, id: &str) {
    let mut text: Vec<u8> = id
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let chars = len32(text.len() / 2);
    while !text.len().is_multiple_of(4) {
        text.push(0);
    }
    let mut value = Vec::new();
    put32(&mut value, 0); // ValueSize, set below
    put32(&mut value, APP_ID_PROPERTY);
    value.push(0); // Reserved
    value.extend_from_slice(&VT_LPWSTR.to_le_bytes());
    value.extend_from_slice(&[0, 0]); // Padding
    put32(&mut value, chars);
    value.extend_from_slice(&text);
    let value_size = len32(value.len());
    value[..4].copy_from_slice(&value_size.to_le_bytes());
    let storage_size = 4 + 4 + 16 + value_size + 4;
    put32(out, 8 + storage_size + 4); // BlockSize
    put32(out, PROPERTY_STORE_BLOCK);
    put32(out, storage_size);
    put32(out, STORAGE_VERSION);
    out.extend_from_slice(&APP_ID_FORMAT);
    out.extend_from_slice(&value);
    put32(out, 0); // the storage's last value
    put32(out, 0); // the store's last storage
}

fn read32(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(four.try_into().ok()?))
}

/// A reading position in bytes that never passes their end.
struct Bytes<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let slice = self.bytes.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(slice)
    }

    fn u16(&mut self) -> Option<u16> {
        let two = self.take(2)?;
        Some(u16::from_le_bytes([two[0], two[1]]))
    }

    fn peek32(&self) -> Option<u32> {
        read32(self.bytes, self.at)
    }

    /// A counted string of `StringData`.
    fn string(&mut self, unicode: bool) -> Option<String> {
        let count = usize::from(self.u16()?);
        if unicode {
            let bytes = self.take(count.checked_mul(2)?)?;
            Some(utf16(bytes))
        } else {
            Some(self.take(count)?.iter().map(|&b| char::from(b)).collect())
        }
    }
}

/// UTF-16 little-endian bytes as text, up to a NUL.
fn utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// The NUL-terminated string at `at` in `info`: UTF-16 or ANSI (read as Latin-1).
fn string_at(info: &[u8], at: u32, unicode: bool) -> Option<String> {
    let rest = info.get(at as usize..)?;
    if unicode {
        let end = rest.chunks_exact(2).position(|pair| pair == [0, 0])?;
        Some(utf16(&rest[..end * 2]))
    } else {
        let end = rest.iter().position(|&b| b == 0)?;
        Some(rest[..end].iter().map(|&b| char::from(b)).collect())
    }
}

/// The local path `LinkInfo` names, empty when it names none; `None` when it is damaged.
fn local_path(info: &[u8]) -> Option<String> {
    let header = read32(info, 4)?;
    if header < 0x1C || read32(info, 0)? as usize != info.len() {
        return None;
    }
    if read32(info, 8)? & VOLUME_AND_BASE_PATH == 0 {
        return Some(String::new());
    }
    let (base, suffix) = if header >= LINK_INFO_HEADER {
        (
            string_at(info, read32(info, 0x1C)?, true)?,
            string_at(info, read32(info, 0x20)?, true)?,
        )
    } else {
        (
            string_at(info, read32(info, 0x10)?, false)?,
            string_at(info, read32(info, 0x18)?, false)?,
        )
    };
    Some(base + &suffix)
}

/// The `System.AppUserModel.ID` in a serialized property store, empty when it holds none;
/// `None` when it is damaged.
fn stored_app_id(store: &[u8]) -> Option<String> {
    let mut at = Bytes {
        bytes: store,
        at: 0,
    };
    let mut found = String::new();
    loop {
        let size = at.peek32()? as usize;
        if size == 0 {
            return Some(found);
        }
        let storage = at.take(size)?;
        if size < 24 || read32(storage, 4)? != STORAGE_VERSION {
            return None;
        }
        if storage[8..24] != APP_ID_FORMAT {
            continue;
        }
        let mut values = Bytes {
            bytes: &storage[24..],
            at: 0,
        };
        loop {
            let size = values.peek32()? as usize;
            if size == 0 {
                break;
            }
            let value = values.take(size)?;
            if read32(value, 4)? != APP_ID_PROPERTY {
                continue;
            }
            let kind = u16::from_le_bytes([*value.get(9)?, *value.get(10)?]);
            let chars = read32(value, 13)? as usize;
            let text = value.get(17..chars.checked_mul(2)?.checked_add(17)?)?;
            if kind != VT_LPWSTR {
                return None;
            }
            found = utf16(text);
        }
    }
}
