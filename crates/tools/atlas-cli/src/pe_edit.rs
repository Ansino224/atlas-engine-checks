//! Edits a Windows x64 executable (EXP-D): its subsystem and its resources, which
//! go into a new section after the last one. Everything else (code, imports, time stamp) keeps
//! its bytes and its place, the checksum of the header is made valid, and the same input gives the
//! same bytes. Signing comes after an edit: a signature the file had is dropped.

use atlas_core::{err, Result};

use crate::errors::NOT_EDITABLE;
use crate::pe::{headers, u16_at, u32_at, Headers, DIRECTORIES, SECTION};
use crate::pe_resources::{self, Resource};

/// The directory of the resources and the one of the signatures.
const RESOURCES: usize = 2; // fixed: the PE format
const SIGNATURES: usize = 4; // fixed: the PE format
/// The most directories an optional header has.
const MOST_DIRECTORIES: usize = 16; // fixed: the PE format
/// The most sections Windows loads.
const MOST_SECTIONS: usize = 96; // fixed: the limit of the Windows loader
/// The file alignments Windows loads.
const FILE_ALIGNMENTS: std::ops::RangeInclusive<u64> = 512..=65_536; // fixed: the PE format
/// The name and the flags of the new section: initialised data, readable.
const NAME: &[u8; 8] = b".rsrc\0\0\0"; // fixed: the name every linker gives it
const FLAGS: u32 = 0x4000_0040; // fixed: the PE format
/// Where the fields are in the optional header.
const INITIALISED_DATA: usize = 8; // fixed: the PE format
const SECTION_ALIGNMENT: usize = 32; // fixed: the PE format
const FILE_ALIGNMENT: usize = 36; // fixed: the PE format
const IMAGE_SIZE: usize = 56; // fixed: the PE format
const HEADERS_SIZE: usize = 60; // fixed: the PE format
const CHECKSUM: usize = 64; // fixed: the PE format
const SUBSYSTEM: usize = 68; // fixed: the PE format

/// How Windows starts an executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subsystem {
    /// A program with windows: no console is opened for it.
    Window,
    /// A program of the console.
    Console,
}

impl Subsystem {
    fn number(self) -> u16 {
        match self {
            Self::Window => 2,
            Self::Console => 3,
        }
    }
}

/// Where the new section goes.
struct Plan {
    /// Its header.
    header: usize,
    /// Its address in memory.
    rva: u32,
    /// The bytes of the file that stay (a signature at its end does not).
    kept: usize,
    /// Its place in the file.
    raw: u64,
    file_alignment: u64,
    section_alignment: u64,
}

/// The place for one more section in the executable `bytes`, or why there is none.
fn plan(bytes: &[u8], h: &Headers) -> std::result::Result<Plan, &'static str> {
    const CUT: &str = "its headers are cut"; // fixed: one wording
    let field = |at: usize| u32_at(bytes, h.optional + at).ok_or(CUT);
    let wide = |at: usize| u32_at(bytes, at).map(|v| v as u64).ok_or(CUT);
    if h.directories <= SIGNATURES
        || h.directories > MOST_DIRECTORIES
        || h.optional + DIRECTORIES + h.directories * 8 > h.sections.at
    {
        return Err("it has no table of directories for its resources");
    }
    let section_alignment = field(SECTION_ALIGNMENT)? as u64;
    let file_alignment = field(FILE_ALIGNMENT)? as u64;
    if !FILE_ALIGNMENTS.contains(&file_alignment)
        || !file_alignment.is_power_of_two()
        || !section_alignment.is_power_of_two()
        || section_alignment < file_alignment
    {
        return Err("the alignment of its sections is not valid");
    }
    let headers_size = field(HEADERS_SIZE)?;
    if headers_size > bytes.len() {
        return Err(CUT);
    }
    let header = h.sections.at + h.sections.count * SECTION;
    let free = bytes.get(header..header + SECTION).ok_or(CUT)?;
    let mut room = header + SECTION <= headers_size
        && h.sections.count < MOST_SECTIONS
        && free.iter().all(|b| *b == 0);
    let (mut memory, mut data) = (0_u64, headers_size as u64);
    for i in 0..h.sections.count {
        let at = h.sections.at + i * SECTION;
        let (size, start) = (wide(at + 8)?, wide(at + 12)?);
        let (raw_size, raw) = (wide(at + 16)?, wide(at + 20)?);
        memory = memory.max(start + if size == 0 { raw_size } else { size });
        if raw_size > 0 {
            room &= raw >= (header + SECTION) as u64;
            data = data.max(raw + raw_size);
        }
    }
    if data > bytes.len() as u64 {
        return Err("its sections are cut");
    }
    if !room {
        return Err("its headers have no room for one more section");
    }
    let signature = h.optional + DIRECTORIES + SIGNATURES * 8;
    let (at, size) = (wide(signature)?, wide(signature + 4)?);
    let kept = match (at, size) {
        (0, 0) => bytes.len(),
        (at, size) if at >= data && at + size == bytes.len() as u64 => {
            bytes.len() - u32_at(bytes, signature + 4).ok_or(CUT)?
        }
        _ => return Err("its signature is not at the end of the file"),
    };
    Ok(Plan {
        header,
        rva: u32::try_from(memory.next_multiple_of(section_alignment))
            .map_err(|_| "it is too large")?,
        kept,
        raw: (kept as u64).next_multiple_of(file_alignment),
        file_alignment,
        section_alignment,
    })
}

/// Writes `value` at `at`; nothing outside the bytes.
fn put(bytes: &mut [u8], at: usize, value: u32) {
    if let Some(field) = bytes.get_mut(at..at + 4) {
        field.copy_from_slice(&value.to_le_bytes());
    }
}

/// The executable `bytes` with the subsystem and the resources given. A kind of resource that
/// `resources` names replaces the executable's own of that kind; its other resources are kept.
///
/// # Errors
/// `ATL-EXPORT-0013` for bytes that are no whole PE32+ image, or one that cannot take one more
/// section.
pub fn edit(bytes: &[u8], subsystem: Subsystem, resources: &[Resource]) -> Result<Vec<u8>> {
    edited(bytes, subsystem, resources).map_err(|reason| err!(NOT_EDITABLE, reason = reason))
}

fn edited(
    bytes: &[u8],
    subsystem: Subsystem,
    resources: &[Resource],
) -> std::result::Result<Vec<u8>, &'static str> {
    const LARGE: &str = "it is too large"; // fixed: one wording
    let h = headers(bytes).ok_or("it is not a whole PE32+ image (Windows x64)")?;
    let plan = plan(bytes, &h)?;
    let mut all = pe_resources::read(bytes).ok_or("its resources are damaged")?;
    all.retain(|old| !resources.iter().any(|new| new.kind == old.kind));
    all.extend_from_slice(resources);
    let mut data = pe_resources::section(&all, plan.rva)
        .ok_or("its resources cannot be written with the new ones")?;
    let size = u32::try_from(data.len()).map_err(|_| LARGE)?;
    let padded = u64::from(size).next_multiple_of(plan.file_alignment);
    let raw_size = u32::try_from(padded).map_err(|_| LARGE)?;
    let image = u64::from(plan.rva) + u64::from(size);
    let image = u32::try_from(image.next_multiple_of(plan.section_alignment)).map_err(|_| LARGE)?;
    let raw = u32::try_from(plan.raw).map_err(|_| LARGE)?;
    let to_usize = |n: u64| usize::try_from(n).map_err(|_| LARGE);
    data.resize(to_usize(padded)?, 0);

    let mut out = bytes.get(..plan.kept).unwrap_or(bytes).to_vec();
    out.resize(to_usize(plan.raw)?, 0);
    out.append(&mut data);
    let section = [size, plan.rva, raw_size, raw, 0, 0, 0, FLAGS];
    out[plan.header..plan.header + NAME.len()].copy_from_slice(NAME);
    for (i, value) in section.into_iter().enumerate() {
        put(&mut out, plan.header + NAME.len() + i * 4, value);
    }
    let count = u16::try_from(h.sections.count + 1).map_err(|_| LARGE)?;
    out[h.pe + 6..h.pe + 8].copy_from_slice(&count.to_le_bytes());
    let at = |field: usize| h.optional + field;
    let old = u32::try_from(u32_at(bytes, at(INITIALISED_DATA)).unwrap_or(0)).unwrap_or(0);
    put(&mut out, at(INITIALISED_DATA), old.saturating_add(raw_size));
    put(&mut out, at(IMAGE_SIZE), image);
    out[at(SUBSYSTEM)..at(SUBSYSTEM) + 2].copy_from_slice(&subsystem.number().to_le_bytes());
    put(&mut out, at(DIRECTORIES + RESOURCES * 8), plan.rva);
    put(&mut out, at(DIRECTORIES + RESOURCES * 8 + 4), size);
    put(&mut out, at(DIRECTORIES + SIGNATURES * 8), 0);
    put(&mut out, at(DIRECTORIES + SIGNATURES * 8 + 4), 0);
    let sum = checksum(&out).ok_or(LARGE)?;
    put(&mut out, at(CHECKSUM), sum);
    Ok(out)
}

/// The checksum the header of the executable `bytes` should hold: the 16-bit words of the file
/// without the field itself, folded, and the size of the file. `None` when they are no PE32+
/// image of less than 4 GB.
#[must_use]
pub fn checksum(bytes: &[u8]) -> Option<u32> {
    let field = headers(bytes)?.optional + CHECKSUM;
    u16_at(bytes, field + 2)?;
    let mut sum: u64 = 0;
    for (i, b) in bytes.iter().enumerate() {
        if !(field..field + 4).contains(&i) {
            sum += u64::from(*b) << ((i % 2) * 8);
        }
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    u32::try_from(sum + bytes.len() as u64).ok()
}

#[cfg(test)]
#[path = "pe_edit_tests.rs"]
mod tests;
