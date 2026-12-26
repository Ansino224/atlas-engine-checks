//! Tests of `release.atl` and of the payload: written from a release folder, read back into a
//! new folder with every file checked against its size and SHA-256.

use std::fs;
use std::io::Cursor;
use std::path::Path;

use atlas_core::fuzz::mutations;
use proptest::prelude::*;

use crate::test_support::{put, rel, TempDir};
use crate::zip_tests::{build, notes_deflate, Raw};
use crate::{
    extract_payload, write_payload, FileEntry, Release, ZipLimits, ZipReader, ZipWriter,
    RELEASE_FILE,
};

fn code<T>(result: atlas_core::Result<T>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.code().to_string(),
    }
}

fn head() -> Release {
    Release {
        version: "0.1.0-beta.1".to_owned(),
        channel: "beta".to_owned(),
        date: "2026-12-06".to_owned(),
        files: Vec::new(),
    }
}

fn release() -> Release {
    Release {
        files: vec![
            FileEntry {
                path: rel("atlas.exe"),
                size: 3,
                sha256: atlas_history::sha256(b"exe"),
            },
            FileEntry {
                path: rel("samples/learn/README.md"),
                size: 0,
                sha256: atlas_history::sha256(b""),
            },
        ],
        ..head()
    }
}

/// A release folder of three files.
const FILES: [(&str, &[u8]); 3] = [
    ("atlas.exe", b"the engine's executable"),
    ("bin/tool.exe", b"original data of the tool"),
    ("THIRD-PARTY-NOTICES.txt", b""),
];

/// A payload zip of [`FILES`] written from a folder under `dir`.
fn payload(dir: &Path) -> (Vec<u8>, Release) {
    let folder = dir.join("release");
    for (name, bytes) in FILES {
        put(&folder, name, bytes);
    }
    let names: Vec<_> = FILES.iter().map(|(name, _)| rel(name)).collect();
    let mut zip = ZipWriter::new("atlas-0.1.0-beta.1.zip", Cursor::new(Vec::new()));
    // The files the given release lists are replaced by those written.
    let release = write_payload(&mut zip, &folder, release(), &names).unwrap();
    (zip.finish().unwrap().into_inner(), release)
}

fn extract(bytes: Vec<u8>, target: &Path) -> atlas_core::Result<Release> {
    let mut zip = ZipReader::open(
        "atlas-0.1.0-beta.1.zip",
        Cursor::new(bytes),
        ZipLimits::default(),
    )?;
    extract_payload(&mut zip, target)
}

/// The names under `folder`, with `/`, sorted.
fn tree(folder: &Path) -> Vec<String> {
    fn walk(folder: &Path, prefix: &str, out: &mut Vec<String>) {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), &format!("{name}/"), out);
            } else {
                out.push(name);
            }
        }
    }
    let mut out = Vec::new();
    walk(folder, "", &mut out);
    out.sort();
    out
}

#[test]
fn release_round_trips() {
    let release = release();
    let text = release.to_text().unwrap();
    assert!(text.starts_with("//! atlas release 1"));
    assert_eq!(Release::parse(RELEASE_FILE, &text).unwrap(), release);
    assert_eq!(
        Release::parse(RELEASE_FILE, &head().to_text().unwrap()).unwrap(),
        head()
    );
}

#[test]
fn release_is_checked() {
    let mut twice = release();
    twice.files.push(twice.files[0].clone());
    assert_eq!(code(twice.to_text()), "ATL-INSTALL-0001");
    let mut case = release();
    case.files[1].path = rel("ATLAS.EXE");
    assert_eq!(code(case.check()), "ATL-INSTALL-0001");
    let mut nested = release();
    nested.files[1].path = rel("atlas.exe/inner.txt");
    assert_eq!(code(nested.check()), "ATL-INSTALL-0001");
    let mut itself = release();
    itself.files[1].path = rel(RELEASE_FILE);
    assert_eq!(code(itself.check()), "ATL-INSTALL-0001");
    let mut version = release();
    version.version = "1/2".to_owned();
    assert_eq!(code(version.check()), "ATL-INSTALL-0001");
    for channel in [
        "",
        "Beta",
        "be ta",
        "a-very-long-channel-name-past-the-limit",
    ] {
        let mut bad = release();
        bad.channel = channel.to_owned();
        assert_eq!(code(bad.check()), "ATL-INSTALL-0001", "{channel:?}");
    }
    let mut digits = release();
    digits.channel = "rc-2".to_owned();
    assert_eq!(code(digits.check()), "ok");
    let mut date = release();
    date.date = "06/12/2026".to_owned();
    assert_eq!(code(date.check()), "ATL-INSTALL-0001");
    assert_eq!(code(release().check()), "ok");
}

#[test]
fn old_release_fixtures_load() {
    let text = include_str!("../tests/fixtures/formats/release/v1/release.atl");
    let release = Release::parse(RELEASE_FILE, text).unwrap();
    assert_eq!(release.version, "0.1.0-beta.1");
    assert_eq!(release.channel, "beta");
    assert_eq!(release.files.len(), 2);
    assert_eq!(release.files[0].sha256, atlas_history::sha256(b"exe"));
}

#[test]
fn payload_round_trips() {
    let dir = TempDir::new("payload_round_trips");
    let (bytes, written) = payload(dir.path());
    assert_eq!(written.files.len(), FILES.len());
    for ((name, data), entry) in FILES.iter().zip(&written.files) {
        assert_eq!(entry.path.as_str(), *name);
        assert_eq!(entry.size, data.len() as u64);
        assert_eq!(entry.sha256, atlas_history::sha256(data));
    }
    let target = dir.path().join("root/update/0.1.0-beta.1");
    let read = extract(bytes.clone(), &target).unwrap();
    assert_eq!(read, written);
    let mut expected: Vec<String> = FILES.iter().map(|(name, _)| (*name).to_owned()).collect();
    expected.push(RELEASE_FILE.to_owned());
    expected.sort();
    assert_eq!(tree(&target), expected);
    for (name, data) in FILES {
        assert_eq!(fs::read(rel(name).on(&target)).unwrap(), data);
    }
    let text = fs::read_to_string(target.join(RELEASE_FILE)).unwrap();
    assert_eq!(Release::parse(RELEASE_FILE, &text).unwrap(), written);
    // A second read into the same folder is refused: it never writes over files.
    assert_eq!(code(extract(bytes, &target)), "ATL-INSTALL-0007");
    assert_eq!(tree(&target), expected);
}

#[test]
fn changed_byte_names_the_file() {
    let dir = TempDir::new("changed_byte_names_the_file");
    let (mut bytes, _) = payload(dir.path());
    let data = b"original data of the tool";
    let at = bytes
        .windows(data.len())
        .position(|window| window == data)
        .unwrap();
    bytes[at + 5] ^= 0x01;
    let target = dir.path().join("target");
    let error = extract(bytes, &target).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0010");
    assert!(error.to_string().contains("bin/tool.exe"), "{error}");
    // Nothing is left of a payload that failed.
    assert!(!target.exists());
}

#[test]
fn hash_unlike_the_release_names_the_file() {
    // A zip that is whole by its own checks, with a release.atl that records another hash.
    let dir = TempDir::new("hash_unlike_the_release_names_the_file");
    let mut release = head();
    release.files.push(FileEntry {
        path: rel("a/b.txt"),
        size: 5,
        sha256: atlas_history::sha256(b"other"),
    });
    let mut zip = ZipWriter::new("p.zip", Cursor::new(Vec::new()));
    zip.add(&rel("a/b.txt"), &mut &b"hello"[..]).unwrap();
    let text = release.to_text().unwrap();
    zip.add(&rel(RELEASE_FILE), &mut text.as_bytes()).unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let target = dir.path().join("target");
    let error = extract(bytes, &target).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0010");
    assert!(error.to_string().contains("a/b.txt"), "{error}");
    assert!(
        error.to_string().contains("atlas-0.1.0-beta.1.zip"),
        "{error}"
    );
    assert!(!target.exists());
}

/// A zip of `entries` with a release.atl listing `listed` as `(name, bytes)`.
fn with_release(entries: &[(&str, &[u8])], listed: &[(&str, &[u8])]) -> Vec<u8> {
    let mut release = head();
    for (name, bytes) in listed {
        release.files.push(FileEntry {
            path: rel(name),
            size: bytes.len() as u64,
            sha256: atlas_history::sha256(bytes),
        });
    }
    let mut zip = ZipWriter::new("p.zip", Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        zip.add(&rel(name), &mut &bytes[..]).unwrap();
    }
    let text = release.to_text().unwrap();
    zip.add(&rel(RELEASE_FILE), &mut text.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

#[test]
fn entry_missing_or_unlisted_is_refused() {
    let dir = TempDir::new("entry_missing_or_unlisted_is_refused");
    let target = dir.path().join("target");
    let missing = with_release(&[("a.txt", b"a")], &[("a.txt", b"a"), ("b.txt", b"b")]);
    let error = extract(missing, &target).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0010");
    assert!(error.to_string().contains("b.txt"), "{error}");
    let unlisted = with_release(&[("a.txt", b"a"), ("extra.dll", b"x")], &[("a.txt", b"a")]);
    let error = extract(unlisted, &target).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0009");
    assert!(error.to_string().contains("extra.dll"), "{error}");
    let size = with_release(&[("a.txt", b"abc")], &[("a.txt", b"ab")]);
    assert_eq!(code(extract(size, &target)), "ATL-INSTALL-0010");
    assert!(!target.exists());
    // No release.atl at all, or one that is not a release.
    let mut zip = ZipWriter::new("p.zip", Cursor::new(Vec::new()));
    zip.add(&rel("a.txt"), &mut &b"a"[..]).unwrap();
    let bare = zip.finish().unwrap().into_inner();
    assert_eq!(code(extract(bare, &target)), "ATL-INSTALL-0008");
    let mut zip = ZipWriter::new("p.zip", Cursor::new(Vec::new()));
    zip.add(&rel(RELEASE_FILE), &mut &b"\xff not text"[..])
        .unwrap();
    let garbage = zip.finish().unwrap().into_inner();
    assert_eq!(code(extract(garbage, &target)), "ATL-INSTALL-0001");
    assert!(!target.exists());
}

#[test]
fn release_file_over_64_mib_is_refused_before_reading() {
    let dir = TempDir::new("release_file_over_64_mib_is_refused_before_reading");
    let target = dir.path().join("target");
    // A deflated release.atl that says it is 64 MiB (allowed, then found damaged) or one more.
    let declared = |size: u32| {
        let mut entry = Raw::stored(RELEASE_FILE, &notes_deflate());
        entry.method = 8;
        entry.size = size;
        build(&[entry])
    };
    let limit = 64 * 1024 * 1024;
    let error = extract(declared(limit + 1), &target).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0011");
    assert!(
        error.to_string().contains("atlas-0.1.0-beta.1.zip"),
        "{error}"
    );
    assert_eq!(code(extract(declared(limit), &target)), "ATL-INSTALL-0010");
    assert!(!target.exists());
}

#[test]
fn write_payload_refuses_a_missing_file() {
    let dir = TempDir::new("write_payload_refuses_a_missing_file");
    let mut zip = ZipWriter::new("p.zip", Cursor::new(Vec::new()));
    let error = write_payload(&mut zip, dir.path(), head(), &[rel("absent.exe")]);
    assert_eq!(code(error), "ATL-INSTALL-0007");
    let mut zip = ZipWriter::new("p.zip", Cursor::new(Vec::new()));
    put(dir.path(), RELEASE_FILE, b"x");
    let itself = write_payload(&mut zip, dir.path(), head(), &[rel(RELEASE_FILE)]);
    assert_eq!(code(itself), "ATL-INSTALL-0001");
}

#[test]
fn mutated_payloads_never_write_outside_the_target() {
    let dir = TempDir::new("mutated_payloads_never_write_outside_the_target");
    let (bytes, _) = payload(dir.path());
    let parent = dir.path().join("out");
    fs::create_dir(&parent).unwrap();
    for (index, damaged) in mutations(&bytes, 150).enumerate() {
        let target = parent.join("target");
        let result = extract(damaged, &target);
        let names: Vec<String> = fs::read_dir(&parent)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        match result {
            Ok(_) => {
                assert_eq!(names, ["target"], "mutation {index}");
                fs::remove_dir_all(&target).unwrap();
            }
            Err(_) => assert!(names.is_empty(), "mutation {index}: {names:?}"),
        }
    }
}

proptest! {
    /// Fuzz-lite: any text reads as a release or fails with a coded error.
    #[test]
    fn random_release_text_never_panics(text in ".{0,200}") {
        let _ = Release::parse(RELEASE_FILE, &text);
        let _ = Release::parse(RELEASE_FILE, &format!("//! atlas release 1\n{text}"));
    }
}
