//! Tests of the payload zip: the stored writer, the stored and deflate reader, and hostile zips
//! (names that leave the folder, duplicates, sizes that lie, overlapping entries, bombs).

use std::io::Cursor;

use atlas_core::fuzz::mutations;
use atlas_image::inflate::crc32;
use proptest::prelude::*;

use crate::test_support::rel;
use crate::{Method, ZipLimits, ZipReader, ZipWriter};

const EXPLORER: &[u8] = include_bytes!("../tests/fixtures/explorer.zip");

fn code<T>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.code().to_string(),
    }
}

/// The lines of the Explorer fixture's `docs/notes.txt`.
fn notes() -> Vec<u8> {
    use std::fmt::Write as _;
    let mut text = String::new();
    for line in 1..=200 {
        let _ = writeln!(
            text,
            "line {line} of a text that repeats so deflate has work to do"
        );
    }
    text.into_bytes()
}

/// A zip written by our writer from `(name, bytes)` pairs.
fn written(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new("test.zip", Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.add(&rel(name), &mut &bytes[..]).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn open(bytes: &[u8]) -> atlas_core::Result<ZipReader<Cursor<Vec<u8>>>> {
    ZipReader::open(
        "test.zip",
        Cursor::new(bytes.to_vec()),
        ZipLimits::default(),
    )
}

/// Every entry of `bytes`, extracted.
fn read_all(bytes: &[u8]) -> atlas_core::Result<Vec<(String, Vec<u8>)>> {
    let mut zip = open(bytes)?;
    let mut out = Vec::new();
    for index in 0..zip.entries().len() {
        let mut data = Vec::new();
        let entry = zip.extract(index, &mut data)?;
        assert_eq!(entry.size, data.len() as u64);
        assert_eq!(entry.sha256, atlas_history::sha256(&data));
        out.push((entry.path.as_str().to_owned(), data));
    }
    Ok(out)
}

/// One hand-made entry, for zips our writer refuses to make.
pub(crate) struct Raw {
    pub(crate) name: Vec<u8>,
    pub(crate) method: u16,
    pub(crate) flags: u16,
    pub(crate) data: Vec<u8>,
    pub(crate) crc: u32,
    pub(crate) size: u32,
    local_size: Option<u32>,
    local_name: Option<Vec<u8>>,
    offset: Option<u32>,
    /// The entry's comment in the central directory.
    comment: Vec<u8>,
    /// The local header leaves the CRC-32 and sizes at zero (they follow the data).
    local_zero: bool,
    /// Bytes after the data (a data descriptor).
    trailer: Vec<u8>,
}

impl Raw {
    pub(crate) fn stored(name: &str, data: &[u8]) -> Self {
        Self::named(name.as_bytes(), data)
    }

    fn named(name: &[u8], data: &[u8]) -> Self {
        Self {
            name: name.to_vec(),
            method: 0,
            flags: 0,
            data: data.to_vec(),
            crc: crc32(data),
            size: data.len() as u32,
            local_size: None,
            local_name: None,
            offset: None,
            comment: Vec::new(),
            local_zero: false,
            trailer: Vec::new(),
        }
    }

    fn local(&self) -> Vec<u8> {
        let name = self.local_name.as_ref().unwrap_or(&self.name);
        let (crc, compressed, size) = if self.local_zero {
            (0, 0, 0)
        } else {
            let size = self.local_size.unwrap_or(self.size);
            (self.crc, self.data.len() as u32, size)
        };
        let mut out = Vec::new();
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&self.flags.to_le_bytes());
        out.extend_from_slice(&self.method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0x21u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&compressed.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&self.data);
        out.extend_from_slice(&self.trailer);
        out
    }
}

/// A zip of hand-made entries; `end` may change the end record.
pub(crate) fn build_with(entries: &[Raw], end: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        let offset = entry.offset.unwrap_or_else(|| {
            let offset = out.len() as u32;
            out.extend_from_slice(&entry.local());
            offset
        });
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&entry.flags.to_le_bytes());
        central.extend_from_slice(&entry.method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x21u16.to_le_bytes());
        central.extend_from_slice(&entry.crc.to_le_bytes());
        central.extend_from_slice(&(entry.data.len() as u32).to_le_bytes());
        central.extend_from_slice(&entry.size.to_le_bytes());
        central.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&(entry.comment.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 8]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(&entry.name);
        central.extend_from_slice(&entry.comment);
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    let count = entries.len() as u16;
    let mut record = Vec::new();
    record.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    record.extend_from_slice(&[0; 4]);
    record.extend_from_slice(&count.to_le_bytes());
    record.extend_from_slice(&count.to_le_bytes());
    record.extend_from_slice(&(central.len() as u32).to_le_bytes());
    record.extend_from_slice(&start.to_le_bytes());
    record.extend_from_slice(&0u16.to_le_bytes());
    end(&mut record);
    out.extend_from_slice(&record);
    out
}

pub(crate) fn build(entries: &[Raw]) -> Vec<u8> {
    build_with(entries, |_| {})
}

/// The raw deflate data of the Explorer fixture's `docs/notes.txt` (its first entry).
pub(crate) fn notes_deflate() -> Vec<u8> {
    let field = |at: usize| u16::from_le_bytes([EXPLORER[at], EXPLORER[at + 1]]) as usize;
    let compressed = u32::from_le_bytes(EXPLORER[18..22].try_into().unwrap()) as usize;
    let start = 30 + field(26) + field(28);
    assert_eq!(&EXPLORER[30..30 + field(26)], b"docs/notes.txt");
    EXPLORER[start..start + compressed].to_vec()
}

#[test]
fn stored_zip_round_trips() {
    let big: Vec<u8> = (0..200_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let files: [(&str, &[u8]); 4] = [
        ("hub/atlas-hub.exe", &big),
        ("empty.txt", b""),
        ("docs/a/b/notes.txt", b"notes"),
        ("caf\u{e9}.txt", b"accent"), // lang-ignore
    ];
    let bytes = written(&files);
    let read = read_all(&bytes).unwrap();
    let expected: Vec<(String, Vec<u8>)> = files
        .iter()
        .map(|(name, data)| ((*name).to_owned(), data.to_vec()))
        .collect();
    assert_eq!(read, expected);
    let zip = open(&bytes).unwrap();
    assert!(zip
        .entries()
        .iter()
        .all(|entry| entry.method == Method::Stored));
    // Same files, same bytes: no clock or machine in the zip.
    assert_eq!(written(&files), bytes);
}

#[test]
fn explorer_zip_reads() {
    let read = read_all(EXPLORER).unwrap();
    let names: Vec<&str> = read.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["docs/notes.txt", "empty.bin", "hello.txt"]);
    assert_eq!(read[0].1, notes());
    assert_eq!(read[1].1, b"");
    assert_eq!(read[2].1, b"hello from the explorer fixture\n");
    let zip = open(EXPLORER).unwrap();
    let methods: Vec<Method> = zip.entries().iter().map(|entry| entry.method).collect();
    assert_eq!(methods, [Method::Deflate, Method::Stored, Method::Stored]);
    assert_eq!(zip.find("hello.txt"), Some(2));
    assert_eq!(zip.find("missing.txt"), None);
}

#[test]
fn entry_outside_the_folder_is_refused() {
    for name in [
        "../evil.txt",
        "a/../../evil.txt",
        "/evil.txt",
        "C:/evil.txt",
        "C:evil.txt",
        "a\\..\\..\\evil.txt",
        "\\\\server\\share\\evil.txt",
        "a//b.txt",
        "./a.txt",
        "",
    ] {
        let bytes = build(&[Raw::stored(name, b"x")]);
        assert_eq!(code(open(&bytes)), "ATL-INSTALL-0002", "{name:?}");
    }
    for name in ["con", "docs/NUL.txt", "Com1.dll", "lpt9", "aux.tar.gz"] {
        let bytes = build(&[Raw::stored(name, b"x")]);
        assert_eq!(code(open(&bytes)), "ATL-INSTALL-0009", "{name:?}");
    }
    // Plain names that only look like devices are fine.
    let bytes = build(&[Raw::stored("console.txt", b"x"), Raw::stored("com10", b"y")]);
    assert_eq!(code(open(&bytes)), "ok");
}

#[test]
fn duplicate_names_are_refused() {
    let twice = build(&[Raw::stored("a.txt", b"1"), Raw::stored("a.txt", b"2")]);
    assert_eq!(code(open(&twice)), "ATL-INSTALL-0009");
    let case = build(&[
        Raw::stored("Docs/A.txt", b"1"),
        Raw::stored("docs/a.txt", b"2"),
    ]);
    assert_eq!(code(open(&case)), "ATL-INSTALL-0009");
    let file_and_folder = build(&[Raw::stored("a", b"1"), Raw::stored("A/b.txt", b"2")]);
    assert_eq!(code(open(&file_and_folder)), "ATL-INSTALL-0009");
    let folder_first = build(&[Raw::stored("a/b.txt", b"1"), Raw::stored("a", b"2")]);
    assert_eq!(code(open(&folder_first)), "ATL-INSTALL-0009");
    // A folder entry of Explorer or another tool is fine, and is not a file.
    let folder = build(&[Raw::stored("a/", b""), Raw::stored("a/b.txt", b"2")]);
    let zip = open(&folder).unwrap();
    assert_eq!(zip.entries().len(), 1);
    assert_eq!(zip.entries()[0].name.as_str(), "a/b.txt");
    let folder_with_data = build(&[Raw::stored("a/", b"data")]);
    assert_eq!(code(open(&folder_with_data)), "ATL-INSTALL-0008");
}

#[test]
fn writer_refuses_a_duplicate_name() {
    let mut zip = ZipWriter::new("test.zip", Cursor::new(Vec::new()));
    zip.add(&rel("a/b.txt"), &mut &b"1"[..]).unwrap();
    assert_eq!(
        code(zip.add(&rel("A/B.TXT"), &mut &b"2"[..])),
        "ATL-INSTALL-0009"
    );
    assert_eq!(code(zip.add(&rel("a"), &mut &b"3"[..])), "ATL-INSTALL-0009");
    assert_eq!(
        code(zip.add(&rel("con"), &mut &b"4"[..])),
        "ATL-INSTALL-0009"
    );
    let bytes = zip.finish().unwrap().into_inner();
    assert_eq!(read_all(&bytes).unwrap().len(), 1);
}

#[test]
fn sizes_that_lie_are_refused() {
    // A stored entry whose two sizes differ.
    let mut stored = Raw::stored("a.txt", b"hello");
    stored.size = 3;
    assert_eq!(code(open(&build(&[stored]))), "ATL-INSTALL-0008");
    // The local header disagrees with the central directory.
    let mut local = Raw::stored("a.txt", b"hello");
    local.local_size = Some(4);
    assert_eq!(code(open(&build(&[local]))), "ATL-INSTALL-0008");
    let mut renamed = Raw::stored("a.txt", b"hello");
    renamed.local_name = Some(b"b.txt".to_vec());
    assert_eq!(code(open(&build(&[renamed]))), "ATL-INSTALL-0008");
    // The central directory says more entries than it holds, or starts past the end.
    let more = build_with(&[Raw::stored("a.txt", b"1")], |end| {
        end[8..12].copy_from_slice(&[2, 0, 2, 0]);
    });
    assert_eq!(code(open(&more)), "ATL-INSTALL-0008");
    let past = build_with(&[Raw::stored("a.txt", b"1")], |end| {
        end[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    });
    assert_eq!(code(open(&past)), "ATL-INSTALL-0008");
    // An entry whose data would run into the central directory.
    let mut bytes = build(&[Raw::stored("a.txt", b"hello")]);
    let central = 30 + 5 + 5;
    bytes[central + 20..central + 28].copy_from_slice(&[11, 0, 0, 0, 11, 0, 0, 0]);
    assert_eq!(code(open(&bytes)), "ATL-INSTALL-0008");
    // Not a zip at all, and a cut one.
    assert_eq!(code(open(b"")), "ATL-INSTALL-0008");
    assert_eq!(code(open(b"PK\x03\x04 not a zip")), "ATL-INSTALL-0008");
    let whole = written(&[("a.txt", b"hello")]);
    assert_eq!(code(open(&whole[..whole.len() - 1])), "ATL-INSTALL-0008");
}

#[test]
fn overlapping_entries_are_refused() {
    // The second entry's local record lies inside the first entry's data.
    let inner = Raw::stored("b.txt", b"inner");
    let outer = Raw::stored("a.txt", &inner.local());
    let mut second = Raw::stored("b.txt", b"inner");
    second.offset = Some(30 + 5);
    assert_eq!(code(open(&build(&[outer, second]))), "ATL-INSTALL-0008");
    // Two names for one record.
    let first = Raw::stored("a.txt", b"same");
    let mut again = Raw::stored("a.txt", b"same");
    again.name = b"c.txt".to_vec();
    again.local_name = Some(b"a.txt".to_vec());
    again.offset = Some(0);
    assert_eq!(code(open(&build(&[first, again]))), "ATL-INSTALL-0008");
}

#[test]
fn bomb_is_refused_before_inflating() {
    let data = notes_deflate();
    let mut honest = Raw::stored("notes.txt", &data);
    honest.method = 8;
    honest.size = notes().len() as u32;
    honest.crc = crc32(&notes());
    let limits = ZipLimits {
        max_inflated: 1000,
        ..ZipLimits::default()
    };
    let bytes = build(&[honest]);
    let small = ZipReader::open("test.zip", Cursor::new(bytes.clone()), limits);
    assert_eq!(code(small), "ATL-INSTALL-0011");
    assert_eq!(read_all(&bytes).unwrap()[0].1, notes());
    // The total of all entries is capped too.
    let limits = ZipLimits {
        max_total: 10,
        ..ZipLimits::default()
    };
    let two = build(&[
        Raw::stored("a.txt", b"123456"),
        Raw::stored("b.txt", b"123456"),
    ]);
    let total = ZipReader::open("test.zip", Cursor::new(two), limits);
    assert_eq!(code(total), "ATL-INSTALL-0011");
    // An entry that says it is small and inflates to more stops at its size.
    let mut liar = Raw::stored("notes.txt", &data);
    liar.method = 8;
    liar.size = 100;
    let bytes = build(&[liar]);
    let mut zip = open(&bytes).unwrap();
    let mut out = Vec::new();
    let error = zip.extract(0, &mut out).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0010");
    assert!(error.to_string().contains("notes.txt"), "{error}");
    assert!(out.len() <= 100);
    // A declared size that is larger than what the data gives.
    let mut short = Raw::stored("notes.txt", &data);
    short.method = 8;
    short.size = notes().len() as u32 + 1;
    short.crc = crc32(&notes());
    let mut zip = open(&build(&[short])).unwrap();
    assert_eq!(code(zip.extract(0, &mut Vec::new())), "ATL-INSTALL-0010");
}

#[test]
fn changed_stored_byte_names_the_entry() {
    let mut bytes = written(&[("bin/tool.exe", b"original data"), ("b.txt", b"b")]);
    let at = bytes
        .windows(13)
        .position(|window| window == b"original data")
        .unwrap();
    bytes[at + 3] ^= 0x20;
    let mut zip = open(&bytes).unwrap();
    let error = zip.extract(0, &mut Vec::new()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0010");
    assert!(error.to_string().contains("bin/tool.exe"), "{error}");
    assert_eq!(code(zip.extract(1, &mut Vec::new())), "ok");
}

#[test]
fn unsupported_entries_are_refused() {
    let mut encrypted = Raw::stored("a.txt", b"x");
    encrypted.flags = 1;
    assert_eq!(code(open(&build(&[encrypted]))), "ATL-INSTALL-0009");
    let mut bzip = Raw::stored("a.txt", b"x");
    bzip.method = 12;
    assert_eq!(code(open(&build(&[bzip]))), "ATL-INSTALL-0009");
    // A name that is not ASCII needs the UTF-8 flag, and valid UTF-8 with it.
    let latin = build(&[Raw::named(b"caf\xe9.txt", b"x")]);
    assert_eq!(code(open(&latin)), "ATL-INSTALL-0009");
    let mut broken = Raw::named(b"caf\xe9.txt", b"x");
    broken.flags = 1 << 11;
    assert_eq!(code(open(&build(&[broken]))), "ATL-INSTALL-0009");
    // Zip64 and archives over several disks are not read.
    let zip64 = build_with(&[Raw::stored("a.txt", b"1")], |end| {
        end[8..12].copy_from_slice(&[0xff; 4]);
    });
    assert_eq!(code(open(&zip64)), "ATL-INSTALL-0008");
    let disks = build_with(&[Raw::stored("a.txt", b"1")], |end| {
        end[4..6].copy_from_slice(&1u16.to_le_bytes());
    });
    assert_eq!(code(open(&disks)), "ATL-INSTALL-0008");
}

#[test]
fn end_record_with_a_comment_is_found() {
    let mut bytes = build_with(&[Raw::stored("a.txt", b"1")], |end| {
        end[20..22].copy_from_slice(&7u16.to_le_bytes());
    });
    bytes.extend_from_slice(b"comment");
    assert_eq!(read_all(&bytes).unwrap()[0].1, b"1");
    // A comment length that does not reach the end is not an end record.
    bytes.push(0);
    assert_eq!(code(open(&bytes)), "ATL-INSTALL-0008");
}

#[test]
fn mutated_zips_never_panic() {
    let valid = written(&[("a/b.txt", b"hello"), ("c.bin", &[0u8; 300])]);
    for sample in [valid.as_slice(), EXPLORER] {
        for bytes in mutations(sample, 400) {
            if let Ok(mut zip) = open(&bytes) {
                for index in 0..zip.entries().len() {
                    let mut out = Vec::new();
                    if let Ok(entry) = zip.extract(index, &mut out) {
                        assert_eq!(entry.size, out.len() as u64);
                    }
                }
            }
        }
    }
}

fn message<T>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.to_string(),
    }
}

#[test]
fn sizes_after_the_data_are_read() {
    // Bit 3: the local header leaves the CRC-32 and sizes at zero; a descriptor follows the data.
    let mut entry = Raw::stored("a.txt", b"hello");
    entry.flags = 1 << 3;
    entry.local_zero = true;
    entry.trailer = [0x0807_4b50, entry.crc, 5, 5]
        .iter()
        .flat_map(|field: &u32| field.to_le_bytes())
        .collect();
    assert_eq!(read_all(&build(&[entry])).unwrap()[0].1, b"hello");
    // Without the bit, zero sizes in the local header disagree.
    let mut plain = Raw::stored("a.txt", b"hello");
    plain.local_zero = true;
    assert_eq!(code(open(&build(&[plain]))), "ATL-INSTALL-0008");
}

#[test]
fn entry_comments_are_skipped() {
    let mut first = Raw::stored("a.txt", b"1");
    first.comment = b"a comment".to_vec();
    let bytes = build(&[first, Raw::stored("b.txt", b"2")]);
    let names: Vec<String> = read_all(&bytes)
        .unwrap()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, ["a.txt", "b.txt"]);
}

#[test]
fn folder_entries_are_checked() {
    let folder_then_file = build(&[Raw::stored("a/", b""), Raw::stored("A", b"2")]);
    assert_eq!(code(open(&folder_then_file)), "ATL-INSTALL-0009");
    let file_then_folder = build(&[Raw::stored("a", b"1"), Raw::stored("a/b/", b"")]);
    assert_eq!(code(open(&file_then_folder)), "ATL-INSTALL-0009");
    // A folder entry whose size alone, or compressed size alone, is not zero.
    let mut sized = Raw::stored("a/", b"");
    sized.size = 4;
    assert_eq!(code(open(&build(&[sized]))), "ATL-INSTALL-0008");
    let mut packed = Raw::stored("a/", b"data");
    packed.size = 0;
    assert_eq!(code(open(&build(&[packed]))), "ATL-INSTALL-0008");
}

#[test]
fn end_record_fields_are_checked_one_by_one() {
    let one = || [Raw::stored("a.txt", b"1")];
    for (at, value) in [(8, [0xff, 0xff]), (10, [0xff, 0xff])] {
        let bytes = build_with(&one(), |end| end[at..at + 2].copy_from_slice(&value));
        assert!(message(open(&bytes)).contains("zip64"), "{at}");
    }
    for at in [12, 16] {
        let bytes = build_with(&one(), |end| end[at..at + 4].copy_from_slice(&[0xff; 4]));
        assert!(message(open(&bytes)).contains("zip64"), "{at}");
    }
    for (at, value) in [(6, 1u16), (8, 2u16)] {
        let bytes = build_with(&one(), |end| {
            end[at..at + 2].copy_from_slice(&value.to_le_bytes());
        });
        assert!(message(open(&bytes)).contains("several disks"), "{at}");
    }
    // A central directory one byte longer than the space before the end record.
    let longer = build_with(&one(), |end| {
        let size = u32::from_le_bytes(end[12..16].try_into().unwrap());
        end[12..16].copy_from_slice(&(size + 1).to_le_bytes());
    });
    assert!(message(open(&longer)).contains("lies outside"));
    let past = build_with(&one(), |end| {
        end[16..20].copy_from_slice(&0x7fff_0000u32.to_le_bytes());
    });
    assert!(message(open(&past)).contains("lies outside"));
}

#[test]
fn limits_hold_at_their_edges() {
    let data = notes_deflate();
    let size = notes().len() as u64;
    let deflated = || {
        let mut entry = Raw::stored("notes.txt", &data);
        entry.method = 8;
        entry.size = size as u32;
        entry.crc = crc32(&notes());
        build(&[entry])
    };
    let with = |limits: ZipLimits, bytes: Vec<u8>| {
        code(ZipReader::open("test.zip", Cursor::new(bytes), limits))
    };
    let base = ZipLimits::default();
    let entry = |max_entry| ZipLimits { max_entry, ..base };
    let inflated = |max_inflated| ZipLimits {
        max_inflated,
        ..base
    };
    let total = |max_total| ZipLimits { max_total, ..base };
    assert_eq!(with(entry(size), deflated()), "ok");
    assert_eq!(with(entry(size - 1), deflated()), "ATL-INSTALL-0011");
    assert_eq!(with(inflated(size), deflated()), "ok");
    assert_eq!(with(inflated(size - 1), deflated()), "ATL-INSTALL-0011");
    assert_eq!(with(total(size), deflated()), "ok");
    assert_eq!(with(total(size - 1), deflated()), "ATL-INSTALL-0011");
    // A deflated entry whose compressed data alone passes the limit.
    let mut small = Raw::stored("notes.txt", &data);
    small.method = 8;
    small.size = 100;
    let compressed = data.len() as u64;
    let bytes = build(&[small]);
    assert_eq!(with(inflated(compressed), bytes.clone()), "ok");
    assert_eq!(with(inflated(compressed - 1), bytes), "ATL-INSTALL-0011");
}

/// Reads and seeks as told: fails every read, or is interrupted once before reading `data`.
struct Flaky {
    data: Cursor<Vec<u8>>,
    broken: bool,
    interrupted: bool,
}

impl std::io::Read for Flaky {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.broken {
            return Err(std::io::Error::other("the disk is gone"));
        }
        if self.interrupted {
            self.interrupted = false;
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        self.data.read(buffer)
    }
}

impl std::io::Seek for Flaky {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.data.seek(to)
    }
}

fn flaky(data: &[u8], broken: bool, interrupted: bool) -> Flaky {
    Flaky {
        data: Cursor::new(data.to_vec()),
        broken,
        interrupted,
    }
}

#[test]
fn read_errors_are_the_machines() {
    let bytes = written(&[("a.txt", b"hello")]);
    let broken = ZipReader::open("test.zip", flaky(&bytes, true, false), ZipLimits::default());
    assert_eq!(code(broken), "ATL-INSTALL-0007");
    let mut zip = ZipWriter::new("test.zip", Cursor::new(Vec::new()));
    let source = zip.add(&rel("a.txt"), &mut flaky(b"hello", true, false));
    assert_eq!(code(source), "ATL-INSTALL-0007");
    let mut zip = ZipWriter::new("test.zip", Cursor::new(Vec::new()));
    zip.add(&rel("a.txt"), &mut flaky(b"hello", false, true))
        .unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    assert_eq!(read_all(&bytes).unwrap()[0].1, b"hello");
}

/// An output that keeps only its position, to write near the 4 GiB a zip without zip64 holds.
struct Far(u64);

impl std::io::Write for Far {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.0 += buffer.len() as u64;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl std::io::Seek for Far {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        if let std::io::SeekFrom::Start(at) = to {
            self.0 = at;
        }
        Ok(self.0)
    }
}

#[test]
fn writer_stops_at_four_gibibytes() {
    const LAST: u64 = 0xffff_fffe;
    // 35 bytes of header and 10 of data end exactly at the last byte a zip can point to.
    let mut zip = ZipWriter::new("test.zip", Far(LAST - 45));
    zip.add(&rel("a.txt"), &mut &[7u8; 10][..]).unwrap();
    let mut zip = ZipWriter::new("test.zip", Far(LAST - 44));
    assert_eq!(
        code(zip.add(&rel("a.txt"), &mut &[7u8; 10][..])),
        "ATL-INSTALL-0011"
    );
    let mut zip = ZipWriter::new("test.zip", Far(LAST - 34));
    assert_eq!(
        code(zip.add(&rel("a.txt"), &mut &b""[..])),
        "ATL-INSTALL-0011"
    );
    let mut zip = ZipWriter::new("test.zip", Far(LAST - 35));
    zip.add(&rel("a.txt"), &mut &b""[..]).unwrap();
    // The central directory (51 bytes for `a.txt`) must end there too.
    let mut zip = ZipWriter::new("test.zip", Far(LAST - 35 - 51));
    zip.add(&rel("a.txt"), &mut &b""[..]).unwrap();
    assert_eq!(code(zip.finish()), "ok");
    let mut zip = ZipWriter::new("test.zip", Far(LAST - 35 - 50));
    zip.add(&rel("a.txt"), &mut &b""[..]).unwrap();
    assert_eq!(code(zip.finish()), "ATL-INSTALL-0011");
}

fn plain_name() -> impl Strategy<Value = String> {
    proptest::collection::vec("[a-z0-9_-]{1,8}(\\.[a-z]{1,3})?", 1..4)
        .prop_map(|parts| parts.join("/"))
}

proptest! {
    /// `atlas-image`'s CRC-32 streamed in any split gives the one-shot value (its check value is
    /// in `atlas-image`'s PNG tests; this property lives here because the antivirus quarantined
    /// `atlas-image`'s test executable that held it).
    #[test]
    fn crc32_streams_in_any_split(bytes in proptest::collection::vec(any::<u8>(), 0..600), cut in 0usize..600) {
        let cut = cut.min(bytes.len());
        let mut crc = atlas_image::inflate::Crc32::new();
        crc.update(&bytes[..cut]);
        crc.update(&bytes[cut..]);
        prop_assert_eq!(crc.finish(), crc32(&bytes));
    }

    /// Fuzz-lite: any bytes open as a zip or fail with a coded error, and every entry extracts or
    /// fails with one.
    #[test]
    fn random_zip_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        let mut tail = bytes.clone();
        tail.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        tail.extend_from_slice(&[0; 18]);
        for input in [bytes, tail] {
            if let Ok(mut zip) = open(&input) {
                for index in 0..zip.entries().len() {
                    let _ = zip.extract(index, &mut Vec::new());
                }
            }
        }
    }

    /// Whatever plain files are written read back the same, in order.
    #[test]
    fn any_files_round_trip(files in proptest::collection::btree_map(plain_name(), proptest::collection::vec(any::<u8>(), 0..200), 0..6)) {
        let mut zip = ZipWriter::new("test.zip", Cursor::new(Vec::new()));
        let mut expected = Vec::new();
        for (name, data) in &files {
            if zip.add(&rel(name), &mut &data[..]).is_ok() {
                expected.push((name.clone(), data.clone()));
            }
        }
        let bytes = zip.finish().unwrap().into_inner();
        prop_assert_eq!(read_all(&bytes).unwrap(), expected);
    }
}
