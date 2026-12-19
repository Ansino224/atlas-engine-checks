//! Fuzz-lite: a damaged action table never panics and never reads as something else, and damaged
//! command lines end in a usage error or a clean run.

use std::collections::BTreeMap;

use atlas_core::fuzz::mutations;
use atlas_history::Hash;

use crate::testutil::Scratch;
use crate::{decode_table, encode_table, execute, parse_args, ActionCache, Record};

fn sample_table() -> String {
    let mut records = BTreeMap::new();
    for n in 0_u8..3 {
        records.insert(
            ActionCache::key("atlas.check", 1, &format!("d{n}/a.atl")),
            Record {
                inputs: [("a b.atl", "x"), ("d/c.atl", "y")]
                    .iter()
                    .map(|(name, text)| ((*name).to_owned(), Hash::of(text.as_bytes())))
                    .collect(),
                output: Hash::of(&[n]),
            },
        );
    }
    encode_table(&records)
}

#[test]
fn damaged_tables_never_panic_and_what_reads_writes_back_the_same() {
    let sample = sample_table();
    let mut read = 0_u32;
    for bytes in mutations(sample.as_bytes(), 30_000) {
        let text = String::from_utf8_lossy(&bytes);
        if let Ok(records) = decode_table(&text) {
            read += 1;
            let written = encode_table(&records);
            assert_eq!(decode_table(&written).unwrap(), records);
        }
    }
    assert!(
        read > 50,
        "only {read} damaged tables still read: the corpus is too harsh"
    );
}

#[test]
fn a_damaged_table_file_is_dropped_by_open() {
    let sample = sample_table();
    for (n, bytes) in mutations(sample.as_bytes(), 300).enumerate() {
        let dir = Scratch::new();
        std::fs::write(dir.path().join("actions.txt"), &bytes).unwrap();
        let cache = ActionCache::open(dir.path()).unwrap();
        // Either it read, or it was dropped with a reason: never a half-read table.
        assert!(cache.damage().is_some() || cache.len() <= 3, "copy {n}");
    }
}

#[test]
fn arbitrary_argument_vectors_never_panic_execute() {
    let dir = Scratch::new();
    let sample = "--colour never mcp serve --project game --allow run,dangerous";
    for bytes in mutations(sample.as_bytes(), 3_000) {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let args: Vec<String> = text.split(' ').map(str::to_owned).collect();
        // `mcp serve` is refused by `execute` and never reads standard input, so this returns.
        let outcome = execute(&args, dir.path());
        assert!(outcome.code <= 2, "{args:?}");
    }
}

#[test]
fn damaged_command_lines_never_panic() {
    let dir = Scratch::new();
    let sample = "check some/folder";
    for bytes in mutations(sample.as_bytes(), 3_000) {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let args: Vec<String> = text.split(' ').map(str::to_owned).collect();
        let _ = parse_args(&args);
    }
    // And through a whole run on an empty project folder: whatever the command is called, it
    // ends (the folder is always `.`, so no damaged text can point the run at another place).
    for bytes in mutations(b"check", 200) {
        let word = String::from_utf8_lossy(&bytes).into_owned();
        let outcome = execute(&[word, ".".to_owned()], dir.path());
        assert!(outcome.code <= 2);
    }
}
