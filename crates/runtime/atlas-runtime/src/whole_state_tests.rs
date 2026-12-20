//! The whole state of a run in a save (SV-3, save-games design 19.6 to 19.8): the clock and the
//! agenda come back with a load, the ticks a process counts never go back, an older save without
//! the new sections still reads, and a load plus ticks gives the run that never stopped, bit for
//! bit, in the run in progress and in a new process.

#![expect(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "a test may unwrap, and a load gives the same numbers bit for bit"
)]

use std::path::Path;

use atlas_platform::{ButtonState, GamepadAxis, GamepadId, InputState, Key, PlatformEvent};
use atlas_replay::Recording;
use atlas_save::SaveFile;
use atlas_scene::LocalTransform;
use atlas_sim::{Event, System};

use crate::anim::Animations;
use crate::project::{run_project, ProjectRun};
use crate::run_state_tests::{entity, lines_with, Folder, GAME};

/// Two entities without a body.
const TWO: &str = "    { id: \"ent_first\", transform: { position: [0.0, 1.0, 0.0] } },\n    \
                   { id: \"ent_second\", transform: { position: [0.0, 0.0, 2.0] } },\n";

/// The tick at which `timer` schedules its event, and how far ahead.
const TIMER_AT: u64 = 9;
const AHEAD: u64 = 40;

/// A run whose system `timer` schedules an event for `ent_first` at tick 9, 40 ticks ahead, which
/// `handler` takes by moving the entity 7 m along x; and whose system `dice` writes a number of
/// its generator into the height of `ent_second` every tick.
fn clocked(folder: &Folder) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.add(System::new("timer", |ctx| {
            if ctx.tick == TIMER_AT {
                let mut first = None;
                ctx.world
                    .for_each::<(&crate::project::SceneId,)>(|entity, (id,)| {
                        if id.0 == "ent_first" {
                            first = Some(entity);
                        }
                    })?;
                let event = Event {
                    kind: 1,
                    entity: first,
                    data: 7,
                };
                ctx.schedule_in(AHEAD, event);
            }
            Ok(())
        }));
        p.add(
            System::new("handler", |ctx| {
                for event in ctx.events().to_vec() {
                    let local = event
                        .entity
                        .and_then(|e| ctx.world.get_mut::<LocalTransform>(e));
                    if let Some(local) = local {
                        local.0.translation.x += event.data as f64;
                    }
                }
                Ok(())
            })
            .on_events(),
        );
        p.add(System::new("dice", |ctx| {
            let number = f64::from(ctx.rng.next_u32() % 1000);
            let mut second = None;
            ctx.world
                .for_each::<(&crate::project::SceneId,)>(|entity, (id,)| {
                    if id.0 == "ent_second" {
                        second = Some(entity);
                    }
                })?;
            if let Some(local) = second.and_then(|e| ctx.world.get_mut::<LocalTransform>(e)) {
                local.0.translation.y = number;
            }
            Ok(())
        }));
    })
    .unwrap()
}

fn steps(run: &mut ProjectRun, ticks: u32) {
    for _ in 0..ticks {
        run.step().unwrap();
    }
}

/// Where `id` stands after each of `ticks` ticks.
fn places(run: &mut ProjectRun, id: &str, ticks: u32) -> Vec<[f64; 3]> {
    (0..ticks)
        .map(|_| {
            run.step().unwrap();
            let local = run
                .host()
                .sim()
                .world
                .get::<LocalTransform>(entity(run, id));
            let at = local.unwrap().0.translation;
            [at.x, at.y, at.z]
        })
        .collect()
}

#[test]
fn the_generators_after_a_load_are_those_of_the_run_that_saved() {
    let folder = Folder::new(TWO, &[]);
    let mut run = clocked(&folder);
    steps(&mut run, 20);
    run.save_slot("here").unwrap();
    let whole = places(&mut run, "ent_second", 30);
    steps(&mut run, 13);
    run.load_slot("here").unwrap();
    assert_eq!(run.host().sim().tick(), 20, "the tick of the save");
    assert_eq!(
        places(&mut run, "ent_second", 30),
        whole,
        "the run in progress"
    );
    let mut new = clocked(&folder);
    new.load_slot("here").unwrap();
    assert_eq!(places(&mut new, "ent_second", 30), whole, "a new process");
}

#[test]
fn a_waiting_event_fires_after_a_load() {
    let folder = Folder::new(TWO, &[]);
    let mut run = clocked(&folder);
    steps(&mut run, 10);
    run.save_slot("here").unwrap();
    let whole = places(&mut run, "ent_first", 50);
    // Due at tick 49: the 40th tick after the save.
    let due = usize::try_from(TIMER_AT + AHEAD - 10).unwrap();
    assert_eq!(whole[due - 1][0], 0.0);
    assert_eq!(whole[due][0], 7.0, "it fired");
    assert_eq!(whole[49][0], 7.0, "once");
    run.load_slot("here").unwrap();
    assert_eq!(
        places(&mut run, "ent_first", 50),
        whole,
        "the run in progress"
    );
    let mut new = clocked(&folder);
    new.load_slot("here").unwrap();
    assert_eq!(places(&mut new, "ent_first", 50), whole, "a new process");
}

#[test]
fn an_event_already_taken_does_not_fire_again() {
    let folder = Folder::new(TWO, &[]);
    let mut run = clocked(&folder);
    steps(&mut run, 60);
    run.save_slot("after").unwrap();
    let whole = places(&mut run, "ent_first", 30);
    assert!(whole.iter().all(|at| at[0] == 7.0), "{whole:?}");
    run.load_slot("after").unwrap();
    assert_eq!(
        places(&mut run, "ent_first", 30),
        whole,
        "the run in progress"
    );
    let mut new = clocked(&folder);
    new.load_slot("after").unwrap();
    assert_eq!(places(&mut new, "ent_first", 30), whole, "a new process");
    // The timer's tick passed before the save: a run that goes back does not ask again.
    let late = places(&mut new, "ent_first", 60);
    assert!(late.iter().all(|at| at[0] == 7.0));
}

#[test]
fn the_ticks_of_a_recording_do_not_go_back() {
    let folder = Folder::new(TWO, &[]);
    let mut run = clocked(&folder);
    run.record();
    let play = |run: &mut ProjectRun, menu: bool| {
        let mut out = Vec::new();
        for tick in 0..25 {
            if menu && tick == 10 {
                run.save_slot("mine").unwrap();
            }
            if menu && tick == 15 {
                run.load_slot("mine").unwrap();
            }
            run.step().unwrap();
            out.push((
                run.ticks(),
                run.host().sim().tick(),
                run.state_hash().unwrap(),
            ));
        }
        out
    };
    let recorded = play(&mut run, true);
    assert_eq!(run.ticks(), 25, "the ticks of the process");
    assert_eq!(run.host().sim().tick(), 20, "the ticks of the game");
    assert_eq!(
        recorded[15].2, recorded[10].2,
        "the tick after the load is that after the save"
    );
    let recording = run.take_recording().unwrap();
    let ticks: Vec<u64> = recording.inputs.iter().map(|i| i.tick).collect();
    assert!(ticks.windows(2).all(|w| w[0] < w[1]), "{ticks:?}");
    assert!(ticks.iter().all(|t| *t < 25), "{ticks:?}");
    let recording = Recording::from_atl(&recording.to_atl().unwrap()).unwrap();
    let copies = run.take_slot_copies();
    let mut replay = clocked(&folder);
    replay.replay_with(&recording, copies).unwrap();
    assert_eq!(play(&mut replay, false), recorded);
}

#[test]
fn a_save_without_the_new_sections_still_reads() {
    let folder = Folder::new(TWO, &[]);
    let mut run = clocked(&folder);
    steps(&mut run, 20);
    run.save_slot("whole").unwrap();
    let whole = folder.slots().read("whole").unwrap().file;
    assert!(whole.section("clock").is_some());
    let mut old = SaveFile::new(GAME, "older").with_tick(whole.tick);
    old.add_section("world", whole.section("world").unwrap().to_vec());
    folder.slots().write(&old).unwrap();
    for run in [&mut run, &mut clocked(&folder)] {
        run.diagnostic_lines().unwrap();
        run.load_slot("older").unwrap();
        let lines = lines_with(run, "ATL-SAVE-0012");
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("`clock`"), "{lines:?}");
        // As at the start of a run: the clock at zero, no event waiting.
        assert_eq!(run.host().sim().tick(), 0);
        assert_eq!(run.host().sim().next_event(), None);
        run.step().unwrap();
    }
}

// The proof of 19.8 on samples/third-person.

/// A copy of `samples/third-person` as it is: its crates are dynamic, at rest on each other
/// and on the floor, and a save keeps their contacts and sleep (SV-4). The character, its graph
/// and the camera are all there.
fn third_person() -> Folder {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/third-person");
    let folder = Folder::new("", &[]);
    copy(&sample, folder.path());
    let course = std::fs::read_to_string(folder.path().join("scenes/course.atl")).unwrap();
    assert!(
        course.contains("kind: \"dynamic\""),
        "the crates are dynamic"
    );
    folder
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        if !from.is_dir() {
            std::fs::copy(from, to).unwrap();
        } else if entry.file_name() != ".atlas" {
            copy(&from, &to);
        }
    }
}

fn key(key: Key, state: ButtonState) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state,
        repeat: false,
    }
}

fn look(value: f64) -> PlatformEvent {
    PlatformEvent::GamepadAxis {
        id: GamepadId(0),
        axis: GamepadAxis::RightX,
        value,
    }
}

/// The recorded input: what a person does at each tick of the run. They walk and turn the
/// camera, stand still around the save (tick 300), then walk, jump and stop again, which crosses
/// the fades of the graph.
fn recorded(tick: u64) -> Vec<PlatformEvent> {
    use ButtonState::{Pressed, Released};
    match tick {
        0 => vec![PlatformEvent::GamepadConnected(GamepadId(0))],
        20 => vec![key(Key::Char('W'), Pressed), look(1.0)],
        90 | 380 => vec![key(Key::Space, Pressed)],
        92 | 382 => vec![key(Key::Space, Released)],
        150 | 450 => vec![look(0.0)],
        200 | 480 => vec![key(Key::Char('W'), Released)],
        320 => vec![key(Key::Char('W'), Pressed), look(-0.6)],
        _ => Vec::new(),
    }
}

/// Feeds the run the input of each tick in `ticks`, as `input` gives it, and gives the state
/// hash after each and the graph state of the mannequin.
fn play(
    run: &mut ProjectRun,
    raw: &mut InputState,
    ticks: std::ops::Range<u64>,
    input: &dyn Fn(u64) -> Vec<PlatformEvent>,
) -> Vec<(u64, Option<String>)> {
    ticks
        .map(|tick| {
            raw.begin_frame();
            for event in input(tick) {
                raw.apply(&event);
            }
            run.feed(raw);
            run.step().unwrap();
            let hero = entity(run, "ent_mannequin1");
            let animations = run.host().sim().resources.get::<Animations>();
            let state = animations.and_then(|a| a.graph_state(hero).map(str::to_owned));
            (run.state_hash().unwrap(), state)
        })
        .collect()
}

#[test]
fn load_plus_ticks_equals_the_uninterrupted_run() {
    let folder = third_person();
    for threads in [1, 4] {
        let open = || {
            run_project(folder.path(), |p| {
                p.threads(threads);
            })
            .unwrap()
        };
        let mut run = open();
        let mut raw = InputState::default();
        play(&mut run, &mut raw, 0..300, &recorded);
        run.save_slot("proof").unwrap();
        let whole = play(&mut run, &mut raw, 300..600, &recorded);
        let states: std::collections::BTreeSet<_> = whole.iter().map(|w| w.1.clone()).collect();
        assert!(
            states.len() >= 3,
            "it crosses the fades of the graph: {states:?}"
        );
        // 100 ticks of other input, then a tick that lets go of everything, then the load.
        let other = |tick: u64| match tick {
            600 => vec![key(Key::Char('S'), ButtonState::Pressed), look(0.8)],
            650 => vec![key(Key::Space, ButtonState::Pressed)],
            700 => vec![
                key(Key::Char('S'), ButtonState::Released),
                key(Key::Space, ButtonState::Released),
                look(0.0),
            ],
            _ => Vec::new(),
        };
        play(&mut run, &mut raw, 600..701, &other);
        run.load_slot("proof").unwrap();
        let running = play(&mut run, &mut raw, 300..600, &recorded);
        assert_eq!(running.len(), whole.len());
        for (tick, (a, b)) in running.iter().zip(&whole).enumerate() {
            assert_eq!(
                a,
                b,
                "{threads} threads, the run in progress, tick {}",
                300 + tick
            );
        }
        assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
        let mut new = open();
        let mut raw = InputState::default();
        raw.apply(&PlatformEvent::GamepadConnected(GamepadId(0)));
        new.load_slot("proof").unwrap();
        let fresh = play(&mut new, &mut raw, 300..600, &recorded);
        for (tick, (a, b)) in fresh.iter().zip(&whole).enumerate() {
            assert_eq!(
                a,
                b,
                "{threads} threads, a new process, tick {}",
                300 + tick
            );
        }
        assert_eq!(new.diagnostic_lines().unwrap(), Vec::<String>::new());
    }
}
