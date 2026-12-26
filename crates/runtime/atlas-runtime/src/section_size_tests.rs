//! Every section of a save, and a recording, reads back what the engine wrote at a size above the
//! bounds of untrusted text (SEC-SAVES), and what would not read is refused at the write.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::collections::BTreeMap;

use atlas_anim::ParamValue;
use atlas_audio::{AssetMemory, PickState};
use atlas_ecs::World;
use atlas_format::Limits;
use atlas_input::{ActionSample, TickInput};
use atlas_math::{Transform, Vec3};
use atlas_reflect::Value;
use atlas_replay::{Recorder, MAX_RECORDING_BYTES};
use atlas_save::SaveFile;
use atlas_scene::LocalTransform;
use atlas_script::{GameValue, MAX_VALUES};
use atlas_sim::{Clock, Event, System, SystemClock};

use crate::anim::ParamCall;
use crate::anim_state::{anim_state_of, anim_state_text, AnimState, Named, SavedGraph};
use crate::clock_state::{clock_state_of, clock_state_text};
use crate::game_state::{game_state_of, game_state_text};
use crate::physics::{Collider, RigidBody};
use crate::physics_state::{physics_state_bytes, physics_state_of, BodyMotion, PhysicsMotion};
use crate::project::{run_project, ProjectRun};
use crate::resource_state::{resource_state_of, resource_state_text};
use crate::run_state::restore;
use crate::run_state_tests::{code, Folder};
use crate::sound_state::{sound_state_of, sound_state_text};
use crate::spawn_state::{spawn_state_of, spawn_state_text};
use crate::GameState;

/// More values than the default bound of a text (a million).
const MANY: u32 = 1_100_000;

/// A resource a project declares as its state.
#[derive(Clone, Debug, Default, PartialEq)]
struct Book {
    text: String,
}
atlas_reflect::reflect!(Book { text: String });

/// A body in the scene, so the run has physics.
const FLOOR: &str = "    { id: \"ent_floor\", transform: { position: [0.0, -0.5, 0.0] }, \
                     RigidBody: { kind: \"static\", ccd: false }, Collider: { shape: \"box\", \
                     half_extents: { x: 9.0, y: 0.5, z: 9.0 }, radius: 0.0, half_height: 0.0, \
                     boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } },\n";

/// The motion of `count` moving bodies, each with its handle.
fn motion(count: u32) -> PhysicsMotion {
    let mut motion = PhysicsMotion::default();
    for i in 0..count {
        let x = f64::from(i).mul_add(0.001, 0.1);
        let body = BodyMotion {
            linear: Vec3::new(x, -9.81, 0.25),
            angular: Vec3::new(0.5, x, 0.1),
            sleeping: i % 2 == 0,
        };
        motion.bodies.insert((i, 0), body);
        motion.handles.insert((i, 0), u64::from(i));
    }
    motion
}

/// A run of 100 000 moving bodies, two ticks in.
fn crowd(folder: &Folder) -> ProjectRun {
    const BODIES: u32 = 100_000;
    let mut run = run_project(folder.path(), |p| {
        p.add(System::new("spawner", |ctx| {
            if ctx.tick > 0 {
                return Ok(());
            }
            for i in 0..BODIES {
                let (column, row) = (f64::from(i % 320), f64::from(i / 320));
                let translation = Vec3::new(3.0 * column, 100.0, 3.0 * row);
                let place = Transform {
                    translation,
                    ..Transform::default()
                };
                let body = RigidBody {
                    kind: "dynamic".to_owned(),
                    ..RigidBody::default()
                };
                let ball = Collider {
                    shape: "sphere".to_owned(),
                    radius: 0.5,
                    ..Collider::default()
                };
                ctx.commands.spawn((LocalTransform(place), body, ball));
            }
            Ok(())
        }));
    })
    .unwrap();
    run.step().unwrap();
    run.step().unwrap();
    run
}

#[test]
fn a_save_of_100_000_bodies_loads_again() {
    let folder = Folder::new(FLOOR, &[]);
    let mut run = crowd(&folder);
    let saved = run.state_hash().unwrap();
    // 210 MB: above the default ceiling of a slot, so the save is refused and nothing is written.
    let error = run.save_slot("many").unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0005", "{error}");
    assert!(run.save_slots().unwrap().is_empty());
    // The file itself, in memory, as a slot with a higher ceiling writes and reads it.
    let mut file = SaveFile::new("keeper", "many");
    for (name, bytes) in run.capture_state().unwrap().into_sections() {
        file.add_section(name, bytes);
    }
    let bytes = file.encode(1 << 30).unwrap();
    let file = SaveFile::decode("many", &bytes, 1 << 30).unwrap();
    run.step().unwrap();
    assert_ne!(run.state_hash().unwrap(), saved);
    let sim = run.host.sim_mut();
    restore(sim, "many", |name| file.section(name), None).unwrap();
    assert_eq!(run.state_hash().unwrap(), saved);
}

/// The settings document of the project in `folder`.
fn settings(folder: &Folder, body: &str) {
    let text = format!("//! atlas settings 1\n{body}\n");
    std::fs::write(folder.path().join("settings.atl"), text).unwrap();
}

#[test]
fn a_project_that_raises_its_save_ceiling_saves_100_000_bodies() {
    let folder = Folder::new(FLOOR, &[]);
    settings(&folder, "{ saves: { max_mib: 256 } }");
    let mut run = crowd(&folder);
    let saved = run.state_hash().unwrap();
    run.save_slot("many").unwrap();
    run.step().unwrap();
    assert_ne!(run.state_hash().unwrap(), saved);
    run.load_slot("many").unwrap();
    assert_eq!(run.state_hash().unwrap(), saved);
}

#[test]
fn the_hint_of_the_refused_save_names_the_setting() {
    let folder = Folder::new(FLOOR, &[]);
    settings(&folder, "{ saves: { max_mib: 1 } }");
    let mut run = run_project(folder.path(), |p| {
        p.save_resource::<Book>();
    })
    .unwrap();
    let text = "a".repeat(1 << 20);
    run.host.sim_mut().resources.insert(Book { text });
    let error = run.save_slot("big").unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0005", "{error}");
    assert!(
        error.to_string().contains("ceiling of 1048576 bytes"),
        "{error}"
    );
    let hints = error.to_diagnostic().hints.join(" ");
    let catalogue = atlas_project::settings_catalogue().unwrap();
    let spec = catalogue.spec("saves.max_mib").unwrap();
    assert!(hints.contains(&format!("`{}`", spec.key())), "{hints}");
    assert!(hints.contains("4096"), "{hints}");
    // Without the setting the ceiling is the default of the slots.
    let body = "//! atlas settings 1\n{}\n";
    let default = atlas_project::save_ceiling_of("settings.atl", body).unwrap();
    assert_eq!(default, atlas_save::DEFAULT_MAX_SIZE);
}

/// A recording beside a slot larger than the default ceiling keeps the whole of it.
#[test]
fn a_replay_reads_a_slot_copy_up_to_the_ceiling_of_the_project() {
    let folder = Folder::new(FLOOR, &[]);
    settings(&folder, "{ saves: { max_mib: 128 } }");
    let open = || {
        run_project(folder.path(), |p| {
            p.save_resource::<Book>();
        })
        .unwrap()
    };
    let mut person = open();
    let text = "a".repeat((64 << 20) + 1);
    person.host.sim_mut().resources.insert(Book { text });
    person.save_slot("big").unwrap();
    let mut run = open();
    run.record();
    run.load_slot("big").unwrap();
    run.step().unwrap();
    let recorded = run.state_hash().unwrap();
    let file = folder.path().join("play.recording.atl");
    assert!(run.write_recording(&file).unwrap());
    let mut replay = open();
    replay.replay_file(&file).unwrap();
    replay.step().unwrap();
    assert_eq!(replay.state_hash().unwrap(), recorded);
}

/// What a text says it is, for a reader with the default bounds: refused.
fn above_the_default(bytes: &[u8]) {
    let text = std::str::from_utf8(bytes).unwrap();
    let error = atlas_format::parse("slot", text, &Limits::default()).unwrap_err();
    assert_eq!(code(&error), "ATL-FORMAT-0002", "{error}");
}

#[test]
fn every_runtime_section_reads_what_it_wrote_at_a_large_size() {
    let bodies = motion(66_000);
    let bytes = physics_state_bytes(&bodies, &[7]).unwrap();
    above_the_default(&bytes[..bytes.len() - 2]);
    let (read, exact) = physics_state_of("slot", &bytes).unwrap();
    let same = read == bodies && exact == Some(&[7]);
    assert!(same, "physics");

    let list = (0..MANY).map(|i| Value::UInt(i.into())).collect();
    let long = "text \u{e9} ".repeat(1 << 18);
    let resources = vec![
        ("Grid".to_owned(), Value::List(list)),
        ("Book".to_owned(), Value::Str(long)),
    ];
    let text = resource_state_text(&resources).unwrap();
    above_the_default(text.as_bytes());
    let read = resource_state_of("slot", text.as_bytes()).unwrap();
    let same = read == resources;
    assert!(same, "resources");

    let named = Named {
        state: "walk".to_owned(),
        phase: 0.1,
        cycles: 3,
    };
    let graphs = (0..70_000).map(|i| SavedGraph {
        entity: (i, 1),
        id: format!("ent_{i:06}"),
        model: "models/walker.gltf".to_owned(),
        graph: "graphs/walker.atl".to_owned(),
        params: vec![("speed".to_owned(), ParamValue::Float(0.3))],
        current: named.clone(),
        fade: None,
    });
    let anim = AnimState {
        graphs: graphs.collect(),
        pending: Vec::new(),
    };
    let text = anim_state_text(&anim).unwrap();
    above_the_default(text.as_bytes());
    let same = anim_state_of("slot", text.as_bytes()).unwrap() == anim;
    assert!(same, "anim");

    let entity = World::new().spawn((LocalTransform::default(),)).unwrap();
    let clock = Clock {
        tick: 5,
        events: (0..MANY / 7)
            .map(|i| {
                let event = Event {
                    kind: i,
                    entity: Some(entity),
                    data: 9,
                };
                (u64::from(5 + i), event)
            })
            .collect(),
        systems: vec![SystemClock {
            name: "costly".to_owned(),
            runs: 4,
            last_run: Some(4),
            deferred_since: None,
        }],
    };
    let text = clock_state_text(&clock).unwrap();
    above_the_default(text.as_bytes());
    let same = clock_state_of("slot", text.as_bytes()).unwrap() == clock;
    assert!(same, "clock");

    let asset = |i: u32| AssetMemory {
        picks: PickState {
            plays: u64::from(i),
            last: Some(i % 3),
            order: vec![0, 1, 2],
        },
        wait: 6,
    };
    let sounds: BTreeMap<_, _> = (0..MANY / 8)
        .map(|i| (format!("sounds/{i}.atl"), asset(i)))
        .collect();
    let text = sound_state_text(&sounds).unwrap();
    above_the_default(text.as_bytes());
    let same = sound_state_of("slot", text.as_bytes()).unwrap() == sounds;
    assert!(same, "sounds");

    // The two sections that cannot grow: at their largest they were never above the bounds.
    let mut game = GameState::default();
    for i in 0..MAX_VALUES {
        assert!(game.set(&format!("value.{i}"), GameValue::Number(i as f64)));
    }
    let text = game_state_text(&game).unwrap();
    assert_eq!(game_state_of("slot", text.as_bytes()).unwrap(), game);
    let text = spawn_state_text(u64::MAX).unwrap();
    assert_eq!(spawn_state_of("slot", text.as_bytes()).unwrap(), u64::MAX);
}

/// `value` in `depth` lists.
fn nested(depth: usize) -> Value {
    (0..depth).fold(Value::UInt(1), |inner, _| Value::List(vec![inner]))
}

#[test]
fn a_resource_too_deep_to_read_back_is_refused_at_the_write() {
    // The document, its list and the entry of the resource are three levels of the 64.
    let deep = |depth| resource_state_text(&[("Tree".to_owned(), nested(depth))]);
    let text = deep(61).unwrap();
    let read = resource_state_of("slot", text.as_bytes()).unwrap();
    assert_eq!(read[0].1, nested(61));
    let error = deep(62).unwrap_err();
    assert_eq!(code(&error), "ATL-FORMAT-0008", "{error}");
    assert!(error.to_string().contains("64"), "{error}");
}

#[test]
fn a_number_that_is_not_finite_is_refused_at_the_write() {
    let mut bodies = motion(3);
    if let Some(body) = bodies.bodies.get_mut(&(1, 0)) {
        body.linear.x = atlas_math::Real::NAN;
    }
    let error = physics_state_bytes(&bodies, &[7]).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0011", "{error}");
    assert!(error.to_string().contains("`linear`"), "{error}");
    let call = ParamCall::Float("speed".to_owned(), f64::INFINITY);
    let anim = AnimState {
        graphs: Vec::new(),
        pending: vec![((1, 0), call)],
    };
    let error = anim_state_text(&anim).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0011", "{error}");
}

/// The input of `tick` with three actions held.
fn held(tick: u64) -> TickInput {
    let mut input = TickInput::new(tick);
    for name in ["jump", "run", "use"] {
        let sample = ActionSample {
            value: 1.0,
            down: true,
            pressed: tick == 0,
            released: false,
        };
        input.actions.insert(name.to_owned(), sample);
    }
    input
}

#[test]
fn a_recording_file_above_the_ceiling_is_refused_before_it_is_read() {
    let folder = Folder::new("", &[]);
    let path = folder.path().join("huge.recording.atl");
    // The length alone: nothing is written in it. Two bytes above, so that the error of a file
    // read up to the ceiling and one byte more is another.
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(MAX_RECORDING_BYTES + 2).unwrap();
    drop(file);
    let error = crate::recorded_values(&path).unwrap_err();
    assert_eq!(code(&error), "ATL-REPLAY-0004");
    assert!(error.to_string().contains("1073741826 bytes"), "{error}");
}

#[test]
fn a_recording_is_written_atomically() {
    let folder = Folder::new("", &[]);
    let file = folder.path().join("play.recording.atl");
    let record = |ticks: u32| {
        let mut run = run_project(folder.path(), |_| {}).unwrap();
        run.record();
        for _ in 0..ticks {
            run.step().unwrap();
        }
        run
    };
    assert!(record(2).write_recording(&file).unwrap());
    let old = std::fs::read(&file).unwrap();
    // A second name of the file: a write over it changes both, a replaced file only one.
    let twin = folder.path().join("twin.atl");
    std::fs::hard_link(&file, &twin).unwrap();
    let mut run = record(3);
    let recorder = run.recorder.as_mut().unwrap();
    recorder.tick_input(&held(9)).unwrap();
    assert!(run.write_recording(&file).unwrap());
    assert_ne!(std::fs::read(&file).unwrap(), old);
    assert_eq!(std::fs::read(&twin).unwrap(), old, "the old file is whole");
    // One that cannot be written leaves the file, and the slots beside it, as they were.
    let now = std::fs::read(&file).unwrap();
    let mut run = record(1);
    let recorder: &mut Recorder = run.recorder.as_mut().unwrap();
    recorder.input(5, nested(80)).unwrap();
    let error = run.write_recording(&file).unwrap_err();
    assert_eq!(code(&error), "ATL-FORMAT-0008", "{error}");
    assert_eq!(std::fs::read(&file).unwrap(), now);
}
