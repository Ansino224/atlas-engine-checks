//! Fuzz-lite: damaged trees and journals never panic; a damaged journal keeps only a valid prefix.

use atlas_core::fuzz::mutations;

use crate::testutil::Scratch;
use crate::{Hash, Journal, Tree};

#[test]
fn damaged_trees_never_panic_and_what_decodes_round_trips() {
    let mut tree = Tree::default();
    for (path, body) in [
        ("scene/main.atl", "a"),
        ("assets/rock.png", "b"),
        ("notes.txt", "c"),
    ] {
        tree.insert(path.to_owned(), Hash::of(body.as_bytes()))
            .unwrap();
    }
    let valid = tree.encode();
    let mut decoded = 0_u32;
    for bytes in mutations(&valid, 30_000) {
        if let Ok(read) = Tree::decode(&bytes) {
            decoded += 1;
            assert_eq!(Tree::decode(&read.encode()).unwrap(), read);
        }
    }
    assert!(decoded > 10, "only {decoded} damaged trees still decode");
}

#[test]
fn damaged_journals_never_panic_and_keep_a_valid_prefix() {
    let scratch = Scratch::new();
    let path = scratch.path().join("journal.bin");
    let mut journal = Journal::open(&path).unwrap();
    for payload in [&b"first edit"[..], b"second edit", b"third"] {
        journal.append(payload).unwrap();
    }
    journal.flush().unwrap();
    let valid = std::fs::read(&path).unwrap();
    for (n, bytes) in mutations(&valid, 3_000).enumerate() {
        let damaged = scratch.path().join(format!("damaged-{}.bin", n % 4));
        std::fs::write(&damaged, &bytes).unwrap();
        let replay = Journal::read_all(&damaged).unwrap();
        assert!(replay.valid_len <= bytes.len() as u64);
        assert_eq!(replay.truncated, replay.valid_len < bytes.len() as u64);
    }
}
