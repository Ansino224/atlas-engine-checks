//! Tests of the Hub's program under an update (INS-9, section 7.5 of the beta installer design),
//! with the machine of `update_tests.rs`. Windows only: an install writes a shortcut.

use std::fs;
use std::path::{Path, PathBuf};

use crate::install::Step;
use crate::install_tests::{assert_exact, V1};
use crate::journal::{Journal, Stage, JOURNAL_FILE};
use crate::remove_old_hub;
use crate::update::Stop;
use crate::update_tests::{
    assert_at, assert_works, back, code, hub, hubs, kill, machine, offer, run, tree, V2, V3,
};

/// A program that waits for its input, at `path`: a copy of the system's command processor.
fn start_waiting(path: &Path) -> std::process::Child {
    use std::os::windows::process::CommandExt as _;
    const NO_WINDOW: u32 = 0x0800_0000;
    fs::copy(std::env::var("ComSpec").unwrap(), path).unwrap();
    std::process::Command::new(path)
        .args(["/d", "/q"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()
        .unwrap()
}

#[test]
fn running_hub_is_renamed_and_replaced() {
    let mut machine = machine("running-hub");
    offer(&machine, V2);
    let hub_exe = machine.root.join("hub").join("atlas-hub.exe");
    let aside = machine.root.join("update").join("atlas-hub.old.exe");
    let mut running = start_waiting(&hub_exe);
    let done = run(&mut machine).unwrap();
    assert!(running.try_wait().unwrap().is_none(), "it still runs");
    assert_eq!(done.installed.unwrap().version, V2);
    assert_eq!(hub(&machine), format!("MZ hub {V2}"));
    assert_eq!(hubs(&machine).len(), 2);
    assert!(aside.exists());
    let text = fs::read_to_string(machine.root.join(JOURNAL_FILE)).unwrap();
    let journal = Journal::parse(JOURNAL_FILE, &text).unwrap();
    assert_eq!((journal.stage, journal.aside), (Stage::Done, true));
    assert_exact(&machine);
    // The next switch waits for it.
    offer(&machine, V3);
    let error = run(&mut machine).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-INSTALL-0016", "{error}");
    assert_works(&machine, &[V2], "refused");
    drop(running.stdin.take());
    running.wait().unwrap();
    run(&mut machine).unwrap();
    assert_at(&machine, V3, Some(V2), "after it ended");
}

#[test]
fn a_kill_between_the_two_renames_of_the_hub_is_finished() {
    let mut machine = machine("hub-gap");
    offer(&machine, V2);
    kill(&mut machine, Stop::Install(Step::HubKept));
    let journal = machine.root.join(JOURNAL_FILE);
    let text = fs::read_to_string(&journal).unwrap();
    let noted = Journal {
        aside: true,
        ..Journal::parse(JOURNAL_FILE, &text).unwrap()
    };
    fs::write(&journal, noted.to_text().unwrap()).unwrap();
    fs::rename(
        machine.root.join("hub/atlas-hub.exe"),
        machine.root.join("update/atlas-hub.old.exe"),
    )
    .unwrap();
    assert!(run(&mut machine).unwrap().finished);
    assert_at(&machine, V2, Some(V1), "finished");
}

#[test]
fn old_hub_copy_is_removed_at_next_start() {
    let mut machine = machine("old-hub");
    offer(&machine, V2);
    run(&mut machine).unwrap();
    let exe = machine.root.join("hub").join("atlas-hub.exe");
    let update = machine.root.join("update");
    let aside = update.join("atlas-hub.old.exe");
    fs::write(&aside, "old").unwrap();
    // Nothing names it: it stays.
    assert!(!remove_old_hub(&exe).unwrap());
    assert!(aside.exists());
    // An update that is not done still needs it.
    let noted = |stage, aside| {
        let journal = Journal {
            aside,
            ..Journal::new(stage, V2)
        };
        fs::write(machine.root.join(JOURNAL_FILE), journal.to_text().unwrap()).unwrap();
    };
    for (stage, named) in [(Stage::Apply, true), (Stage::Done, false)] {
        noted(stage, named);
        assert!(!remove_old_hub(&exe).unwrap());
        assert!(aside.exists(), "{stage:?}");
    }
    fs::write(update.join("other.txt"), "x").unwrap();
    noted(Stage::Done, true);
    // Another program, or a Hub outside an install, removes nothing.
    for other in [
        machine.root.join("hub").join("atlas-studio.exe"),
        machine.root.join("engines").join(V2).join("atlas.exe"),
        machine.dir.path().join("atlas-hub.exe"),
        PathBuf::from("atlas-hub.exe"),
    ] {
        assert!(!remove_old_hub(&other).unwrap_or(false), "{other:?}");
        assert!(aside.exists());
    }
    let mut before = tree(&machine.root);
    assert!(remove_old_hub(&exe).unwrap());
    before.retain(|(path, _)| *path != aside);
    assert_eq!(tree(&machine.root), before, "that file and no other");
    assert_eq!(hubs(&machine).len(), 2, "the copy to go back to stays");
    assert!(!remove_old_hub(&exe).unwrap());
    back(&mut machine).unwrap();
}

#[test]
fn a_damaged_hub_is_not_kept_to_go_back_to() {
    let mut machine = machine("damaged-hub");
    offer(&machine, V2);
    let file = machine
        .root
        .join("engines")
        .join(V1)
        .join("hub/atlas-hub.exe");
    fs::remove_file(&file).unwrap();
    fs::write(&file, "half").unwrap();
    let done = run(&mut machine).unwrap();
    assert_eq!(done.installed.unwrap().version, V2);
    assert_works(&machine, &[V2], "updated");
    assert_eq!(hubs(&machine), ["atlas-hub.exe"]);
    assert_eq!(code(back(&mut machine)), "ATL-INSTALL-0022");
}
