//! The resources of a Windows executable (EXP-D): the three tables (kind, name, language) read
//! from any byte string, and a resource section written from a list.

use std::collections::BTreeMap;

use crate::pe::{headers, u16_at, u32_at, DIRECTORIES};

/// The number of a kind of resource: one picture of an icon.
pub const ICON: u16 = 3; // fixed: RT_ICON
/// The list of the pictures of an icon.
pub const GROUP_ICON: u16 = 14; // fixed: RT_GROUP_ICON
/// The version information.
pub const VERSION: u16 = 16; // fixed: RT_VERSION
/// The manifest.
pub const MANIFEST: u16 = 24; // fixed: RT_MANIFEST
/// The directory of the resources in the optional header.
const DIRECTORY: usize = 2; // fixed: the PE format
/// The size of the head of a table and of one of its rows.
const HEAD: usize = 16; // fixed: the PE format
const ROW: usize = 8; // fixed: the PE format
/// The size of the record of one resource.
const RECORD: usize = 16; // fixed: the PE format
/// The bit of a row that says its name is a text, or that it points at a table.
const HIGH: u32 = 0x8000_0000; // fixed: the PE format
/// The most rows of all the tables of a file.
const MOST_ROWS: usize = 4096; // fixed: a hundred times what a game has; tables can point at themselves

/// What a kind or a resource is called; the order is the one of the tables: texts first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Id {
    /// A name, in UTF-16.
    Text(Vec<u16>),
    /// A number.
    Number(u16),
}

/// One resource.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Resource {
    /// Its kind.
    pub kind: Id,
    /// Its name in the kind.
    pub name: Id,
    /// Its language.
    pub language: u16,
    /// Its bytes.
    pub bytes: Vec<u8>,
}

/// The tables of a file, with what may still be read of them.
struct Tables<'a> {
    bytes: &'a [u8],
    /// Where the first table is; every place in the tables counts from it.
    base: usize,
    rows: usize,
    copied: usize,
}

impl Tables<'_> {
    fn word(&self, at: usize) -> Option<u32> {
        u32::try_from(u32_at(self.bytes, at)?).ok()
    }

    /// Counts `size` more bytes copied: all of them are at most the file.
    fn take(&mut self, size: usize) -> Option<()> {
        self.copied = self.copied.checked_sub(size)?;
        Some(())
    }

    fn id(&mut self, word: u32) -> Option<Id> {
        if word & HIGH == 0 {
            return u16::try_from(word).ok().map(Id::Number);
        }
        let at = self.base + place(word);
        let length = u16_at(self.bytes, at)?;
        self.take(length * 2)?;
        let units = self.bytes.get(at + 2..at + 2 + length * 2)?;
        Some(Id::Text(
            units
                .chunks_exact(2)
                .map(|u| u16::from_le_bytes([u[0], u[1]]))
                .collect(),
        ))
    }

    /// The rows of the table `word` points at.
    fn table(&mut self, word: u32) -> Option<Vec<(Id, u32)>> {
        if word & HIGH == 0 {
            return None;
        }
        let at = self.base + place(word);
        let count = u16_at(self.bytes, at + 12)? + u16_at(self.bytes, at + 14)?;
        self.rows = self.rows.checked_sub(count)?;
        (0..count)
            .map(|i| {
                let row = at + HEAD + i * ROW;
                let name = self.word(row)?;
                Some((self.id(name)?, self.word(row + 4)?))
            })
            .collect()
    }
}

/// The place a word of a table names.
fn place(word: u32) -> usize {
    (word & !HIGH) as usize
}

/// The resources of the executable `bytes`, in the order of its tables; `None` when they are no
/// PE32+ image or its tables are damaged.
#[must_use]
pub fn read(bytes: &[u8]) -> Option<Vec<Resource>> {
    let h = headers(bytes)?;
    if h.directories <= DIRECTORY {
        return Some(Vec::new());
    }
    let rva = u32_at(bytes, h.optional + DIRECTORIES + DIRECTORY * 8)?;
    if rva == 0 {
        return Some(Vec::new());
    }
    let mut tables = Tables {
        bytes,
        base: h.sections.offset(bytes, rva)?,
        rows: MOST_ROWS,
        copied: bytes.len(),
    };
    let mut out = Vec::new();
    for (kind, names) in tables.table(HIGH)? {
        for (name, languages) in tables.table(names)? {
            for (language, record) in tables.table(languages)? {
                let Id::Number(language) = language else {
                    return None;
                };
                if record & HIGH != 0 {
                    return None;
                }
                let record = tables.base + place(record);
                let size = u32_at(bytes, record + 4)?;
                tables.take(size)?;
                let data = if size == 0 {
                    &[]
                } else {
                    let at = h.sections.offset(bytes, u32_at(bytes, record)?)?;
                    bytes.get(at..at.checked_add(size)?)?
                };
                out.push(Resource {
                    kind: kind.clone(),
                    name: name.clone(),
                    language,
                    bytes: data.to_vec(),
                });
            }
        }
    }
    Some(out)
}

/// The names of a kind, and the languages of a name.
type Names<'a> = BTreeMap<&'a Id, BTreeMap<u16, &'a [u8]>>;

/// The head of a table of `rows` rows of which `texts` have a text for a name.
fn head(out: &mut Vec<u8>, texts: usize, rows: usize) -> Option<()> {
    out.extend([0; 12]);
    out.extend(u16::try_from(texts).ok()?.to_le_bytes());
    out.extend(u16::try_from(rows - texts).ok()?.to_le_bytes());
    Some(())
}

/// The number of `ids` that are texts.
fn texts<'a>(ids: impl Iterator<Item = &'a Id>) -> usize {
    ids.filter(|id| matches!(id, Id::Text(_))).count()
}

/// The word of `id`; a text goes into `strings`, which begin at `at`.
fn id_word(id: &Id, at: usize, strings: &mut Vec<u8>) -> Option<u32> {
    match id {
        Id::Number(number) => Some(u32::from(*number)),
        Id::Text(units) => {
            let word = u32::try_from(at + strings.len()).ok()? | HIGH;
            strings.extend(u16::try_from(units.len()).ok()?.to_le_bytes());
            strings.extend(units.iter().flat_map(|u| u.to_le_bytes()));
            Some(word)
        }
    }
}

/// The resource section at the address `rva` that holds `resources`, in any order; `None` when
/// two have one kind, name and language, or they are too many for the format.
#[must_use]
pub fn section(resources: &[Resource], rva: u32) -> Option<Vec<u8>> {
    let mut tree: BTreeMap<&Id, Names<'_>> = BTreeMap::new();
    for r in resources {
        let names = tree.entry(&r.kind).or_default();
        let languages = names.entry(&r.name).or_default();
        if languages.insert(r.language, &r.bytes).is_some() {
            return None;
        }
    }
    let size = |rows: usize| HEAD + rows * ROW;
    let names_at = size(tree.len());
    let languages_at = names_at + tree.values().map(|n| size(n.len())).sum::<usize>();
    let each = || tree.values().flat_map(Names::values);
    let records_at = languages_at + each().map(|l| size(l.len())).sum::<usize>();
    let strings_at = records_at + resources.len() * RECORD;
    let string = |id: &Id| match id {
        Id::Text(units) => 2 + units.len() * 2,
        Id::Number(_) => 0,
    };
    let strings_size: usize = tree.keys().copied().map(string).sum::<usize>()
        + tree
            .values()
            .flat_map(Names::keys)
            .copied()
            .map(string)
            .sum::<usize>();
    let data_at = (strings_at + strings_size).next_multiple_of(4);

    let (mut kinds, mut names, mut languages) = (Vec::new(), Vec::new(), Vec::new());
    let (mut records, mut strings, mut data) = (Vec::new(), Vec::new(), Vec::new());
    head(&mut kinds, texts(tree.keys().copied()), tree.len())?;
    for (kind, of_kind) in &tree {
        kinds.extend(id_word(kind, strings_at, &mut strings)?.to_le_bytes());
        let at = u32::try_from(names_at + names.len()).ok()? | HIGH;
        kinds.extend(at.to_le_bytes());
        head(&mut names, texts(of_kind.keys().copied()), of_kind.len())?;
        for (name, of_name) in of_kind {
            names.extend(id_word(name, strings_at, &mut strings)?.to_le_bytes());
            let at = u32::try_from(languages_at + languages.len()).ok()? | HIGH;
            names.extend(at.to_le_bytes());
            head(&mut languages, 0, of_name.len())?;
            for (language, bytes) in of_name {
                languages.extend(u32::from(*language).to_le_bytes());
                let at = u32::try_from(records_at + records.len()).ok()?;
                languages.extend(at.to_le_bytes());
                let place = u32::try_from(data_at + data.len()).ok()?;
                records.extend(rva.checked_add(place)?.to_le_bytes());
                records.extend(u32::try_from(bytes.len()).ok()?.to_le_bytes());
                records.extend([0; 8]);
                data.extend_from_slice(bytes);
                data.resize(data.len().next_multiple_of(4), 0);
            }
        }
    }
    strings.resize(data_at - strings_at, 0);
    let out = [kinds, names, languages, records, strings, data].concat();
    (out.len() < HIGH as usize).then_some(out)
}

#[cfg(test)]
#[path = "pe_resources_tests.rs"]
mod tests;
