//! Tests of the update journal (INS-9, section 7.4 of the beta installer design).

use atlas_core::fuzz::mutations;

use crate::journal::{Journal, Stage, JOURNAL_FILE};

const FIXTURE: &str = include_str!("../tests/fixtures/formats/update_journal/v1/journal.atl");

#[test]
fn old_update_journal_fixtures_load() {
    let journal = Journal::parse(JOURNAL_FILE, FIXTURE).unwrap();
    assert_eq!(journal.stage, Stage::Apply);
    assert_eq!(journal.version, "0.1.0-beta.2");
    assert_eq!(journal.size, 3);
    assert_eq!(journal.sha256[0], 0x4a);
    assert_eq!(journal.release_sha256[0], 0xa4);
    assert!(journal.aside);
    assert_eq!(journal.to_text().unwrap(), FIXTURE.replace("\r\n", "\n"));
}

#[test]
fn every_stage_reads_back() {
    for stage in [Stage::Download, Stage::Apply, Stage::Rollback, Stage::Done] {
        for aside in [false, true] {
            let journal = Journal {
                aside,
                ..Journal::new(stage, "1.0.0-beta.2+a")
            };
            let text = journal.to_text().unwrap();
            assert_eq!(Journal::parse(JOURNAL_FILE, &text).unwrap(), journal);
        }
    }
}

#[test]
fn a_hostile_journal_is_refused() {
    for (from, to) in [
        ("\"apply\"", "\"remove\""),
        ("0.1.0-beta.2", "../../state"),
        ("0.1.0-beta.2", ".."),
        ("0.1.0-beta.2", ""),
        ("update/atlas-hub.old.exe", "hub/atlas-hub.exe"),
        ("update/atlas-hub.old.exe", "../x"),
        ("\"4a70", "\"zz70"),
        ("size: 3", "size: -3"),
        ("aside:", "other:"),
        ("update_journal 1", "update_journal 2"),
    ] {
        let text = FIXTURE.replace(from, to);
        assert_ne!(text, FIXTURE);
        assert!(Journal::parse(JOURNAL_FILE, &text).is_err(), "{text}");
    }
    for changed in mutations(FIXTURE.as_bytes(), 256) {
        if let Ok(changed) = String::from_utf8(changed) {
            let _ = Journal::parse(JOURNAL_FILE, &changed);
        }
    }
}
