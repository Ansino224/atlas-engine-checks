//! Tests of the modification-time fast path of the scan.

use std::fs::{self, File};
use std::time::{Duration, SystemTime};

use atlas_format::Limits;

use crate::stat_table::StatTable;
use crate::testutil::Scratch;
use crate::{read_documents, read_documents_with, Project};

/// A document with an id; the number keeps the size the same for every `n` below ten.
fn text(id: u32, name: &str) -> String {
    format!("//! atlas scene 1\n{{ id: \"ast_{id:08}\", name: \"{name}\" }}\n")
}

/// Sets the modification time of a file to `age` ago.
fn age(path: &std::path::Path, age: Duration) {
    let file = File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - age).unwrap();
}

fn project_of(files: &[(&str, String)]) -> (Scratch, Project) {
    let dir = Scratch::new();
    for (name, body) in files {
        dir.write(name, body);
        age(&dir.path().join(name), Duration::from_hours(1));
    }
    let project = Project::open(dir.path()).unwrap();
    (dir, project)
}

#[test]
fn a_scan_remembers_old_documents_and_the_next_one_gives_the_same_result() {
    let (_dir, project) = project_of(&[("a.atl", text(1, "a")), ("b.atl", text(2, "b"))]);
    let mut table = StatTable::new(project.max_file_bytes());
    let first = read_documents_with(&project, &Limits::default(), &mut table).unwrap();
    assert_eq!(table.len(), 2);
    let second = read_documents_with(&project, &Limits::default(), &mut table).unwrap();
    assert_eq!(first.documents, second.documents);
    assert_eq!(first.entries, second.entries);
    let plain = read_documents(&project, &Limits::default()).unwrap();
    assert_eq!(plain.documents, second.documents);
}

#[test]
fn a_document_modified_just_now_is_not_trusted_by_size_and_time() {
    let dir = Scratch::new();
    dir.write("a.atl", &text(1, "a"));
    let project = Project::open(dir.path()).unwrap();
    let mut table = StatTable::new(project.max_file_bytes());
    read_documents_with(&project, &Limits::default(), &mut table).unwrap();
    assert!(
        table.is_empty(),
        "a file younger than the settle time has no row"
    );
}

#[test]
fn an_edit_with_another_modification_time_is_read_again() {
    let (dir, project) = project_of(&[("a.atl", text(1, "a"))]);
    let mut table = StatTable::new(project.max_file_bytes());
    let before = read_documents_with(&project, &Limits::default(), &mut table).unwrap();
    // Same size, new content, a different time: the new id must be seen.
    fs::write(dir.path().join("a.atl"), text(2, "a")).unwrap();
    age(&dir.path().join("a.atl"), Duration::from_mins(30));
    let after = read_documents_with(&project, &Limits::default(), &mut table).unwrap();
    assert_ne!(before.documents, after.documents);
    assert_eq!(after.entries[0].id.as_str(), "ast_00000002");
}

#[test]
fn an_edit_that_changes_the_size_is_read_again_even_with_the_old_time() {
    let (dir, project) = project_of(&[("a.atl", text(1, "a"))]);
    let mut table = StatTable::new(project.max_file_bytes());
    read_documents_with(&project, &Limits::default(), &mut table).unwrap();
    fs::write(dir.path().join("a.atl"), text(3, "a longer name")).unwrap();
    age(&dir.path().join("a.atl"), Duration::from_hours(1));
    let after = read_documents_with(&project, &Limits::default(), &mut table).unwrap();
    assert_eq!(after.entries[0].id.as_str(), "ast_00000003");
}

#[test]
fn a_removed_document_leaves_the_table_and_a_broken_one_is_a_problem_every_time() {
    let (dir, project) = project_of(&[
        ("a.atl", text(1, "a")),
        ("broken.atl", "not a document".to_owned()),
    ]);
    let mut table = StatTable::new(project.max_file_bytes());
    for _ in 0..2 {
        let read = read_documents_with(&project, &Limits::default(), &mut table).unwrap();
        assert_eq!(
            read.problems.len(),
            1,
            "the broken document is reported again"
        );
    }
    assert_eq!(table.len(), 1, "a broken document has no row");
    fs::remove_file(dir.path().join("a.atl")).unwrap();
    read_documents_with(&project, &Limits::default(), &mut table).unwrap();
    assert!(table.is_empty());
}

#[test]
fn the_table_round_trips_and_damage_or_another_limit_discards_it() {
    let (_dir, project) = project_of(&[
        ("a.atl", text(1, "a")),
        ("n.atl", "//! atlas scene 1\n{ x: 1 }\n".to_owned()),
    ]);
    let mut table = StatTable::new(1000);
    read_documents_with(&project, &Limits::default(), &mut table).unwrap();
    let written = table.to_text();
    assert_eq!(StatTable::parse(&written, 1000).as_ref(), Some(&table));
    assert!(StatTable::parse(&written, 999).is_none(), "another limit");
    assert!(StatTable::parse(&format!("{written}garbage\n"), 1000).is_none());
    assert!(StatTable::parse("atlas-stat 9 1000\n", 1000).is_none());
}

#[test]
fn saving_and_loading_use_the_file_and_a_missing_file_is_an_empty_table() {
    let dir = Scratch::new();
    let path = dir.path().join(".atlas").join("cache").join("stat.txt");
    assert!(StatTable::load(&path, 10).is_empty());
    let (_d, project) = project_of(&[("a.atl", text(1, "a"))]);
    let mut table = StatTable::new(10);
    read_documents_with(&project, &Limits::default(), &mut table).unwrap();
    table.save(&path).unwrap();
    assert_eq!(StatTable::load(&path, 10), table);
}
