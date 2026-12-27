//! The id of a game (RR-26): what a person saved stays the game's own whatever another game is
//! called, and is found again when a project is renamed or gains its id. Every file is in a
//! temporary user folder.

use std::path::{Path, PathBuf};

use atlas_save::SaveSlots;

use crate::content::tests::{manifest, pack_with, Folder, TWO};
use crate::content::{PackSource, Writes};
use crate::project::{run_project, run_source, ProjectRun};

/// A pack of the project `name` with the lines `id` in its manifest, run with the data of `user`.
fn run(user: &Path, name: &str, id: &str) -> ProjectRun {
    let builder = Folder::project("game-id", TWO);
    builder.write(
        "project.atl",
        &format!(
            "//! atlas project 1\n{{ name: \"{name}\", {id} engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }}\n"
        ),
    );
    let pack =
        PackSource::open("game.atlaspack", pack_with(builder.path(), manifest(&[]))).unwrap();
    run_source(
        std::sync::Arc::new(pack),
        &Writes::User(user.to_owned()),
        |_| {},
    )
    .unwrap()
}

/// Plays `ticks` ticks and saves the slot `one`.
fn save(mut run: ProjectRun, ticks: usize) {
    for _ in 0..ticks {
        run.step().unwrap();
    }
    run.save_slot("one").unwrap();
}

/// The tick of the slot `one` as the game loads it, or the code of why it does not.
fn loaded(mut run: ProjectRun) -> Result<u64, String> {
    run.load_slot("one").map_err(|e| e.code().to_string())?;
    Ok(run.host().sim().tick())
}

/// The files of the slots under `user`, relative.
fn slots(user: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for game in std::fs::read_dir(user).unwrap() {
        let saves = game.unwrap().path().join("saves");
        for file in std::fs::read_dir(saves).into_iter().flatten() {
            let path = file.unwrap().path();
            out.push(path.strip_prefix(user).unwrap().to_owned());
        }
    }
    out.sort();
    out
}

const A: &str = "id: \"keeper-aaaaaaaaaaaaaaaa\",";
const B: &str = "id: \"keeper-bbbbbbbbbbbbbbbb\",";

#[test]
fn two_games_of_one_name_keep_their_own_saves() {
    let user = Folder::new("ids-two");
    save(run(user.path(), "keeper", A), 2);
    save(run(user.path(), "keeper", B), 5);
    assert_eq!(loaded(run(user.path(), "keeper", A)), Ok(2));
    assert_eq!(loaded(run(user.path(), "keeper", B)), Ok(5));
    let expected = [
        "keeper-aaaaaaaaaaaaaaaa/saves/one.atlsave",
        "keeper-bbbbbbbbbbbbbbbb/saves/one.atlsave",
    ];
    assert_eq!(slots(user.path()), expected.map(PathBuf::from));
}

/// The save of another game in this game's folder (a person copied it there) stays as it is.
#[test]
fn a_save_of_another_id_in_the_folder_is_refused_and_kept() {
    let user = Folder::new("ids-other");
    save(run(user.path(), "keeper", A), 2);
    let ours = user.path().join("keeper-bbbbbbbbbbbbbbbb/saves");
    std::fs::create_dir_all(&ours).unwrap();
    let theirs = user
        .path()
        .join("keeper-aaaaaaaaaaaaaaaa/saves/one.atlsave");
    std::fs::copy(&theirs, ours.join("one.atlsave")).unwrap();
    assert_eq!(
        loaded(run(user.path(), "keeper", B)),
        Err("ATL-SAVE-0009".to_owned())
    );
    let mut game = run(user.path(), "keeper", B);
    let refused = game.save_slot("one").unwrap_err();
    assert_eq!(refused.code().to_string(), "ATL-SAVE-0009");
    assert_eq!(
        std::fs::read(ours.join("one.atlsave")).unwrap(),
        std::fs::read(theirs).unwrap()
    );
}

#[test]
fn a_renamed_game_finds_its_saves() {
    let user = Folder::new("ids-rename");
    save(run(user.path(), "keeper", A), 3);
    assert_eq!(loaded(run(user.path(), "guardian", A)), Ok(3));
    save(run(user.path(), "guardian", A), 4);
    assert_eq!(loaded(run(user.path(), "guardian", A)), Ok(4));
    let folders = std::fs::read_dir(user.path()).unwrap().count();
    assert_eq!(folders, 1, "one folder, of the id");
}

#[test]
fn a_game_without_an_id_loads_the_saves_it_had() {
    let user = Folder::new("ids-none");
    // As an engine before the ids wrote it: no id in the header, the folder of the name.
    let folder = user.path().join("keeper/saves");
    save(run(user.path(), "keeper", ""), 2);
    let old = SaveSlots::new(&folder, "keeper").read("one").unwrap().file;
    assert_eq!((old.game.as_str(), old.id.as_str()), ("keeper", ""));
    assert_eq!(loaded(run(user.path(), "keeper", "")), Ok(2));
}

#[test]
fn a_game_that_gains_an_id_finds_its_old_saves() {
    let user = Folder::new("ids-gain");
    save(run(user.path(), "keeper", ""), 2);
    let old = user.path().join("keeper/saves/one.atlsave");
    let bytes = std::fs::read(&old).unwrap();
    // Renamed in the same version: the old name says where they are.
    let id = format!("{A} old_name: \"keeper\",");
    assert_eq!(loaded(run(user.path(), "guardian", &id)), Ok(2));
    save(run(user.path(), "guardian", &id), 6);
    assert_eq!(loaded(run(user.path(), "guardian", &id)), Ok(6));
    // The old folder is only read: the version before it still plays.
    assert_eq!(std::fs::read(&old).unwrap(), bytes);
    assert_eq!(loaded(run(user.path(), "keeper", "")), Ok(2));
}

/// The lines a run says about the saves it copied.
fn copied(run: &mut ProjectRun) -> Vec<String> {
    let lines = run.diagnostic_lines().unwrap().into_iter();
    lines.filter(|l| l.contains("saved game")).collect()
}

/// Two games of one name from before the ids shared one folder, and nothing in a save says which of
/// them wrote it: each takes a copy of every save, says so, and leaves the folder as it is.
#[test]
fn two_old_games_of_one_folder_take_copies_and_say_so() {
    let user = Folder::new("ids-shared");
    save(run(user.path(), "keeper", ""), 2);
    let old = user.path().join("keeper/saves/one.atlsave");
    let bytes = std::fs::read(&old).unwrap();
    for id in [A, B] {
        let id = format!("{id} old_name: \"keeper\",");
        let mut first = run(user.path(), "keeper", &id);
        let lines = copied(&mut first);
        let [line] = lines.as_slice() else {
            panic!("told once: {lines:?}");
        };
        assert!(line.contains("1 saved game"), "{line}");
        assert!(line.contains("`keeper`"), "{line}");
        assert_eq!(loaded(first), Ok(2));
        // Its own game goes on in its own folder.
        save(run(user.path(), "keeper", &id), 6);
        let mut again = run(user.path(), "keeper", &id);
        assert_eq!(copied(&mut again), Vec::<String>::new());
        assert_eq!(loaded(again), Ok(6));
        assert_eq!(std::fs::read(&old).unwrap(), bytes, "only read");
    }
}

/// A game whose project names no old name takes nothing from a folder of its name.
#[test]
fn a_game_with_an_id_and_no_old_name_takes_nothing() {
    let user = Folder::new("ids-new");
    save(run(user.path(), "keeper", ""), 2);
    let mut new = run(user.path(), "keeper", A);
    assert_eq!(copied(&mut new), Vec::<String>::new());
    assert_eq!(loaded(new), Err("ATL-SAVE-0007".to_owned()));
}

/// The lines about the id a run says.
fn told(run: &mut ProjectRun) -> Vec<String> {
    let lines = run.diagnostic_lines().unwrap().into_iter();
    lines.filter(|l| l.contains("ATL-PROJECT-0055")).collect()
}

/// A run of the project in its folder goes on without an id, and says once that an export will need
/// one, when it saves and not before.
#[test]
fn a_development_run_without_an_id_says_so_once_when_it_saves() {
    let folder = Folder::project("ids-dev", TWO);
    let mut dev = run_project(folder.path(), |_| {}).unwrap();
    dev.step().unwrap();
    assert!(!dev.delete_slot("one").unwrap());
    assert_eq!(told(&mut dev), Vec::<String>::new(), "nothing saved yet");
    dev.save_slot("one").unwrap();
    dev.save_slot("two").unwrap();
    let lines = told(&mut dev);
    let [line] = lines.as_slice() else {
        panic!("one line: {lines:?}");
    };
    assert!(line.contains("warning: "), "{line}");
    assert!(line.contains("id: \"keeper-"), "{line}");
    dev.save_slot("one").unwrap();
    assert_eq!(told(&mut dev), Vec::<String>::new());

    // The person who plays an old export can do nothing about it.
    let user = Folder::new("ids-dev-user");
    let mut game = run(user.path(), "keeper", "");
    game.save_slot("one").unwrap();
    assert_eq!(told(&mut game), Vec::<String>::new());

    let text = std::fs::read_to_string(folder.path().join("project.atl")).unwrap();
    folder.write(
        "project.atl",
        &text.replace("engine_api:", &format!("{A} engine_api:")),
    );
    let mut dev = run_project(folder.path(), |_| {}).unwrap();
    dev.save_slot("three").unwrap();
    assert_eq!(told(&mut dev), Vec::<String>::new(), "it has one");
}

/// A save of one kind says it as a save of the whole run does, and only one of the two.
#[test]
fn a_chosen_save_says_that_the_id_is_missing_too() {
    let folder = Folder::project("ids-kind", TWO);
    folder.write(
        "saves.atl",
        "//! atlas save_kinds 1\n{ values: [ { name: \"coins\", start: 0.0 } ], kinds: [ { name: \"progress\", load: \"restart\", values: [\"coins\"] } ] }\n",
    );
    let mut dev = run_project(folder.path(), |_| {}).unwrap();
    dev.save_slot_as("one", "progress").unwrap();
    assert_eq!(told(&mut dev).len(), 1);
    dev.save_slot("two").unwrap();
    dev.save_slot_as("one", "progress").unwrap();
    assert_eq!(told(&mut dev), Vec::<String>::new());
}

/// Only the run a person makes says it: a replay repeats that run, and a test keeps its saves in a
/// folder of its own.
#[cfg(feature = "scripts")]
#[test]
fn a_replay_and_a_test_do_not_say_that_the_id_is_missing() {
    let folder = Folder::project("ids-replay", TWO);
    folder.write(
        "scripts/saver.as",
        "int runs = 0;\nvoid tick() { runs += 1; if (runs == 2) { save_slot(\"one\"); } }\n",
    );
    let play = |run: &mut ProjectRun| {
        for _ in 0..4 {
            run.step().unwrap();
        }
        told(run).len()
    };
    let mut dev = run_project(folder.path(), |_| {}).unwrap();
    dev.record();
    assert_eq!(play(&mut dev), 1);
    let recording = dev.take_recording().unwrap();
    let mut replay = run_project(folder.path(), |_| {}).unwrap();
    replay.replay(&recording).unwrap();
    assert_eq!(play(&mut replay), 0, "a replay");
    let own = folder.path().join("own");
    let mut test = run_project(folder.path(), |p| {
        p.saves_folder(&own);
    })
    .unwrap();
    assert_eq!(play(&mut test), 0, "a test");
    assert!(own.join("one.atlsave").is_file());
}
