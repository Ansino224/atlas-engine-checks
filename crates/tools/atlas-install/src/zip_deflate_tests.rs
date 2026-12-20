//! Tests of deflated entries: read back by the own reader and by Windows' `tar`, the same bytes
//! with any number of threads, and zip64 where a size or place needs it.

use std::io::{Cursor, Read, Seek, SeekFrom, Write};

use atlas_jobs::JobSystem;

use super::{header, Record, DEFLATE, LOCAL_SIG};
use crate::test_support::rel;
use crate::zip::CENTRAL_SIG;
use crate::{Method, Packed, ZipLimits, ZipReader, ZipWriter};

/// A fixed generator (SplitMix64): the same bytes on every machine.
fn random(seed: u64, count: usize) -> Vec<u8> {
    let mut state = seed;
    let mut out = Vec::with_capacity(count + 8);
    while out.len() < count {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        out.extend_from_slice(&(z ^ (z >> 31)).to_le_bytes());
    }
    out.truncate(count);
    out
}

fn text(count: usize) -> Vec<u8> {
    (0..)
        .flat_map(|line: u32| format!("line {line} of {}\n", line * 7 % 100).into_bytes())
        .take(count)
        .collect()
}

/// Files of every kind a game ships: nothing, one byte, text, noise, both, runs, a name that is
/// not ASCII, a folder, and one longer than a piece.
fn files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("empty.txt", Vec::new()),
        ("one.bin", vec![7]),
        ("docs/a/notes.txt", text(90_000)),
        ("noise.bin", random(1, 200_000)),
        ("mixed.bin", [text(50_000), random(2, 50_000)].concat()),
        ("zeros.bin", vec![0; 3_000_000]),
        ("caf\u{e9}/\u{65e5}\u{672c}.txt", text(5_000)), // lang-ignore
        (
            "big.txt",
            [text(1_500_000), random(3, 1_200_000), text(700_000)].concat(),
        ),
    ]
}

fn zipped(files: &[(&str, Vec<u8>)], threads: usize) -> (Vec<u8>, Vec<Packed>) {
    let jobs = JobSystem::new(threads).unwrap();
    let mut zip = ZipWriter::new("test.zip", Cursor::new(Vec::new()));
    let packed = files
        .iter()
        .map(|(name, data)| {
            zip.add_deflated(&rel(name), &mut Cursor::new(data), &jobs)
                .unwrap()
        })
        .collect();
    (zip.finish().unwrap().into_inner(), packed)
}

#[test]
fn deflated_zip_round_trips() {
    let files = files();
    let (bytes, packed) = zipped(&files, 2);
    let mut zip = ZipReader::open("test.zip", Cursor::new(&bytes), ZipLimits::default()).unwrap();
    assert_eq!(zip.entries().len(), files.len());
    for (index, (name, data)) in files.iter().enumerate() {
        assert_eq!(zip.entries()[index].name.as_str(), *name);
        assert_eq!(zip.entries()[index].method, packed[index].method, "{name}");
        assert_eq!(packed[index].size, data.len() as u64, "{name}");
        let mut read = Vec::new();
        zip.extract(index, &mut read).unwrap();
        assert!(read == *data, "{name}");
    }
    let total: usize = files.iter().map(|(_, data)| data.len()).sum();
    assert!(bytes.len() * 3 < total, "{} of {total}", bytes.len());
}

#[test]
fn a_file_that_does_not_shrink_is_stored() {
    let files = files();
    let (bytes, packed) = zipped(&files, 1);
    for ((name, data), packed) in files.iter().zip(&packed) {
        let stored = matches!(*name, "empty.txt" | "one.bin" | "noise.bin");
        assert_eq!(packed.method == Method::Stored, stored, "{name}");
        if stored {
            assert_eq!(packed.packed, data.len() as u64, "{name}");
        } else {
            assert!(packed.packed < data.len() as u64, "{name}");
        }
    }
    // Stored last: nothing of the try is left behind it.
    let noise = [("noise.bin", random(4, 3_000_000))];
    let (bytes_last, _) = zipped(&noise, 1);
    assert_eq!(bytes_last.len(), 3_000_000 + (30 + 9) + (46 + 9) + 22);
    assert!(!bytes.is_empty());
}

#[test]
fn any_number_of_threads_gives_the_same_bytes() {
    let files = files();
    let one = zipped(&files, 1).0;
    for threads in [2, 3, 8] {
        assert!(zipped(&files, threads).0 == one, "{threads} threads");
    }
}

/// A game's executable is longer than what is read at once, which one thread does in parts of
/// four pieces and eight threads in one.
#[test]
fn a_file_longer_than_one_reading_is_one_stream() {
    let data = [text(5_000_000), random(5, 300_000), text(5_000_000)].concat();
    let files = [("game.exe", data)];
    let (one, packed) = zipped(&files, 1);
    assert!(zipped(&files, 8).0 == one, "8 threads");
    let stream = atlas_image::deflate::deflate(&files[0].1);
    assert_eq!(packed[0].packed, stream.len() as u64);
    let start = 30 + "game.exe".len();
    assert!(one[start..].starts_with(&stream));
    let mut zip = ZipReader::open("test.zip", Cursor::new(&one), ZipLimits::default()).unwrap();
    let mut read = Vec::new();
    zip.extract(0, &mut read).unwrap();
    assert!(read == files[0].1, "the file is not what was read");
}

/// The fields of a header at the last value 32 bits hold and at the first they do not.
#[test]
fn a_size_has_its_zip64_field_from_the_first_that_needs_it() {
    let last = u64::from(u32::MAX) - 1;
    let record = |size, offset| Record {
        method: DEFLATE,
        crc: 7,
        compressed: 9,
        size,
        offset,
    };
    for signature in [LOCAL_SIG, CENTRAL_SIG] {
        let plain = header(signature, "a", &record(last, last));
        let fixed = if signature == LOCAL_SIG { 30 } else { 46 };
        assert_eq!(plain.len(), fixed + 1);
    }
    // A local header says both sizes or none; where it stands is not in it.
    assert_eq!(header(LOCAL_SIG, "a", &record(1, last + 1)).len(), 31);
    let local = header(LOCAL_SIG, "a", &record(last + 1, 0));
    assert_eq!(
        (u32_at(&local, 18), u32_at(&local, 22)),
        (u32::MAX, u32::MAX)
    );
    assert_eq!((u16_at(&local, 28), local.len()), (20, 31 + 20));
    assert_eq!((u16_at(&local, 31), u16_at(&local, 33)), (1, 16));
    assert_eq!((u64_at(&local, 35), u64_at(&local, 43)), (last + 1, 9));
    // A central record says only what does not fit: here the size, then the place.
    let central = header(CENTRAL_SIG, "a", &record(last + 1, last + 2));
    assert_eq!((u32_at(&central, 20), u32_at(&central, 24)), (9, u32::MAX));
    assert_eq!((u16_at(&central, 30), u32_at(&central, 42)), (20, u32::MAX));
    assert_eq!(
        (u64_at(&central, 51), u64_at(&central, 59)),
        (last + 1, last + 2)
    );
}

#[test]
fn stored_and_deflated_entries_share_a_zip() {
    let jobs = JobSystem::new(1).unwrap();
    let mut zip = ZipWriter::new("test.zip", Cursor::new(Vec::new()));
    zip.add(&rel("a.txt"), &mut &b"stored"[..]).unwrap();
    let data = text(4_000);
    zip.add_deflated(&rel("b.txt"), &mut Cursor::new(&data), &jobs)
        .unwrap();
    let again = zip.add_deflated(&rel("B.TXT"), &mut Cursor::new(&data), &jobs);
    assert_eq!(again.unwrap_err().code().to_string(), "ATL-INSTALL-0009");
    let bytes = zip.finish().unwrap().into_inner();
    let mut zip = ZipReader::open("test.zip", Cursor::new(&bytes), ZipLimits::default()).unwrap();
    let methods: Vec<Method> = zip.entries().iter().map(|e| e.method).collect();
    assert_eq!(methods, [Method::Stored, Method::Deflate]);
    let mut read = Vec::new();
    zip.extract(1, &mut read).unwrap();
    assert_eq!(read, data);
}

/// A source whose reads fail after `good` bytes.
struct Failing {
    data: Cursor<Vec<u8>>,
    good: u64,
}

impl Read for Failing {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.data.position() >= self.good {
            return Err(std::io::Error::other("the disk is gone"));
        }
        // In parts, as a disk gives them.
        let part = buffer.len().min(10_000);
        self.data.read(&mut buffer[..part])
    }
}

impl Seek for Failing {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.data.seek(to)
    }
}

#[test]
fn a_source_that_cannot_be_read_is_named() {
    let jobs = JobSystem::new(1).unwrap();
    let mut zip = ZipWriter::new("test.zip", Cursor::new(Vec::new()));
    let mut source = Failing {
        data: Cursor::new(text(3_000_000)),
        good: 1_000_000,
    };
    let error = zip
        .add_deflated(&rel("a.txt"), &mut source, &jobs)
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0007");
    assert!(error.to_string().contains("a.txt"), "{error}");
}

/// An output whose first byte is at `base`: what a zip is after that many bytes.
struct Far {
    base: u64,
    data: Cursor<Vec<u8>>,
}

impl Write for Far {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.data.write(buffer)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Seek for Far {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let to = match to {
            SeekFrom::Start(at) => SeekFrom::Start(at - self.base),
            other => other,
        };
        Ok(self.data.seek(to)? + self.base)
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

#[test]
fn a_zip_past_four_gibibytes_says_its_places_in_zip64() {
    let base = 5 << 30;
    let jobs = JobSystem::new(1).unwrap();
    let far = Far {
        base,
        data: Cursor::new(Vec::new()),
    };
    let mut zip = ZipWriter::new("test.zip", far);
    zip.add_deflated(&rel("a.txt"), &mut Cursor::new(text(1_000)), &jobs)
        .unwrap();
    let bytes = zip.finish().unwrap().data.into_inner();
    // APPNOTE 4.3.14 to 4.3.16: the zip64 end record (56), its locator (20), the end record (22).
    let end = bytes.len() - 22;
    let (record, locator) = (end - 76, end - 20);
    assert_eq!(u32_at(&bytes, end), 0x0605_4b50);
    assert_eq!(u16_at(&bytes, end + 10), 1);
    assert_eq!(u32_at(&bytes, end + 16), u32::MAX);
    assert_eq!(u32_at(&bytes, locator), 0x0706_4b50);
    assert_eq!(u64_at(&bytes, locator + 8), base + record as u64);
    assert_eq!(u32_at(&bytes, locator + 16), 1);
    assert_eq!(u32_at(&bytes, record), 0x0606_4b50);
    assert_eq!(u64_at(&bytes, record + 4), 44);
    assert_eq!(u64_at(&bytes, record + 24), 1);
    assert_eq!(u64_at(&bytes, record + 32), 1);
    let central = (u64_at(&bytes, record + 48) - base) as usize;
    assert_eq!(u64_at(&bytes, record + 40), (record - central) as u64);
    // The central record: the sizes fit, the place does not and is in the extra field.
    assert_eq!(u32_at(&bytes, central), 0x0201_4b50);
    assert_eq!(u16_at(&bytes, central + 6), 45);
    assert_eq!(u32_at(&bytes, central + 24), 1_000);
    assert_eq!(u16_at(&bytes, central + 30), 12);
    assert_eq!(u32_at(&bytes, central + 42), u32::MAX);
    let extra = central + 46 + 5;
    assert_eq!((u16_at(&bytes, extra), u16_at(&bytes, extra + 2)), (1, 8));
    assert_eq!(u64_at(&bytes, extra + 4), base);
    assert_eq!(extra + 12, record);
}

#[test]
fn more_files_than_sixteen_bits_count_are_written() {
    let jobs = JobSystem::new(1).unwrap();
    let mut zip = ZipWriter::new("test.zip", Cursor::new(Vec::new()));
    for index in 0..65_536 {
        zip.add_deflated(&rel(&format!("f/{index}")), &mut Cursor::new(b"x"), &jobs)
            .unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let end = bytes.len() - 22;
    assert_eq!(u16_at(&bytes, end + 10), u16::MAX);
    assert_eq!(u64_at(&bytes, end - 76 + 32), 65_536);
}

/// Windows' own `tar.exe` (libarchive), which shares no line with ours. Without the name that is
/// not ASCII: `tar.exe` turns names into the system's code page, which may lack the letters.
#[cfg(windows)]
#[test]
fn windows_tar_reads_a_deflated_zip() {
    let folder = crate::test_support::TempDir::new("deflated-zip");
    let mut files = files();
    files.retain(|(name, _)| name.is_ascii());
    let path = folder.path().join("game.zip");
    std::fs::write(&path, zipped(&files, 4).0).unwrap();
    let tar =
        std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/tar.exe");
    let output = std::process::Command::new(tar)
        .args(["-xf", "game.zip"])
        .current_dir(folder.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    for (name, data) in &files {
        assert!(
            std::fs::read(folder.path().join(name)).unwrap() == *data,
            "{name}"
        );
    }
}
