use crate::drafting::{clear, load, path, save};
use crate::test_support::Fixture;

#[test]
fn a_failed_run_is_remembered_and_a_passing_run_forgets_it() {
    let dir = Fixture::new();
    let target = dir.root().join("target");
    assert!(load(&target).is_empty(), "no file means nothing drafted");
    save(
        &target,
        &["atlas-math".to_string(), "atlas-sim".to_string()],
    )
    .unwrap();
    assert_eq!(load(&target), ["atlas-math", "atlas-sim"]);
    assert_eq!(path(&target).file_name().unwrap(), "drafted.txt");
    clear(&target);
    assert!(load(&target).is_empty());
    clear(&target); // clearing twice is fine
}

#[test]
fn blank_lines_are_ignored() {
    let dir = Fixture::new();
    let target = dir.root().join("target");
    std::fs::create_dir_all(path(&target).parent().unwrap()).unwrap();
    std::fs::write(path(&target), "a\n\n  b  \n").unwrap();
    assert_eq!(load(&target), ["a", "b"]);
}
