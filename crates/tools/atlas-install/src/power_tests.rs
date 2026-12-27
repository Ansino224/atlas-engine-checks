//! Tests of an update that loses power (INS-9): what each step relies on is flushed before it, and
//! a file left cut short or full of zeros at any step is made again or gone back from. The
//! machine is the one of `update_tests.rs`. Windows only: an install writes a shortcut.

use std::fs;
use std::path::{Path, PathBuf};

use crate::flush::events::{self, Event};
use crate::install::Step;
use crate::install_tests::{assert_exact, V1};
use crate::journal::{Journal, JOURNAL_FILE};
use crate::update::{rollback_until, Stop};
use crate::update_tests::{
    applying, assert_at, assert_works, back, hub, kill, machine, offer, offers, request, run,
    stops, V2, V3, V4,
};
use crate::{put_back_hub, INSTALLED_FILE, MANIFEST_FILE};

/// Leaves the file at `path` as a lost write does: half of it, or as long as it was and all
/// zeros.
fn damage(path: &Path, cut: bool) {
    let bytes = fs::read(path).unwrap();
    let left = if cut {
        bytes[..bytes.len() / 2].to_vec()
    } else {
        vec![0; bytes.len()]
    };
    // A release's files are read only.
    fs::rename(path, path.with_extension("gone")).unwrap();
    fs::write(path, left).unwrap();
    let gone = path.with_extension("gone");
    let mut free = fs::metadata(&gone).unwrap().permissions();
    #[expect(clippy::permissions_set_readonly_false, reason = "Windows only")]
    free.set_readonly(false);
    fs::set_permissions(&gone, free).unwrap();
    fs::remove_file(&gone).unwrap();
}

/// What the switch to V2 depends on.
fn relied_on() -> Vec<String> {
    let mut files = vec![
        "update/download.zip".to_owned(),
        JOURNAL_FILE.to_owned(),
        "hub/atlas-hub.exe".to_owned(),
        format!("hub/atlas-hub.{V1}.exe"),
    ];
    for folder in ["update", "engines"] {
        for name in ["atlas.exe", "hub/atlas-hub.exe", "release.atl"] {
            files.push(format!("{folder}/{V2}/{name}"));
        }
    }
    files
}

#[test]
fn a_file_damaged_at_any_step_is_made_again_or_gone_back_from() {
    let mut tried = 0;
    for stop in stops() {
        for name in relied_on() {
            for (cut, offered) in [(true, false), (false, true)] {
                let at = format!("{stop:?} {name} cut {cut} offered {offered}");
                let mut machine = machine("power");
                offer(&machine, V2);
                kill(&mut machine, stop);
                let file = machine.root.join(&name);
                // The old Hub, written by an earlier install, is nothing this update wrote.
                if !file.exists() || (name == "hub/atlas-hub.exe" && hub(&machine).ends_with(V1)) {
                    continue;
                }
                tried += 1;
                damage(&file, cut);
                if !offered {
                    fs::remove_dir_all(offers(&machine)).unwrap();
                }
                run(&mut machine).unwrap();
                if offered {
                    assert_at(&machine, V2, Some(V1), &at);
                } else if !applying(stop) {
                    assert_works(&machine, &[V1], &at);
                } else if machine.installed().default_release.as_deref() == Some(V2) {
                    assert_at(&machine, V2, Some(V1), &at);
                } else {
                    assert_at(&machine, V1, None, &at);
                }
            }
        }
    }
    assert!(tried > 100, "{tried}");
}

#[test]
fn a_file_damaged_in_a_rollback_leaves_a_release_that_works() {
    let files = [
        JOURNAL_FILE.to_owned(),
        "hub/atlas-hub.exe".to_owned(),
        format!("engines/{V1}/atlas.exe"),
        format!("engines/{V1}/hub/atlas-hub.exe"),
        format!("engines/{V1}/release.atl"),
    ];
    for step in [Step::Manifest, Step::Hub, Step::Key, Step::State] {
        for name in &files {
            let at = format!("{step:?} {name}");
            let mut machine = machine("power-back");
            offer(&machine, V2);
            run(&mut machine).unwrap();
            fs::remove_dir_all(offers(&machine)).unwrap();
            let asked = request(&machine);
            let stop = Some(Stop::Install(step));
            let stopped = rollback_until(&asked, &mut machine.registry, stop).unwrap();
            assert!(stopped.is_none());
            damage(&machine.root.join(name), false);
            run(&mut machine).unwrap();
            let wanted = match (name.starts_with("engines"), step) {
                (true, _) => [V2].as_slice(),
                (false, _) if name == JOURNAL_FILE => &[V1, V2],
                (false, _) => &[V1],
            };
            assert_works(&machine, wanted, &at);
            let default = machine.installed().default_release.unwrap();
            assert_eq!(hub(&machine), format!("MZ hub {default}"), "{at}");
            assert!(!machine.root.join(JOURNAL_FILE).exists(), "{at}");
            // A release is never removed by going back.
            assert_eq!(machine.installed().releases.len(), 2, "{at}");
        }
    }
}

/// Where `path` was first flushed in `log`, before `end`.
fn flushed(log: &[Event], path: &Path, end: usize) -> usize {
    log[..end]
        .iter()
        .position(|event| matches!(event, Event::Flushed(p) if p == path))
        .unwrap_or_else(|| panic!("{} is not flushed in time", path.display()))
}

#[test]
fn every_file_is_flushed_before_what_names_it() {
    let mut machine = machine("power-order");
    offer(&machine, V2);
    events::take();
    run(&mut machine).unwrap();
    let log = events::take();
    let placed = |name: &str, with: &str| {
        let path = machine.root.join(name);
        log.iter()
            .position(|e| matches!(e, Event::Placed(p, text) if *p == path && text.contains(with)))
            .unwrap()
    };
    let begins = placed(JOURNAL_FILE, "\"apply\"");
    let download = machine.root.join("update/download.zip");
    flushed(&log, &download, begins);
    let staged = machine.root.join("update").join(V2);
    let manifest = placed(MANIFEST_FILE, V2);
    let switch = placed(INSTALLED_FILE, V2);
    assert!(begins < manifest && manifest < switch);
    let names = ["atlas.exe", "hub/atlas-hub.exe", "release.atl"];
    for name in names {
        flushed(
            &log,
            &crate::RelPath::new(name).unwrap().on(&staged),
            manifest,
        );
    }
    // The Hub and the copy to go back to.
    let new = machine.root.join("update").join("atlas-hub.exe.new");
    let hubs = log[manifest..switch]
        .iter()
        .filter(|event| matches!(event, Event::Flushed(p) if *p == new));
    assert_eq!(hubs.count(), 2);
    // Each document is renamed into place only once its new text is on the disk.
    for (i, event) in log.iter().enumerate() {
        if let Event::Placed(path, _) = event {
            let mut temporary = path.clone().into_os_string();
            temporary.push(".tmp");
            assert_eq!(log[i - 1], Event::Flushed(PathBuf::from(temporary)));
        }
    }
}

/// Stops an update of `machine` between the two renames of the Hub.
fn without_hub(machine: &mut crate::install_tests::Machine) {
    offer(machine, V2);
    kill(machine, Stop::Install(Step::HubKept));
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
}

#[test]
fn a_missing_hub_is_put_back_at_the_next_start() {
    for program in ["atlas-studio.exe", "atlas.exe"] {
        let mut machine = machine("hub-back");
        without_hub(&mut machine);
        let exe = machine.root.join("engines").join(V1).join(program);
        assert!(put_back_hub(&exe).unwrap());
        assert_works(&machine, &[V1], program);
        assert!(!put_back_hub(&exe).unwrap(), "it is there");
        assert!(run(&mut machine).unwrap().finished);
        assert_at(&machine, V2, Some(V1), program);
    }
}

#[test]
fn a_hub_is_put_back_only_when_an_update_took_it() {
    let mut machine = machine("hub-stays-away");
    let hub = machine.root.join("hub/atlas-hub.exe");
    let exe = machine.root.join("engines").join(V1).join("atlas.exe");
    // Nothing says an update moved it.
    let old = fs::read(&hub).unwrap();
    fs::remove_file(&hub).unwrap();
    assert!(!put_back_hub(&exe).unwrap());
    fs::write(&hub, old).unwrap();
    without_hub(&mut machine);
    let elsewhere = machine.dir.path().join("a").join("b").join("atlas.exe");
    let beside = machine.root.join("update").join(V1).join("atlas.exe");
    for other in [elsewhere, PathBuf::from("atlas.exe"), hub.clone(), beside] {
        assert!(!put_back_hub(&other).unwrap_or(false), "{other:?}");
    }
    let journal = machine.root.join(JOURNAL_FILE);
    let text = fs::read_to_string(&journal).unwrap();
    let unmoved = Journal {
        aside: false,
        ..Journal::parse(JOURNAL_FILE, &text).unwrap()
    };
    fs::write(&journal, unmoved.to_text().unwrap()).unwrap();
    assert!(!put_back_hub(&exe).unwrap(), "the update did not move it");
    fs::write(&journal, text).unwrap();
    // A damaged copy is not used.
    damage(
        &machine
            .root
            .join("engines")
            .join(V1)
            .join("hub/atlas-hub.exe"),
        false,
    );
    assert!(!put_back_hub(&exe).unwrap());
    assert!(!hub.exists());
}

#[test]
fn a_damaged_release_is_made_again_after_a_rollback() {
    let mut machine = machine("power-again");
    offer(&machine, V2);
    run(&mut machine).unwrap();
    back(&mut machine).unwrap();
    damage(
        &machine.root.join("engines").join(V2).join("atlas.exe"),
        false,
    );
    assert!(run(&mut machine).is_err());
    assert_works(&machine, &[V1], "refused");
    run(&mut machine).unwrap();
    assert_at(&machine, V2, Some(V1), "made again");
    assert_exact(&machine);
}

#[test]
fn going_back_from_a_damaged_default_takes_the_release_before_it() {
    let mut machine = machine("power-before");
    offer(&machine, V3);
    run(&mut machine).unwrap();
    back(&mut machine).unwrap();
    // V3 is the newest of the others, V1 the one this update replaced.
    offer(&machine, V4);
    kill(&mut machine, Stop::Install(Step::State));
    damage(
        &machine.root.join("engines").join(V4).join("atlas.exe"),
        true,
    );
    fs::remove_dir_all(offers(&machine)).unwrap();
    assert!(run(&mut machine).unwrap().undone.is_some());
    assert_at(&machine, V1, None, "before");
}

#[test]
fn a_whole_default_is_not_gone_back_from() {
    let mut machine = machine("power-whole");
    offer(&machine, V2);
    kill(&mut machine, Stop::Install(Step::State));
    fs::remove_dir_all(offers(&machine)).unwrap();
    // Something else than the release fails: there is no Start menu folder.
    let menu = machine.places().start_menu;
    let away = menu.with_extension("away");
    fs::rename(&menu, &away).unwrap();
    assert!(run(&mut machine).unwrap().undone.is_some());
    fs::rename(&away, &menu).unwrap();
    assert_at(&machine, V2, Some(V1), "whole");
}
