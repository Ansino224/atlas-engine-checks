//! Tests of the one-file setup's layout (INS-6 writes it, INS-7 reads it): the executable, then
//! the payload, then a trailer with the payload's length and SHA-256; a trailer of another kind or
//! version is not a setup.

use std::io::{Cursor, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use crate::progress::Meter;
use crate::test_support::TempDir;
use crate::{write_setup, SetupPayload, SetupTrailer, SETUP_MAGIC, SETUP_VERSION, TRAILER_LEN};

const EXE: &[u8] = b"MZ stub";
const PAYLOAD: &[u8] = b"PK payload";

fn setup() -> (Vec<u8>, SetupTrailer) {
    let mut out = Vec::new();
    let trailer = write_setup(
        &mut Cursor::new(EXE),
        &mut Cursor::new(PAYLOAD),
        &mut out,
        Path::new("AtlasSetup-test.exe"),
    )
    .unwrap();
    (out, trailer)
}

#[test]
fn setup_is_the_exe_then_the_payload_then_the_trailer() {
    let (bytes, trailer) = setup();
    assert_eq!(bytes.len(), EXE.len() + PAYLOAD.len() + TRAILER_LEN);
    assert_eq!(&bytes[..EXE.len()], EXE);
    assert_eq!(&bytes[EXE.len()..EXE.len() + PAYLOAD.len()], PAYLOAD);
    assert_eq!(trailer.length, PAYLOAD.len() as u64);
    assert_eq!(trailer.sha256, atlas_history::sha256(PAYLOAD));
    let tail = &bytes[bytes.len() - TRAILER_LEN..];
    assert_eq!(tail, trailer.to_bytes());
    assert_eq!(&tail[..8], (PAYLOAD.len() as u64).to_le_bytes());
    assert_eq!(&tail[8..40], atlas_history::sha256(PAYLOAD));
    assert_eq!(&tail[40..44], SETUP_VERSION.to_le_bytes());
    assert_eq!(&tail[44..], SETUP_MAGIC);
}

#[test]
fn trailer_reads_back_and_refuses_another_kind() {
    let (bytes, trailer) = setup();
    assert_eq!(SetupTrailer::parse(&bytes), Some(trailer));
    let mut other_magic = bytes.clone();
    let last = other_magic.len() - 1;
    other_magic[last] ^= 1;
    assert_eq!(SetupTrailer::parse(&other_magic), None);
    let mut other_version = bytes.clone();
    let at = other_version.len() - 12;
    other_version[at] = other_version[at].wrapping_add(1);
    assert_eq!(SetupTrailer::parse(&other_version), None);
    assert_eq!(SetupTrailer::parse(&bytes[bytes.len() - 10..]), None);
    assert_eq!(SetupTrailer::parse(EXE), None);
}

#[test]
fn old_setup_fixtures_load() {
    let bytes = include_bytes!("../tests/fixtures/formats/setup/v1/setup.bin");
    let trailer = SetupTrailer::parse(bytes).unwrap();
    let end = bytes.len() - TRAILER_LEN;
    let start = end - usize::try_from(trailer.length).unwrap();
    assert_eq!(&bytes[start..end], PAYLOAD);
    assert_eq!(&bytes[..start], EXE);
    assert_eq!(trailer.sha256, atlas_history::sha256(PAYLOAD));
}

/// A setup on disk of `exe`, `payload` and a trailer, in a folder of the test's own.
fn setup_file(dir: &TempDir, exe: &[u8], payload: &[u8]) -> PathBuf {
    let path = dir.path().join("AtlasSetup-test.exe");
    let mut out = std::fs::File::create(&path).unwrap();
    write_setup(
        &mut Cursor::new(exe),
        &mut Cursor::new(payload),
        &mut out,
        &path,
    )
    .unwrap();
    path
}

#[test]
fn overlay_is_found_and_checked() {
    let dir = TempDir::new("overlay");
    let path = setup_file(&dir, EXE, PAYLOAD);
    let found = SetupPayload::find(&path).unwrap().expect("a setup");
    found.check(&mut Meter::silent()).unwrap();
    let mut read = found.open().unwrap();
    let mut bytes = Vec::new();
    read.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, PAYLOAD, "the payload alone, without the trailer");
    // Places are the payload's own, from either end, and none is before its start.
    assert_eq!(read.seek(SeekFrom::End(-7)).unwrap(), 3);
    assert_eq!(read.seek(SeekFrom::Current(1)).unwrap(), 4);
    let mut two = [0u8; 2];
    read.read_exact(&mut two).unwrap();
    assert_eq!(two, PAYLOAD[4..6]);
    assert!(read.seek(SeekFrom::Current(-7)).is_err());
    assert_eq!(read.seek(SeekFrom::Start(0)).unwrap(), 0);

    // One byte of the payload changed: found, and refused by its hash.
    let mut damaged = std::fs::read(&path).unwrap();
    damaged[EXE.len() + 1] ^= 1;
    std::fs::write(&path, &damaged).unwrap();
    let found = SetupPayload::find(&path).unwrap().expect("a setup");
    let refused = found.check(&mut Meter::silent()).unwrap_err();
    assert_eq!(refused.code().to_string(), "ATL-INSTALL-0010");

    // A trailer that claims more than the file holds.
    let trailer = SetupTrailer {
        length: 1_000,
        sha256: [0; 32],
    };
    std::fs::write(&path, trailer.to_bytes()).unwrap();
    let refused = SetupPayload::find(&path).unwrap_err();
    assert_eq!(refused.code().to_string(), "ATL-INSTALL-0010");
}

#[test]
fn exe_without_overlay_is_not_a_setup() {
    let dir = TempDir::new("no-overlay");
    let path = dir.path().join("atlas-hub.exe");
    for bytes in [&b""[..], EXE, &[7u8; 4 * TRAILER_LEN]] {
        std::fs::write(&path, bytes).unwrap();
        assert!(SetupPayload::find(&path).unwrap().is_none());
    }
    let missing = SetupPayload::find(&dir.path().join("none.exe")).unwrap_err();
    assert_eq!(missing.code().to_string(), "ATL-INSTALL-0007");
}
