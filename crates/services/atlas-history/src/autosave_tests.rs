//! Tests for the edit journal and autosave with crash recovery.

use std::collections::BTreeMap;
use std::fs;

use crate::testutil::Scratch;
use crate::{Autosave, Journal};

fn code<T: std::fmt::Debug>(result: atlas_core::Result<T>) -> String {
    result.unwrap_err().to_string()
}

fn docs(pairs: &[(&str, &str)]) -> BTreeMap<String, Vec<u8>> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.as_bytes().to_vec()))
        .collect()
}

#[test]
fn journal_round_trips_records() {
    let dir = Scratch::new();
    let path = dir.path().join("journal.log");
    let mut journal = Journal::open(&path).unwrap();
    journal.append(b"first").unwrap();
    journal.append(b"").unwrap();
    journal.append(&[7_u8; 1000]).unwrap();
    journal.flush().unwrap();
    let replay = Journal::read_all(&path).unwrap();
    assert_eq!(
        replay.records,
        [b"first".to_vec(), Vec::new(), vec![7_u8; 1000]]
    );
    assert!(!replay.truncated);
    assert_eq!(replay.valid_len, fs::metadata(&path).unwrap().len());
}

#[test]
fn a_cut_at_any_byte_recovers_the_longest_valid_prefix() {
    let dir = Scratch::new();
    let path = dir.path().join("journal.log");
    let payloads: [&[u8]; 4] = [b"alpha", b"be", b"", b"gamma-gamma"];
    let mut journal = Journal::open(&path).unwrap();
    let mut boundaries = vec![0_u64];
    for p in payloads {
        journal.append(p).unwrap();
        journal.flush().unwrap();
        boundaries.push(fs::metadata(&path).unwrap().len());
    }
    let full = fs::read(&path).unwrap();
    for cut in 0..=full.len() {
        let cut_path = dir.path().join(format!("cut-{cut}.log"));
        fs::write(&cut_path, &full[..cut]).unwrap();
        let replay = Journal::read_all(&cut_path).unwrap();
        let whole = boundaries.iter().rposition(|&b| b <= cut as u64).unwrap();
        assert_eq!(replay.records.len(), whole, "cut at byte {cut}");
        assert_eq!(replay.valid_len, boundaries[whole], "cut at byte {cut}");
        assert_eq!(
            replay.truncated,
            cut as u64 != boundaries[whole],
            "cut at byte {cut}"
        );
        for (got, want) in replay.records.iter().zip(payloads) {
            assert_eq!(got.as_slice(), want);
        }
    }
}

#[test]
fn a_damaged_record_stops_the_replay_but_keeps_what_came_before() {
    let dir = Scratch::new();
    let path = dir.path().join("journal.log");
    let mut journal = Journal::open(&path).unwrap();
    journal.append(b"good one").unwrap();
    let boundary = fs::metadata(&path).unwrap().len();
    journal.append(b"will be damaged").unwrap();
    journal.append(b"never reached").unwrap();
    journal.flush().unwrap();
    let mut bytes = fs::read(&path).unwrap();
    let flip = usize::try_from(boundary).unwrap() + 15;
    bytes[flip] ^= 0xff;
    fs::write(&path, bytes).unwrap();
    let replay = Journal::read_all(&path).unwrap();
    assert_eq!(replay.records, [b"good one".to_vec()]);
    assert!(replay.truncated);
    assert_eq!(replay.valid_len, boundary);
}

#[test]
fn a_huge_declared_length_is_treated_as_truncated_without_allocating() {
    let dir = Scratch::new();
    let path = dir.path().join("journal.log");
    let mut bytes = u32::MAX.to_le_bytes().to_vec();
    bytes.extend_from_slice(&[0; 8]);
    bytes.extend_from_slice(b"short");
    fs::write(&path, bytes).unwrap();
    let replay = Journal::read_all(&path).unwrap();
    assert!(replay.records.is_empty() && replay.truncated);
    assert_eq!(replay.valid_len, 0);
}

#[test]
fn repairing_cuts_the_bad_tail_so_appending_continues_cleanly() {
    let dir = Scratch::new();
    let path = dir.path().join("journal.log");
    let mut journal = Journal::open(&path).unwrap();
    journal.append(b"one").unwrap();
    journal.flush().unwrap();
    drop(journal);
    let mut bytes = fs::read(&path).unwrap();
    bytes.extend_from_slice(b"\x05\x00\x00\x00half a rec");
    fs::write(&path, bytes).unwrap();
    let replay = Journal::read_all(&path).unwrap();
    assert!(replay.truncated);
    Journal::truncate_to(&path, replay.valid_len).unwrap();
    let mut journal = Journal::open(&path).unwrap();
    journal.append(b"two").unwrap();
    journal.flush().unwrap();
    let replay = Journal::read_all(&path).unwrap();
    assert_eq!(replay.records, [b"one".to_vec(), b"two".to_vec()]);
    assert!(!replay.truncated);
}

fn project() -> (Scratch, std::path::PathBuf) {
    let dir = Scratch::new();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    (dir, root)
}

#[test]
fn a_clean_session_leaves_nothing_to_recover() {
    let (_dir, root) = project();
    let mut auto = Autosave::open(&root, 3).unwrap();
    assert!(auto.recoverable().unwrap().is_none());
    auto.begin_session().unwrap();
    auto.record_edit(b"edit 1").unwrap();
    auto.photo(&docs(&[("scene.ron", "v1")])).unwrap();
    auto.end_session().unwrap();
    let again = Autosave::open(&root, 3).unwrap();
    assert!(again.recoverable().unwrap().is_none());
}

#[test]
fn after_a_crash_the_last_photo_and_the_later_edits_come_back() {
    let (_dir, root) = project();
    {
        let mut auto = Autosave::open(&root, 3).unwrap();
        auto.begin_session().unwrap();
        auto.record_edit(b"before the photo").unwrap();
        auto.photo(&docs(&[("scene.ron", "v1"), ("code/a.cs", "x")]))
            .unwrap();
        auto.record_edit(b"after 1").unwrap();
        auto.record_edit(b"after 2").unwrap();
        auto.flush().unwrap();
        // The editor crashes: there is no `end_session`.
    }
    let auto = Autosave::open(&root, 3).unwrap();
    let found = auto
        .recoverable()
        .unwrap()
        .expect("a crashed session must be detected");
    assert_eq!(
        found.documents,
        docs(&[("scene.ron", "v1"), ("code/a.cs", "x")])
    );
    assert_eq!(found.edits, [b"after 1".to_vec(), b"after 2".to_vec()]);
    assert_eq!(found.lost_bytes, 0);
}

#[test]
fn a_crash_before_any_photo_still_returns_the_edits() {
    let (_dir, root) = project();
    {
        let mut auto = Autosave::open(&root, 3).unwrap();
        auto.begin_session().unwrap();
        auto.record_edit(b"only edit").unwrap();
        auto.flush().unwrap();
    }
    let found = Autosave::open(&root, 3)
        .unwrap()
        .recoverable()
        .unwrap()
        .unwrap();
    assert!(found.documents.is_empty());
    assert_eq!(found.edits, [b"only edit".to_vec()]);
}

#[test]
fn a_torn_journal_tail_reports_what_was_lost() {
    let (_dir, root) = project();
    {
        let mut auto = Autosave::open(&root, 3).unwrap();
        auto.begin_session().unwrap();
        auto.record_edit(b"safe").unwrap();
        auto.record_edit(b"torn in half").unwrap();
        auto.flush().unwrap();
    }
    let journal = root.join(".atlas").join("autosave").join("journal.log");
    let bytes = fs::read(&journal).unwrap();
    fs::write(&journal, &bytes[..bytes.len() - 5]).unwrap();
    let found = Autosave::open(&root, 3)
        .unwrap()
        .recoverable()
        .unwrap()
        .unwrap();
    assert_eq!(found.edits, [b"safe".to_vec()]);
    assert!(found.lost_bytes > 0);
}

#[test]
fn only_the_most_recent_photos_are_kept_and_a_corrupt_one_falls_back() {
    let (_dir, root) = project();
    let mut auto = Autosave::open(&root, 2).unwrap();
    auto.begin_session().unwrap();
    for n in 1..=4 {
        auto.photo(&docs(&[("a.txt", &format!("version {n}"))]))
            .unwrap();
    }
    drop(auto);
    let photos = root.join(".atlas").join("autosave").join("photos");
    let mut refs: Vec<_> = fs::read_dir(&photos)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    refs.sort();
    assert_eq!(refs.len(), 2, "ring of two photos");
    let found = Autosave::open(&root, 2)
        .unwrap()
        .recoverable()
        .unwrap()
        .unwrap();
    assert_eq!(found.documents, docs(&[("a.txt", "version 4")]));
    // The most recent document's object is damaged: the previous snapshot is recovered.
    let store = root
        .join(".atlas")
        .join("autosave")
        .join("store")
        .join("objects");
    let newest = crate::Hash::of(b"version 4").to_string();
    fs::write(store.join(&newest[..2]).join(&newest[2..]), b"garbage").unwrap();
    let found = Autosave::open(&root, 2)
        .unwrap()
        .recoverable()
        .unwrap()
        .unwrap();
    assert_eq!(found.documents, docs(&[("a.txt", "version 3")]));
}

#[test]
fn a_stale_journal_from_before_the_last_photo_is_not_replayed() {
    let (_dir, root) = project();
    let journal = root.join(".atlas").join("autosave").join("journal.log");
    let mut auto = Autosave::open(&root, 3).unwrap();
    auto.begin_session().unwrap();
    auto.record_edit(b"old edit").unwrap();
    auto.flush().unwrap();
    let stale = fs::read(&journal).unwrap();
    auto.photo(&docs(&[("a.txt", "after the old edit")]))
        .unwrap();
    drop(auto);
    // The cut between saving the snapshot and emptying the journal is simulated: the old
    // journal comes back.
    fs::write(&journal, stale).unwrap();
    let found = Autosave::open(&root, 3)
        .unwrap()
        .recoverable()
        .unwrap()
        .unwrap();
    assert_eq!(found.documents, docs(&[("a.txt", "after the old edit")]));
    assert!(
        found.edits.is_empty(),
        "the old edit is already inside the photo"
    );
}

#[test]
fn discard_removes_everything_and_unsafe_document_paths_are_refused() {
    let (_dir, root) = project();
    let mut auto = Autosave::open(&root, 3).unwrap();
    auto.begin_session().unwrap();
    assert!(code(auto.photo(&docs(&[("../escape.txt", "x")]))).contains("ATL-HIST-0003"));
    auto.photo(&docs(&[("a.txt", "x")])).unwrap();
    drop(auto);
    let auto = Autosave::open(&root, 3).unwrap();
    assert!(auto.recoverable().unwrap().is_some());
    auto.discard().unwrap();
    assert!(Autosave::open(&root, 3)
        .unwrap()
        .recoverable()
        .unwrap()
        .is_none());
}
