//! What each crate takes in a program, read from the linker's map file (`/MAP`, TG-10): the map
//! names every symbol with its address, so a symbol takes the bytes up to the next one. Nothing
//! is installed for it.
//!
//! A symbol counts for the first crate its (v0) name holds that is not one of the standard
//! library, so `drop_in_place::<atlas_ecs::World>` is `atlas_ecs`: the crate that made the copy
//! of a generic function, not the one that wrote it. Equal functions the linker folded count once,
//! for the first name the map gives.

use std::collections::BTreeMap;

/// The row of symbols that name no crate: constants and jump tables, whose names the compiler
/// makes.
pub const OTHER: &str = "(other)"; // fixed: a row of the report
/// The row of the C runtime.
pub const RUNTIME: &str = "(C runtime)"; // fixed: a row of the report
/// The row of the bytes before any symbol of their section: the table of functions that unwinding
/// reads.
pub const NO_SYMBOL: &str = "(no symbol)"; // fixed: a row of the report
/// The crates of the standard library, whose generic code counts for the crate that uses it.
const STANDARD: [&str; 4] = ["alloc", "compiler_builtins", "core", "std"]; // fixed: the crates every program links
/// What the names of the C runtime's libraries start with, in lower case.
const C_RUNTIME: [&str; 3] = ["libcmt", "libucrt", "libvcruntime"]; // fixed: the libraries of a static C runtime

/// What one crate takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The crate, or one of the rows above.
    pub name: String,
    /// The bytes of its functions.
    pub code: u64,
    /// The bytes of its constants and unwind information.
    pub data: u64,
}

impl Row {
    /// All its bytes.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.code + self.data
    }
}

/// An address of the map, `0001:000bfcc0`.
fn address(text: &str) -> Option<(u32, u64)> {
    let (section, offset) = text.split_once(':')?;
    Some((
        u32::from_str_radix(section, 16).ok()?,
        u64::from_str_radix(offset, 16).ok()?,
    ))
}

/// The crate of the symbol `name` by its v0 mangling, where a crate is `C`, an optional `s…_`
/// that tells two of one name apart, and its name after its length.
fn crate_of(name: &str) -> Option<&str> {
    let mut rest = &name[name.find("_R")?..];
    let mut standard = None;
    while let Some(at) = rest.find('C') {
        rest = &rest[at + 1..];
        let digits = match rest.strip_prefix('s').and_then(|r| r.split_once('_')) {
            Some((tag, after)) if tag.bytes().all(|b| b.is_ascii_alphanumeric()) => after,
            _ => rest,
        };
        let end = digits.bytes().take_while(u8::is_ascii_digit).count();
        let Ok(length) = digits[..end].parse::<usize>() else {
            continue;
        };
        let word = digits[end..].strip_prefix('_').unwrap_or(&digits[end..]);
        let Some(word) = word.get(..length) else {
            continue;
        };
        let named = word.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
            && word
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !named {
            continue;
        }
        if !STANDARD.contains(&word) {
            return Some(word);
        }
        standard = standard.or(Some(word));
    }
    standard
}

/// The row of the symbol `name` from the library and object `from`.
fn row_of<'a>(name: &'a str, from: &str) -> &'a str {
    let library = from.to_ascii_lowercase();
    crate_of(name).unwrap_or_else(|| {
        if C_RUNTIME.iter().any(|r| library.starts_with(r)) {
            RUNTIME
        } else {
            OTHER
        }
    })
}

/// What each crate takes in the program whose linker map is `map`, the largest first. The rows
/// sum to the sections of the file; memory that is only cleared (`.bss`) is not in it.
#[must_use]
pub fn by_crate(map: &str) -> Vec<Row> {
    // The start of a section, its length and whether it is code.
    let mut sections = Vec::new();
    let mut symbols = Vec::new();
    for line in map.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [at, second, third, rest @ ..] = words.as_slice() else {
            continue;
        };
        let Some(at) = address(at) else {
            continue;
        };
        if let Some(length) = second.strip_suffix('H') {
            if let Ok(length) = u64::from_str_radix(length, 16) {
                if !third.starts_with(".bss") {
                    sections.push((at, length, rest == ["CODE"]));
                }
                continue;
            }
        }
        symbols.push((at, row_of(second, rest.first().unwrap_or(&""))));
    }
    // Stable: of two names at one address the first of the map stays first.
    symbols.sort_by_key(|(at, _)| *at);
    symbols.dedup_by_key(|(at, _)| *at);

    let mut rows: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    for ((section, start), length, code) in sections {
        let end = start + length;
        let first = symbols.partition_point(|(at, _)| *at < (section, start));
        let inside = symbols[first..]
            .iter()
            .take_while(|((s, o), _)| *s == section && *o < end);
        let (mut from, mut owner) = (start, NO_SYMBOL);
        let ends = inside.map(|((_, o), name)| (*o, *name));
        for (at, next) in ends.chain([(end, NO_SYMBOL)]) {
            if at > from {
                let (in_code, in_data) = rows.entry(owner).or_default();
                *if code { in_code } else { in_data } += at - from;
            }
            (from, owner) = (at, next);
        }
    }
    let mut rows: Vec<Row> = rows
        .into_iter()
        .map(|(name, (code, data))| Row {
            name: name.to_owned(),
            code,
            data,
        })
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.total()));
    rows
}

/// `rows` as a Markdown table of the first `shown`, then the rest in one row and the sum.
#[must_use]
pub fn table(rows: &[Row], shown: usize) -> Vec<String> {
    let line = |name: &str, rows: &[Row]| {
        let code: u64 = rows.iter().map(|r| r.code).sum();
        let data: u64 = rows.iter().map(|r| r.data).sum();
        format!("| {name} | {code} | {data} | {} |", code + data)
    };
    let (first, rest) = rows.split_at(shown.min(rows.len()));
    let mut lines = vec![
        "| Crate | Code | Data | Total |".to_owned(),
        "|---|---|---|---|".to_owned(),
    ];
    lines.extend(
        first
            .iter()
            .map(|row| line(&format!("`{}`", row.name), std::slice::from_ref(row))),
    );
    if !rest.is_empty() {
        lines.push(line(&format!("{} more", rest.len()), rest));
    }
    lines.push(line("all", rows));
    lines
}
