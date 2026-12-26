//! What an export reads of a Windows executable, x64 (PE32+) or x86 (PE32, EXP-K): the libraries
//! it loads, at start and on first use, its machine, its time stamp, its subsystem and its
//! checksum. The two differ only in where the table of directories begins; every other field an
//! export reads or writes is at the same place. Any byte string is safe to read: a read outside it
//! gives `None`.

/// The directory of the libraries loaded at start: its number and the size and the name offset
/// of its records.
const IMPORTS: (usize, usize, usize) = (1, 20, 12); // fixed: the PE format
/// The directory of the libraries loaded on first use, the same three numbers.
const DELAYED: (usize, usize, usize) = (13, 32, 4); // fixed: the PE format
/// The magic number of an optional header and where its directories begin: PE32+, then PE32.
const LAYOUTS: [(u16, usize); 2] = [(0x20b, 112), (0x10b, 96)]; // fixed: the PE format
/// The size of a section header.
pub(crate) const SECTION: usize = 40; // fixed: the PE format

/// What an executable says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Executable {
    /// The libraries it loads, in the order of its tables.
    pub libraries: Vec<String>,
    /// The time stamp of its header (a reproducible link writes a hash there).
    pub time_stamp: u32,
    /// How Windows starts it: 2 for a program with windows, 3 for one of the console.
    pub subsystem: u16,
    /// The checksum of its header (0: none).
    pub checksum: u32,
    /// The machine it runs on: 0x8664 for x64, 0x14c for x86, 0xaa64 for arm64.
    pub machine: u16,
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

pub(crate) fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    array(bytes, at).map(|b| usize::from(u16::from_le_bytes(b)))
}

pub(crate) fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32::from_le_bytes(array(bytes, at)?)).ok()
}

/// The sections of an executable: where the headers are and how many.
pub(crate) struct Sections {
    pub(crate) at: usize,
    pub(crate) count: usize,
}

impl Sections {
    /// The place in the file of the address `rva`.
    pub(crate) fn offset(&self, bytes: &[u8], rva: usize) -> Option<usize> {
        (0..self.count).find_map(|i| {
            let header = self.at + i * SECTION;
            let start = u32_at(bytes, header + 12)?;
            let size = u32_at(bytes, header + 16)?;
            let inside = rva.checked_sub(start).filter(|inside| *inside < size)?;
            u32_at(bytes, header + 20)?.checked_add(inside)
        })
    }
}

/// The text at `at`, up to its zero byte.
fn text(bytes: &[u8], at: usize) -> Option<String> {
    let rest = bytes.get(at..)?;
    let end = rest.iter().position(|b| *b == 0)?;
    Some(String::from_utf8_lossy(&rest[..end]).into_owned())
}

/// Where the headers of an executable are.
pub(crate) struct Headers {
    pub(crate) pe: usize,
    pub(crate) optional: usize,
    pub(crate) sections: Sections,
    /// The number of directories.
    pub(crate) directories: usize,
    /// Where the table of directories begins in the file.
    pub(crate) table: usize,
}

/// The headers of the executable `bytes`; `None` when they are not a PE32+ or PE32 image.
pub(crate) fn headers(bytes: &[u8]) -> Option<Headers> {
    if bytes.get(..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(bytes, 0x3c)?;
    if &array::<4>(bytes, pe)? != b"PE\0\0" {
        return None;
    }
    let optional = pe + 24;
    let magic = u16_at(bytes, optional)?;
    let (_, at) = LAYOUTS
        .into_iter()
        .find(|(m, _)| usize::from(*m) == magic)?;
    let table = optional + at;
    Some(Headers {
        pe,
        optional,
        sections: Sections {
            at: optional + u16_at(bytes, pe + 20)?,
            count: u16_at(bytes, pe + 6)?,
        },
        directories: u32_at(bytes, table - 4)?,
        table,
    })
}

/// Reads the executable `bytes`; `None` when they are not a whole PE32+ or PE32 image.
#[must_use]
pub fn read(bytes: &[u8]) -> Option<Executable> {
    let Headers {
        pe,
        optional,
        sections,
        directories,
        table,
    } = headers(bytes)?;
    let mut libraries = Vec::new();
    for (number, size, name) in [IMPORTS, DELAYED] {
        if number >= directories {
            continue;
        }
        let rva = u32_at(bytes, table + number * 8)?;
        if rva == 0 {
            continue;
        }
        let mut record = sections.offset(bytes, rva)?;
        loop {
            let name = u32_at(bytes, record + name)?;
            if name == 0 {
                break;
            }
            libraries.push(text(bytes, sections.offset(bytes, name)?)?);
            record += size;
        }
    }
    Some(Executable {
        libraries,
        time_stamp: u32::from_le_bytes(array(bytes, pe + 8)?),
        subsystem: u16::from_le_bytes(array(bytes, optional + 68)?),
        checksum: u32::from_le_bytes(array(bytes, optional + 64)?),
        machine: u16::from_le_bytes(array(bytes, pe + 4)?),
    })
}

#[cfg(test)]
#[path = "pe_tests.rs"]
pub(crate) mod tests;
