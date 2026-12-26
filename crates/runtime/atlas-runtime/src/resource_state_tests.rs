//! The native resources of a project in a saved game (SV-3, save-games design 19.5): a resource
//! declared with `Project::save_resource` comes back with a load by its reflected name, one
//! declared with `Project::fresh_resource` is gone after a load, so its system makes it again as
//! at the start. An undeclared resource refuses the save: `tests/integration/undeclared.rs`
//! (its type must not be of an engine crate).

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_save::SaveFile;
use atlas_sim::System;

use crate::project::{run_project, ProjectRun};
use crate::run_state_tests::{lines_with, Folder, GAME};

/// What a project's own system counts.
#[derive(Clone, Debug, Default, PartialEq)]
struct Tally {
    count: u64,
    total: f64,
}
atlas_reflect::reflect!(Tally {
    count: u64,
    total: f64
});

/// What a project's own system makes again from the world.
#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    ticks: u64,
}

fn open(folder: &Folder) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.save_resource::<Tally>();
        p.fresh_resource::<Seen>("counts the ticks since the run started");
        p.add(System::new("tally", |ctx| {
            if ctx.resources.get::<Tally>().is_none() {
                ctx.resources.insert(Tally::default());
            }
            let number = f64::from(ctx.rng.next_u32() % 100) / 8.0;
            let tally = ctx.resources.get_mut::<Tally>().unwrap();
            tally.count += 1;
            tally.total += number;
            let seen = ctx.resources.get_mut::<Seen>();
            match seen {
                Some(seen) => seen.ticks += 1,
                None => {
                    ctx.resources.insert(Seen { ticks: 1 });
                }
            }
            Ok(())
        }));
    })
    .unwrap()
}

fn tally(run: &ProjectRun) -> Option<Tally> {
    run.host().sim().resources.get::<Tally>().cloned()
}

fn seen(run: &ProjectRun) -> Option<u64> {
    run.host().sim().resources.get::<Seen>().map(|s| s.ticks)
}

/// The tally and the state hash after each of `ticks` ticks.
fn follow(run: &mut ProjectRun, ticks: u32) -> Vec<(Option<Tally>, u64)> {
    (0..ticks)
        .map(|_| {
            run.step().unwrap();
            (tally(run), run.state_hash().unwrap())
        })
        .collect()
}

#[test]
fn a_declared_resource_comes_back() {
    let folder = Folder::new("", &[]);
    let mut run = open(&folder);
    follow(&mut run, 10);
    run.save_slot("here").unwrap();
    let saved = tally(&run).unwrap();
    assert_eq!(saved.count, 10);
    let file = folder.slots().read("here").unwrap().file;
    let text = String::from_utf8(file.section("resources").unwrap().to_vec()).unwrap();
    assert!(
        text.contains("name: \"Tally\""),
        "by its reflected name: {text}"
    );
    let whole = follow(&mut run, 20);
    follow(&mut run, 7);
    run.load_slot("here").unwrap();
    assert_eq!(tally(&run), Some(saved.clone()), "the run in progress");
    assert_eq!(follow(&mut run, 20), whole);
    let mut new = open(&folder);
    new.load_slot("here").unwrap();
    assert_eq!(tally(&new), Some(saved), "a new process");
    assert_eq!(follow(&mut new, 20), whole);
    assert_eq!(lines_with(&mut new, "ATL-"), Vec::<String>::new());
}

#[test]
fn a_fresh_resource_is_gone_after_a_load() {
    let folder = Folder::new("", &[]);
    let mut run = open(&folder);
    follow(&mut run, 10);
    run.save_slot("here").unwrap();
    follow(&mut run, 5);
    assert_eq!(seen(&run), Some(15));
    let file = folder.slots().read("here").unwrap().file;
    let text = String::from_utf8(file.section("resources").unwrap().to_vec()).unwrap();
    assert!(!text.contains("Seen"), "{text}");
    for run in [&mut run, &mut open(&folder)] {
        run.load_slot("here").unwrap();
        assert_eq!(seen(run), None, "as at the start");
        run.step().unwrap();
        assert_eq!(seen(run), Some(1));
    }
}

#[test]
fn a_save_without_the_resources_starts_them_afresh_with_a_warning() {
    let folder = Folder::new("", &[]);
    let mut run = open(&folder);
    follow(&mut run, 10);
    run.save_slot("whole").unwrap();
    let whole = folder.slots().read("whole").unwrap().file;
    let mut old = SaveFile::new(GAME, "older").with_tick(whole.tick);
    for name in ["world", "clock"] {
        old.add_section(name, whole.section(name).unwrap().to_vec());
    }
    folder.slots().write(&old).unwrap();
    run.diagnostic_lines().unwrap();
    run.load_slot("older").unwrap();
    let lines = lines_with(&mut run, "ATL-SAVE-0012");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("`resources`"), "{lines:?}");
    assert_eq!(tally(&run), None, "as at the start");
}

#[test]
fn a_resource_that_no_longer_reads_starts_afresh_with_a_warning() {
    let folder = Folder::new("", &[]);
    let mut run = open(&folder);
    follow(&mut run, 4);
    run.save_slot("whole").unwrap();
    let whole = folder.slots().read("whole").unwrap().file;
    let text = String::from_utf8(whole.section("resources").unwrap().to_vec()).unwrap();
    // A later version of the game: `count` became a text, and `Gone` is no longer declared.
    let changed = text.replace("count: 4", "count: \"four\"").replace(
        "resources: [",
        "resources: [ { name: \"Gone\", value: { a: 1 } },",
    );
    assert_ne!(changed, text);
    let mut old = SaveFile::new(GAME, "changed").with_tick(whole.tick);
    for name in [
        "world", "sounds", "physics", "game", "scripts", "clock", "anim",
    ] {
        if let Some(bytes) = whole.section(name) {
            old.add_section(name, bytes.to_vec());
        }
    }
    old.add_section("resources", changed.into_bytes());
    folder.slots().write(&old).unwrap();
    run.diagnostic_lines().unwrap();
    run.load_slot("changed").unwrap();
    let lines = lines_with(&mut run, "ATL-SAVE-0012");
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("`Tally`")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("`Gone`")), "{lines:?}");
    assert_eq!(tally(&run), None);
}
