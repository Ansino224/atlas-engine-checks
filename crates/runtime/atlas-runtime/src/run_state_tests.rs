//! The state of a run as one list of sections (SV-1, save-games design 19.2 and 19.7): what a
//! save, a load, a copy in memory and the state hash walk; and the slots of a replay, which are
//! never those of the project.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::Entity;
use atlas_replay::Recording;
use atlas_save::{capture_world, EntityRef, SaveFile, SaveSlots};
use atlas_scene::{LocalTransform, Parent};
use atlas_sim::System;

use crate::project::{run_project, ProjectRun, SceneId};
use crate::run_state::{engine_resources, section_names, Kept};
use crate::saves::SaveService;
use crate::GameState;

/// The game of every test project, as its manifest names it.
pub(crate) const GAME: &str = "keeper";
/// Its id.
const ID: &str = "keeper-1";

/// A temporary project folder, removed on drop.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new(entities: &str, scripts: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-run-state-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            format!(
                "//! atlas project 1\n{{ name: \"{GAME}\", id: \"{ID}\", engine_api: \"0.1..0.2\", \
                 trust: \"full\", entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }}\n"
            ),
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        let scene = format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n");
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        for (file, text) in scripts {
            std::fs::write(dir.join("scripts").join(file), text).unwrap();
        }
        Self(dir)
    }

    /// The project as one made before there were ids.
    fn without_id(self) -> Self {
        let path = self.0.join("project.atl");
        let text = std::fs::read_to_string(&path).unwrap();
        let old = text.replace(&format!("id: \"{ID}\", "), "");
        assert_ne!(old, text);
        std::fs::write(&path, old).unwrap();
        self
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// The slots of the project, as a person's play fills them.
    pub(crate) fn slots(&self) -> SaveSlots {
        SaveSlots::new(self.0.join(".atlas/saves"), GAME).with_id(ID)
    }

    /// Every file of the project's slots, with its bytes.
    fn saved(&self) -> BTreeMap<String, Vec<u8>> {
        let Ok(entries) = std::fs::read_dir(self.0.join(".atlas/saves")) else {
            return BTreeMap::new();
        };
        entries
            .map(|e| e.unwrap())
            .map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (name, std::fs::read(e.path()).unwrap())
            })
            .collect()
    }

    /// A run of the project whose blocks move one metre along x a tick.
    fn run(&self) -> ProjectRun {
        run_project(self.path(), |p| {
            p.add(System::new("mover", |ctx| {
                ctx.world
                    .for_each::<(&mut LocalTransform,)>(|_, (local,)| local.0.translation.x += 1.0)
            }));
        })
        .unwrap()
    }

    /// What a person does in another run: `ticks` ticks, then a save to `slot`.
    fn person_saves(&self, slot: &str, ticks: u32) {
        let mut run = self.run();
        for _ in 0..ticks {
            run.step().unwrap();
        }
        run.save_slot(slot).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const TWO: &str = "    { id: \"ent_first\", transform: { position: [0.0, 1.0, 0.0] }, \
                   Look: { r: 1.0, g: 0.0, b: 0.0 } },\n    \
                   { id: \"ent_second\", transform: { position: [0.0, 0.0, 2.0] } },\n";

/// Loads the slot `old` in its fourth tick, when it holds a save.
const OPENER: &str = "int runs = 0;
void tick() {
    runs += 1;
    if (runs == 4 && slot_exists(\"old\")) { load_slot(\"old\"); }
}
";

/// The state hash after each of `ticks` ticks.
pub(crate) fn hashes(run: &mut ProjectRun, ticks: u32) -> Vec<u64> {
    (0..ticks)
        .map(|_| {
            run.step().unwrap();
            run.state_hash().unwrap()
        })
        .collect()
}

pub(crate) fn lines_with(run: &mut ProjectRun, code: &str) -> Vec<String> {
    let lines = run.diagnostic_lines().unwrap();
    lines.into_iter().filter(|l| l.contains(code)).collect()
}

pub(crate) fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

pub(crate) fn entity(run: &ProjectRun, id: &str) -> Entity {
    let world = &run.host().sim().world;
    world
        .iter_entities()
        .find(|e| world.get::<SceneId>(*e).is_some_and(|s| s.0 == id))
        .unwrap()
}

#[test]
fn a_replay_never_writes_the_runs_slots() {
    let saver = "int runs = 0;
void tick() {
    runs += 1;
    if (runs == 3) { save_slot(\"one\"); }
    if (runs == 6 && slot_exists(\"one\")) { save_slot(\"two\"); load_slot(\"one\"); }
    if (runs == 4 && slot_exists(\"two\")) { delete_slot(\"one\"); }
}
";
    let folder = Folder::new(TWO, &[("saver.as", saver)]);
    let mut run = folder.run();
    run.record();
    let recorded = hashes(&mut run, 10);
    let recording = run.take_recording().unwrap();
    // The person plays on: the slots hold something else now.
    folder.person_saves("one", 2);
    folder.person_saves("two", 1);
    let before = folder.saved();
    assert!(before.len() >= 3, "{:?}", before.keys());
    let mut replay = folder.run();
    replay.replay(&recording).unwrap();
    assert_eq!(hashes(&mut replay, 10), recorded);
    assert_eq!(folder.saved(), before, "byte for byte as they were");
    let service = replay.host().sim().resources.get::<SaveService>().unwrap();
    let own = service.slots.folder().to_path_buf();
    assert!(own.join("two.atlsave").is_file(), "its own slots: {own:?}");
    drop(replay);
    assert!(!own.exists(), "the folder of the replay is removed");
}

#[test]
fn a_replay_loads_the_slot_the_recording_kept() {
    let folder = Folder::new(TWO, &[("opener.as", OPENER)]);
    folder.person_saves("old", 2);
    let mut run = folder.run();
    run.record();
    let recorded = hashes(&mut run, 8);
    let file = folder.path().join("play.recording.atl");
    assert!(run.write_recording(&file).unwrap());
    assert!(!run.write_recording(&file).unwrap(), "written once");
    let replay = || {
        let mut replay = folder.run();
        replay.replay_file(&file).unwrap();
        let hashes = hashes(&mut replay, 8);
        assert_eq!(replay.diagnostic_lines().unwrap(), Vec::<String>::new());
        hashes
    };
    folder.person_saves("old", 3);
    assert_eq!(replay(), recorded, "the person's slot changed");
    folder.slots().delete("old").unwrap();
    assert_eq!(replay(), recorded, "the person's slot is gone");
    // A recording made while replaying one keeps the slot too.
    let mut again = folder.run();
    again.replay_file(&file).unwrap();
    again.record();
    assert_eq!(hashes(&mut again, 8), recorded);
    let other = folder.path().join("again.recording.atl");
    again.write_recording(&other).unwrap();
    let read = |path: &Path| std::fs::read(path).unwrap();
    assert_eq!(read(&other), read(&file));
    let copy = |path: &Path| {
        let mut name = path.as_os_str().to_owned();
        name.push(".slots");
        read(&PathBuf::from(name).join("old.atlsave"))
    };
    assert_eq!(copy(&other), copy(&file));
}

#[test]
fn a_damaged_slot_fails_in_the_replay_as_in_the_run() {
    let folder = Folder::new(TWO, &[("opener.as", OPENER)]);
    folder.person_saves("old", 2);
    let slot = folder.slots().path_of("old", 0).unwrap();
    let mut bytes = std::fs::read(&slot).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    std::fs::write(&slot, bytes).unwrap();
    let mut run = folder.run();
    run.record();
    let recorded = hashes(&mut run, 6);
    let said = lines_with(&mut run, "ATL-SAVE-0003");
    assert_eq!(said.len(), 1);
    let recording = run.take_recording().unwrap();
    let copies = run.take_slot_copies();
    folder.slots().delete("old").unwrap();
    let mut replay = folder.run();
    replay.replay_with(&recording, copies).unwrap();
    assert_eq!(hashes(&mut replay, 6), recorded);
    assert_eq!(lines_with(&mut replay, "ATL-SAVE-0003"), said);
}

#[test]
fn a_changed_slot_copy_is_refused() {
    let folder = Folder::new(TWO, &[("opener.as", OPENER)]);
    folder.person_saves("old", 2);
    let mut run = folder.run();
    run.record();
    hashes(&mut run, 6);
    let file = folder.path().join("play.atl");
    run.write_recording(&file).unwrap();
    let copy = folder.path().join("play.atl.slots/old.atlsave");
    let good = std::fs::read(&copy).unwrap();
    let mut changed = good.clone();
    let last = changed.len() - 1;
    changed[last] ^= 1;
    std::fs::write(&copy, &changed).unwrap();
    let mut replay = folder.run();
    let error = replay.replay_file(&file).unwrap_err();
    assert_eq!(code(&error), "ATL-REPLAY-0004");
    assert!(error.to_string().contains("`old`"), "{error}");
    assert!(replay.input_mut().is_some(), "nothing of it is taken");
    std::fs::remove_file(&copy).unwrap();
    let error = replay.replay_file(&file).unwrap_err();
    assert_eq!(code(&error), "ATL-REPLAY-0004", "a missing copy");
    let recording = Recording::from_atl(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let error = replay.replay(&recording).unwrap_err();
    assert_eq!(code(&error), "ATL-REPLAY-0004", "no copies given");
    // A name that is not a slot is never made a path.
    let mut bad = recording.clone();
    for event in &mut bad.inputs {
        if let atlas_reflect::Value::Struct(fields) = &mut event.value {
            for (name, value) in fields {
                if name == "slot" {
                    *value = atlas_reflect::Value::Str("../old".into());
                }
            }
        }
    }
    let error = replay.replay(&bad).unwrap_err();
    assert_eq!(code(&error), "ATL-REPLAY-0004", "a bad name");
    std::fs::write(&copy, &good).unwrap();
    replay.replay_file(&file).unwrap();
}

#[test]
fn an_old_recording_starts_with_empty_slots_and_a_warning() {
    let polling = "int seen = 0;
void tick() {
    if (slot_exists(\"old\")) { seen += 1; }
    if (seen == 3) { load_slot(\"old\"); }
}
";
    let folder = Folder::new(TWO, &[("opener.as", polling)]);
    // Recorded with no save in the slot, as the replay of an old recording must read it.
    let mut run = folder.run();
    run.record();
    let recorded = hashes(&mut run, 8);
    let recording = run.take_recording().unwrap();
    folder.person_saves("old", 2);
    let before = folder.saved();
    let mut replay = folder.run();
    replay.replay(&recording).unwrap();
    assert_eq!(hashes(&mut replay, 8), recorded);
    assert!(
        lines_with(&mut replay, "ATL-SAVE-0013").is_empty(),
        "this recording says that the slot was empty"
    );
    // An old recording says nothing of the slots.
    let mut old = recording.clone();
    old.inputs.retain(|e| e.value.field("slot").is_none());
    assert_ne!(old, recording);
    let mut replay = folder.run();
    replay.replay(&old).unwrap();
    assert_eq!(hashes(&mut replay, 8), recorded);
    let lines = lines_with(&mut replay, "ATL-SAVE-0013");
    assert_eq!(lines.len(), 1, "said once: {lines:?}");
    assert!(
        lines[0].contains("warning: ") && lines[0].contains("`old`"),
        "{lines:?}"
    );
    assert_eq!(folder.saved(), before);
}

#[test]
fn a_load_between_ticks_is_replayed() {
    let folder = Folder::new(TWO, &[]);
    folder.person_saves("old", 2);
    let mut run = folder.run();
    run.record();
    let play = |run: &mut ProjectRun, menu: bool| {
        let mut out = Vec::new();
        for tick in 0..12 {
            if menu {
                match tick {
                    3 => run.save_slot("mine").unwrap(),
                    5 => run.load_slot("old").unwrap(),
                    7 => run.load_slot("mine").unwrap(),
                    8 => assert!(run.delete_slot("old").unwrap()),
                    9 => assert_eq!(
                        code(&run.load_slot("old").unwrap_err()),
                        "ATL-SAVE-0007",
                        "a load that fails is not recorded"
                    ),
                    _ => {}
                }
            }
            run.step().unwrap();
            out.push(run.state_hash().unwrap());
        }
        out
    };
    let recorded = play(&mut run, true);
    let recording = run.take_recording().unwrap();
    let recording = Recording::from_atl(&recording.to_atl().unwrap()).unwrap();
    let copies = run.take_slot_copies();
    assert_eq!(copies.names(), ["old"], "its own slot needs no copy");
    let mut plain = folder.run();
    assert_ne!(play(&mut plain, false), recorded, "the loads did something");
    let mut replay = folder.run();
    replay.replay_with(&recording, copies).unwrap();
    assert_eq!(play(&mut replay, false), recorded);
    assert_eq!(replay.diagnostic_lines().unwrap(), Vec::<String>::new());
}

/// A block that falls and a floor: the run has a physics world.
pub(crate) const FALLING: &str =
    "    { id: \"ent_floor\", transform: { position: [0.0, -0.5, 0.0] }, \
     RigidBody: { kind: \"static\", ccd: false }, Collider: { shape: \"box\", \
     half_extents: { x: 20.0, y: 0.5, z: 20.0 }, radius: 0.0, half_height: 0.0, \
     boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } },\n    \
     { id: \"ent_crate1\", transform: { position: [0.0, 6.0, 0.0] }, \
     RigidBody: { kind: \"dynamic\", ccd: false }, Collider: { shape: \"box\", \
     half_extents: { x: 0.5, y: 0.5, z: 0.5 }, radius: 0.0, half_height: 0.0, \
     boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } },\n    \
     { id: \"ent_probe1\", transform: { position: [0.0, 9.0, 0.0] } },\n";

/// Counts the ticks in a game value, so a save has a `game` section.
const COUNTER: &str =
    "void tick() { value_set_number(\"run.ticks\", value_number(\"run.ticks\") + 1.0); }
";

/// A run with something in each of the four sections.
fn full_run(folder: &Folder) -> ProjectRun {
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    if run
        .host()
        .sim()
        .resources
        .get::<atlas_audio::SoundBook>()
        .is_none()
    {
        let book = atlas_audio::SoundBook::new(crate::project::RUN_SEED, crate::project::RATE_HZ);
        run.host.sim_mut().resources.insert(book);
    }
    run
}

#[test]
fn a_refused_load_changes_nothing() {
    let folder = Folder::new(FALLING, &[("counter.as", COUNTER)]);
    let mut run = full_run(&folder);
    hashes(&mut run, 5);
    run.save_slot("good").unwrap();
    let good = folder.slots().read("good").unwrap().file;
    hashes(&mut run, 5);
    let before = (run.state_hash().unwrap(), run.capture_state().unwrap());
    // Every section, damaged in a file whose hashes are right.
    for name in section_names() {
        let mut bad = good.clone();
        bad.slot = "bad".to_owned();
        bad.add_section(name, b"not this section".to_vec());
        folder.slots().write(&bad).unwrap();
        let error = run.load_slot("bad").unwrap_err();
        assert!(!code(&error).is_empty());
        let after = (run.state_hash().unwrap(), run.capture_state().unwrap());
        assert_eq!(after, before, "the section {name}");
    }
    // A world whose parent links go round reads well and cannot be placed.
    let mut broken = full_run(&folder);
    let (a, b) = (entity(&broken, "ent_crate1"), entity(&broken, "ent_probe1"));
    let world = &mut broken.host.sim_mut().world;
    world.insert(a, Parent(b));
    world.insert(b, Parent(a));
    broken.save_slot("round").unwrap();
    let error = run.load_slot("round").unwrap_err();
    assert_eq!(code(&error), "ATL-SCENE-0001");
    let after = (run.state_hash().unwrap(), run.capture_state().unwrap());
    assert_eq!(after, before, "the world with a parent cycle");
    run.step().unwrap();
}

#[test]
fn a_save_without_a_section_of_the_run_says_what_starts_afresh() {
    let folder = Folder::new(FALLING, &[]);
    let mut run = full_run(&folder);
    hashes(&mut run, 5);
    run.save_slot("whole").unwrap();
    let whole = folder.slots().read("whole").unwrap().file;
    let mut old = SaveFile::new(GAME, "older").with_tick(whole.tick);
    old.add_section("world", whole.section("world").unwrap().to_vec());
    folder.slots().write(&old).unwrap();
    run.load_slot("whole").unwrap();
    assert!(lines_with(&mut run, "ATL-SAVE-0012").is_empty());
    run.load_slot("older").unwrap();
    let lines = lines_with(&mut run, "ATL-SAVE-0012");
    assert_eq!(lines.len(), 1, "{lines:?}");
    for part in ["warning: ", "older", "sounds", "physics"] {
        assert!(lines[0].contains(part), "{part} in {lines:?}");
    }
    let world = run.physics().unwrap();
    let body = world.body_of(entity(&run, "ent_crate1")).unwrap();
    let speed = world.backend().body(body).unwrap().linear_velocity;
    assert_eq!(speed, atlas_math::Vec3::ZERO, "at rest, not as it was");
}

#[test]
fn every_engine_resource_of_a_run_is_classified() {
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples");
    let walker = format!(
        "{FALLING}    {{ id: \"ent_walker\", transform: {{ position: [0.0, 1.0, 0.0] }}, \
         CharacterController: {{}}, \
         PathFollower: {{ goal: {{ x: 5.0, y: 0.0, z: 0.0 }} }} }},\n"
    );
    let own = Folder::new(&walker, &[("counter.as", COUNTER)]);
    std::fs::write(
        own.path().join("settings.atl"),
        "//! atlas settings 1\n{ physics: { kill_height: -50.0 } }\n",
    )
    .unwrap();
    // A prefab gives the run its spawns (SPN-3).
    let prefab = own.path().join("prefabs/marker.atl");
    std::fs::create_dir_all(prefab.parent().unwrap()).unwrap();
    std::fs::write(
        prefab,
        "//! atlas prefab 1\n{ entities: [ { id: \"ent_marker\" } ] }\n",
    )
    .unwrap();
    let known: BTreeMap<&str, &Kept> = engine_resources()
        .iter()
        .map(|(name, kept)| (name(), kept))
        .collect();
    assert_eq!(known.len(), engine_resources().len(), "each once");
    let sections: Vec<&str> = section_names().collect();
    for (name, kept) in &known {
        match kept {
            Kept::Section(section) => assert!(sections.contains(section), "{name}: {section}"),
            Kept::Derived(why) => assert!(!why.is_empty(), "{name}"),
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for folder in [
        samples.join("third-person"),
        samples.join("feature-lab"),
        own.path().to_path_buf(),
    ] {
        let mut run = run_project(&folder, |_| {}).unwrap();
        for _ in 0..3 {
            run.step().unwrap();
        }
        seen.extend(run.host().sim().resources.type_names());
        // And what a load leaves for the next tick.
        let state = run.capture_state().unwrap();
        run.restore_state(&state).unwrap();
        if folder == own.path() {
            run.save_slot("one").unwrap();
            run.load_slot("one").unwrap();
        }
        seen.extend(run.host().sim().resources.type_names());
    }
    let missing: Vec<_> = seen.iter().filter(|n| !known.contains_key(**n)).collect();
    assert!(
        missing.is_empty(),
        "in no list of `run_state.rs` (a section, or derived with its reason): {missing:#?}"
    );
    let unseen: Vec<_> = known.keys().filter(|n| !seen.contains(**n)).collect();
    assert!(unseen.is_empty(), "no run holds these: {unseen:#?}");
}

#[test]
fn the_four_sections_keep_their_bytes() {
    // The bytes of 2026-12-11 have no id in the header.
    let folder = Folder::new(FALLING, &[("counter.as", COUNTER)]).without_id();
    let mut run = full_run(&folder);
    hashes(&mut run, 12);
    run.save_slot("now").unwrap();
    let file = folder.slots().read("now").unwrap().file;
    // What the save of 2026-12-11 did, written out.
    let sim = run.host().sim();
    let service = sim.resources.get::<SaveService>().unwrap();
    let refs = vec![EntityRef::new::<Parent>("Parent", |p| p.0, Parent)];
    let mut before = SaveFile::new(GAME, "now")
        .with_time(file.time)
        .with_tick(sim.world.tick());
    before.add_section(
        "world",
        capture_world(&sim.world, &service.types, &refs).unwrap(),
    );
    let book = sim.resources.get::<atlas_audio::SoundBook>().unwrap();
    let sounds = crate::sound_state::sound_state_text(&book.memory()).unwrap();
    before.add_section("sounds", sounds.into_bytes());
    // SV-4: the physics section is version 2, with the backend's state after its text.
    before.add_section("physics", run.physics().unwrap().section().unwrap());
    let game = sim.resources.get::<GameState>().unwrap();
    let game = crate::game_state::game_state_text(game).unwrap();
    before.add_section("game", game.into_bytes());
    // SV-3 adds the clock after them (no graph and no declared resource here).
    let clock = crate::clock_state::clock_state_text(&sim.clock()).unwrap();
    before.add_section("clock", clock.into_bytes());
    assert_eq!(
        file.encode(u64::MAX).unwrap(),
        before.encode(u64::MAX).unwrap()
    );
    assert_eq!(
        section_names().take(4).collect::<Vec<_>>(),
        ["world", "sounds", "physics", "game"]
    );
}

#[test]
fn a_state_captured_in_memory_restores_like_a_slot() {
    let folder = Folder::new(FALLING, &[("counter.as", COUNTER)]);
    let mut run = full_run(&folder);
    hashes(&mut run, 6);
    run.save_slot("six").unwrap();
    let state = run.capture_state().unwrap();
    let hash = run.state_hash().unwrap();
    assert_eq!(run.capture_state().unwrap(), state, "the same twice");
    let files = folder.saved();
    hashes(&mut run, 7);
    assert_ne!(run.capture_state().unwrap(), state);
    run.load_slot("six").unwrap();
    let slot = hashes(&mut run, 9);
    run.restore_state(&state).unwrap();
    assert_eq!(run.state_hash().unwrap(), hash);
    assert_eq!(run.capture_state().unwrap(), state);
    assert_eq!(hashes(&mut run, 9), slot, "it goes on as after the slot");
    assert_eq!(folder.saved(), files, "no file");
    // Another run of the same project takes it too.
    let mut other = full_run(&folder);
    other.restore_state(&state).unwrap();
    assert_eq!(other.capture_state().unwrap(), state);
}

#[test]
fn the_state_hash_sees_what_the_world_hash_does_not() {
    let folder = Folder::new(FALLING, &[]);
    let mut run = full_run(&folder);
    hashes(&mut run, 3);
    let (world, state) = (run.world_hash().unwrap(), run.state_hash().unwrap());
    let id = entity(&run, "ent_crate1");
    let sim = run.host.sim_mut();
    let physics = sim.resources.get_mut::<crate::physics::Physics>().unwrap();
    let body = physics.body_of(id).unwrap();
    let push = atlas_math::Vec3::new(1.0, 0.0, 0.0);
    let backend = physics.backend_mut();
    backend.set_velocity(body, push, push).unwrap();
    assert_eq!(run.world_hash().unwrap(), world);
    let pushed = run.state_hash().unwrap();
    assert_ne!(pushed, state);
    // The same length of text, another number in it.
    let other = run
        .host
        .sim_mut()
        .resources
        .get_mut::<crate::physics::Physics>();
    let backend = other.unwrap().backend_mut();
    backend.set_velocity(body, push * 2.0, push).unwrap();
    assert_ne!(run.state_hash().unwrap(), pushed);
}
