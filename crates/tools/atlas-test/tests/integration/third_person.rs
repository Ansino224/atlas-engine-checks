//! The sample `samples/third-person` (Gate B): its scenarios `walk_and_collide` (milestone M6)
//! and `animate` (M7) pass through the data runner, at one and at four simulation threads
//! against one golden replay each; the character's mannequin follows its locomotion graph, stands
//! on the capsule's feet facing forward, every one of its clips moves joints, and its
//! feet choose the pinned clips of their sound asset (`footsteps`, M8). The sample is
//! copied to a folder of the test, so the run writes nothing into the repository.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own setup must give"
)]

use std::collections::BTreeSet;
use std::path::Path;

use crate::common::Scratch;
use crate::pictures;

use atlas_ecs::Entity;
use atlas_reflect::Value;
use atlas_runtime::project::{run_project, ProjectRun};
use atlas_runtime::{Animations, Animator, SceneId, SoundBook, SoundCommands, SoundHandle};
use atlas_scene::WorldMatrix;
use atlas_test::{GoldenReplay, Options, Scenario, Status, StepKind};

/// The adapter the pictures of the sample were taken on: WARP, the software adapter of Windows.
const PICTURES_KEY: &str = "software-dx12";

/// The sample, from this package's folder.
pub(crate) fn sample() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/third-person")
}

/// An entity of a scene text, as the Hierarchy shows it.
pub(crate) struct Row {
    pub(crate) id: String,
    /// The name, or the id without one.
    pub(crate) name: String,
    pub(crate) parent: Option<String>,
    /// Its components, with their values.
    pub(crate) components: Value,
}

impl Row {
    /// Whether the entity has the component `name`.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.components.field(name).is_some()
    }
}

/// The items of a list; none for another value.
fn items(value: &Value) -> Vec<Value> {
    match value {
        Value::List(items) => items.clone(),
        _ => Vec::new(),
    }
}

/// The rows of the scene text `text`, in file order.
pub(crate) fn scene_rows(text: &str) -> Vec<Row> {
    let doc = atlas_format::parse("scene.atl", text, &atlas_format::Limits::default()).unwrap();
    let word = |value: &Value, field: &str| match value.field(field) {
        Some(Value::Str(text)) => Some(text.clone()),
        _ => None,
    };
    let list = |field: &str| items(doc.value.field(field).unwrap());
    let relations = list("relations");
    let parent = |id: &str| {
        relations
            .iter()
            .filter(|r| word(r, "kind").as_deref() == Some("parent"))
            .find(|r| word(r, "from").as_deref() == Some(id))
            .and_then(|r| word(r, "to"))
    };
    list("entities")
        .into_iter()
        .map(|entity| {
            let id = word(&entity, "id").unwrap();
            Row {
                name: word(&entity, "name").unwrap_or_else(|| id.clone()),
                parent: parent(&id),
                id,
                components: entity,
            }
        })
        .collect()
}

/// The scene shows the five default sections and nothing else at its root, in their order, each
/// with its kinds, and every other entity is under one of them.
pub(crate) fn has_the_five_sections(rows: &[Row]) {
    let roots: Vec<(&str, Vec<Value>)> = rows
        .iter()
        .filter(|r| r.parent.is_none())
        .map(|r| {
            let folder = r.components.field("Folder").unwrap();
            let place = folder.field("place").unwrap();
            (r.name.as_str(), items(place))
        })
        .collect();
    let kinds = |names: &[&str]| -> Vec<Value> {
        let text = |name: &&str| Value::Str((*name).to_owned());
        names.iter().map(text).collect()
    };
    let world = [
        "character",
        "drawn",
        "physics",
        "effect",
        "script",
        "group",
        "empty",
    ];
    assert_eq!(
        roots,
        [
            ("World", kinds(&world)),
            ("Lighting", kinds(&["light", "environment"])),
            ("Cameras", kinds(&["camera"])),
            ("Interface", kinds(&["interface"])),
            ("Audio", kinds(&["audio"])),
        ]
    );
    // What each section holds directly: by component, the kind the section is for.
    for (section, component) in [
        ("Lighting", "Environment"),
        ("Cameras", "Camera"),
        ("Interface", "UiScreen"),
    ] {
        let id = &rows.iter().find(|r| r.name == section).unwrap().id;
        for row in rows {
            let inside = row.parent.as_ref() == Some(id);
            assert_eq!(inside, row.has(component), "{} in {section}", row.id);
        }
    }
}

/// The names two entities with one parent share.
pub(crate) fn repeated_sibling_names(rows: &[Row]) -> Vec<&str> {
    let mut seen = BTreeSet::new();
    rows.iter()
        .filter(|r| !seen.insert((&r.parent, &r.name)))
        .map(|r| r.name.as_str())
        .collect()
}

/// Copies the folder `from` into `to`.
pub(crate) fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A copy of the sample.
pub(crate) fn sample_copy(tag: &str) -> Scratch {
    let scratch = Scratch::new(tag);
    copy(&sample(), scratch.path());
    assert!(
        !scratch.path().join("Cargo.toml").exists(),
        "the sample is a data project"
    );
    scratch
}

/// The scenario `name` of the sample passes, at one and at four threads, with no warning or
/// coded error in its log.
pub(crate) fn passes_at_one_and_four_threads(scratch: &Scratch, name: &str) {
    let file = format!("tests/{name}.scenario.atl");
    let scenario = Scenario::from_atl(&file, &scratch.read(&file)).unwrap();
    assert_eq!(
        scenario.threads,
        [1, 4],
        "the scenario compares 1 and N threads"
    );
    let options = Options {
        filter: Some(name.to_owned()),
        ..Options::default()
    };
    let key = pictures::key().unwrap_or_default();
    let report = pictures::harness().run_folder(scratch.path(), &options);
    assert_eq!(report.cases.len(), 1, "{:?}", report.cases);
    let case = &report.cases[0];
    let passed = if key == PICTURES_KEY {
        Status::Passed
    } else {
        // Its pictures have no reference for this adapter, or there is none.
        case.status
    };
    assert_eq!(case.status, passed, "{:?}\n{:#?}", case.message, case.log);
    assert!(
        matches!(case.status, Status::Passed | Status::Skipped),
        "{:?}",
        case.message
    );
    let counts: Vec<&String> = case
        .log
        .iter()
        .filter(|l| l.starts_with("threads "))
        .collect();
    assert_eq!(counts, ["threads 1", "threads 4"]);
    let warnings: Vec<&String> = case
        .log
        .iter()
        .filter(|l| l.contains("warning") || l.contains("ATL-"))
        .filter(|l| key == PICTURES_KEY || !l.contains("ATL-TEST-001"))
        .collect();
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn third_person_walk_and_collide_passes_at_one_and_four_threads() {
    passes_at_one_and_four_threads(&sample_copy("third-person"), "walk_and_collide");
}

#[test]
fn third_person_animate_passes_at_one_and_four_threads() {
    let scratch = sample_copy("third-person-animate");
    passes_at_one_and_four_threads(&scratch, "animate");
    // The replay keeps the pose hash of every tick.
    let file = "tests/replays/animate.atl";
    let golden = GoldenReplay::from_atl(file, &scratch.read(file)).unwrap();
    let text = scratch.read("tests/animate.scenario.atl");
    let ticks = Scenario::from_atl("animate", &text).unwrap().total_ticks();
    let recorded: Vec<u64> = golden.checkpoints.iter().map(|c| c.tick).collect();
    assert_eq!(recorded, (1..=ticks).collect::<Vec<_>>());
    for checkpoint in &golden.checkpoints {
        assert_eq!(checkpoint.state.len(), 1);
        assert_eq!(checkpoint.state[0].entity, "ent_mannequin1");
        assert_eq!(checkpoint.state[0].field, "Animator.pose_hash");
    }
    let hashes: BTreeSet<&str> = golden.checkpoints.iter().map(|c| c.hash.as_str()).collect();
    assert!(
        hashes.len() as u64 > ticks / 2,
        "the pose moves: {} hashes in {ticks} ticks",
        hashes.len()
    );
}

/// The scenario `animate` with `change` made to its text, without its trace and its thread
/// counts (its other test has them), up to its last picture.
fn pictured(scratch: &Scratch, change: impl Fn(String) -> String) -> Scenario {
    let text = change(scratch.read("tests/animate.scenario.atl"));
    let mut scenario = Scenario::from_atl("animate", &text).unwrap();
    scenario.threads.clear();
    scenario.trace = None;
    let last = scenario
        .steps
        .iter()
        .rposition(|s| matches!(s.kind, StepKind::Capture(_)))
        .unwrap();
    scenario.steps.truncate(last + 1);
    scenario
}

#[test]
fn third_person_animate_matches_its_pictures() {
    let scratch = sample_copy("third-person-pictures");
    let scenario = pictured(&scratch, |text| text);
    let taken: Vec<(String, u64)> = scenario
        .steps
        .iter()
        .filter_map(|s| match &s.kind {
            StepKind::Capture(c) => Some((c.name.clone(), c.tick)),
            _ => None,
        })
        .collect();
    let expected = [("animate_walk", 282), ("animate_jump", 330)];
    assert_eq!(taken, expected.map(|(n, t)| (n.to_owned(), t)));
    for (name, _) in &taken {
        let file = format!("tests/images/{name}.{PICTURES_KEY}.png");
        assert!(scratch.path().join(&file).is_file(), "{file}");
    }
    let Some(key) = pictures::key() else { return };
    let harness = pictures::harness();
    let run =
        |scenario: &Scenario| harness.run(scratch.path(), "animate", scenario, &Options::default());
    let case = run(&scenario);
    if key != PICTURES_KEY {
        assert_eq!(case.status, Status::Skipped, "{:?}", case.message);
        return;
    }
    assert_eq!(case.status, Status::Passed, "{:?}", case.message);
    // The pictures see the motion: six ticks earlier in the jump is another picture, and so is
    // the walk half a step later.
    for (from, to, capture, at) in [
        (
            "rise\", wait: { ticks: 29",
            "rise\", wait: { ticks: 23",
            "tick: 330",
            "tick: 324",
        ),
        (
            "walk\", wait: { ticks: 42",
            "walk\", wait: { ticks: 48",
            "tick: 282",
            "tick: 288",
        ),
    ] {
        let mut other = pictured(&scratch, |text| {
            assert!(text.contains(from) && text.contains(capture), "{from}");
            let text = text.replace(from, to).replace(capture, at);
            if at == "tick: 288" {
                text.replace(
                    "walk_on\", wait: { ticks: 18",
                    "walk_on\", wait: { ticks: 12",
                )
            } else {
                text
            }
        });
        // The first picture that moved ends the case: the other is the same either way.
        other.steps.truncate(
            other
                .steps
                .iter()
                .position(|s| matches!(&s.kind, StepKind::Capture(c) if at.ends_with(&c.tick.to_string())))
                .unwrap()
                + 1,
        );
        let case = run(&other);
        assert_eq!(case.status, Status::Failed, "{at}");
        let message = case.message.unwrap();
        assert!(message.contains("ATL-TEST-0009"), "{message}");
    }
}

/// The entity with the scene id `id`.
fn entity(run: &ProjectRun, id: &str) -> Entity {
    let world = &run.host().sim().world;
    let found = world
        .iter_entities()
        .find(|&e| world.get::<SceneId>(e).is_some_and(|s| s.0 == id));
    assert!(found.is_some(), "there is no entity {id}");
    found.unwrap()
}

/// Each joint's translation and rotation.
type Joints = Vec<([f32; 3], [f32; 4])>;

/// The pose of the animator of `entity` at the last tick.
fn joints(run: &ProjectRun, entity: Entity) -> Joints {
    let animations = run.host().sim().resources.get::<Animations>().unwrap();
    let pose = animations.pose(entity).unwrap();
    pose.translations()
        .iter()
        .copied()
        .zip(pose.rotations().iter().copied())
        .collect()
}

/// How far `value` goes over `poses`.
fn range(poses: &[Joints], value: impl Fn(&Joints) -> f32) -> f32 {
    let values: Vec<f32> = poses.iter().map(value).collect();
    values.iter().copied().fold(f32::MIN, f32::max)
        - values.iter().copied().fold(f32::MAX, f32::min)
}

/// The tick at which the step `id` is reached.
fn tick_of(scenario: &Scenario, id: &str) -> u64 {
    let at = scenario
        .steps
        .iter()
        .position(|s| s.id.as_deref() == Some(id))
        .unwrap();
    scenario.steps[..at]
        .iter()
        .map(|s| match s.kind {
            StepKind::Wait { ticks } => ticks,
            _ => 0,
        })
        .sum()
}

#[test]
fn the_character_walks_jumps_and_lands_on_the_locomotion_graph() {
    let scratch = sample_copy("third-person-graph");
    let text = scratch.read("tests/animate.scenario.atl");
    let scenario = Scenario::from_atl("animate", &text).unwrap();
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    run.replay(&scenario.recording().unwrap()).unwrap();
    let (character, mannequin) = (entity(&run, "ent_player1"), entity(&run, "ent_mannequin1"));
    // Each state with the tick it starts at and the height of the character then.
    let mut states: Vec<(String, u64, _)> = Vec::new();
    let mut poses = Vec::new();
    for tick in 1..=scenario.total_ticks() {
        run.step().unwrap();
        let lines = run.diagnostic_lines().unwrap();
        assert!(lines.is_empty(), "{lines:?}");
        let sim = run.host().sim();
        let hash = |e| sim.world.get::<Animator>(e).unwrap().pose_hash;
        assert_eq!(hash(character), hash(mannequin), "one pose, tick {tick}");
        let state = sim
            .resources
            .get::<Animations>()
            .and_then(|a| a.graph_state(mannequin))
            .unwrap();
        if states.last().is_none_or(|(last, ..)| last != state) {
            let height = sim.world.get::<WorldMatrix>(character).unwrap().0.w_axis.y;
            states.push((state.to_owned(), tick, height));
        }
        poses.push(joints(&run, mannequin));
    }
    let names: Vec<&str> = states.iter().map(|(name, ..)| name.as_str()).collect();
    assert_eq!(
        names,
        ["idle", "walk", "jump", "walk", "idle", "jump", "idle"],
        "{states:?}"
    );
    // The walk starts with the stick, not with the ride on the platform; a jump starts on the
    // tick of the press, plays its clip (0.8 s) and is left on the ground only.
    assert!(states[1].1 > tick_of(&scenario, "half_stick"), "{states:?}");
    for (jump, step) in [(2, "jump"), (5, "jump_again")] {
        assert_eq!(states[jump].1, tick_of(&scenario, step) + 1, "{states:?}");
        let (_, left, height) = &states[jump + 1];
        assert!(*left >= states[jump].1 + 48, "{states:?}");
        assert!((height - 0.92).abs() < 0.001, "left in the air: {states:?}");
    }
    // The walk swings the left leg by the speed: not at rest, about half at half the stick. (A
    // joint's index is its row in the generator's table, 7 is UpperLeg.L.)
    let swing = |from: &str, skip: u64| {
        let from = usize::try_from(tick_of(&scenario, from) + skip).unwrap();
        range(&poses[from..from + 48], |p| p[7].1[0])
    };
    let (rest, half, full) = (
        swing("idle", 0),
        swing("half_stick", 12),
        swing("full_stick", 12),
    );
    assert!(rest < 0.001, "{rest}");
    assert!(full > 0.35, "{full}");
    assert!(half > 0.3 * full && half < 0.7 * full, "{half} of {full}");
}

/// The clips the feet choose in the scenario `footsteps` at `threads` simulation threads: the
/// tick of the play and the clip (0 the step, 1 the impact).
fn footsteps(scratch: &Scratch, threads: usize) -> Vec<(u64, u32)> {
    let text = scratch.read("tests/footsteps.scenario.atl");
    let scenario = Scenario::from_atl("footsteps", &text).unwrap();
    let mut run = run_project(scratch.path(), |p| {
        p.threads(threads);
    })
    .unwrap();
    run.replay(&scenario.recording().unwrap()).unwrap();
    let (mut heard, mut last) = (Vec::new(), SoundHandle(0));
    for tick in 0..scenario.total_ticks() {
        run.step().unwrap();
        let resources = &run.host().sim().resources;
        let now = resources.get::<SoundCommands>().unwrap().last();
        let book = resources.get::<SoundBook>().unwrap();
        for handle in last.0 + 1..=now.0 {
            heard.push((tick, book.clip(SoundHandle(handle)).unwrap()));
        }
        last = now;
    }
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
    heard
}

#[test]
fn third_person_footsteps_choose_the_pinned_clips_at_one_and_four_threads() {
    let scratch = sample_copy("third-person-footsteps");
    passes_at_one_and_four_threads(&scratch, "footsteps");
    let one = footsteps(&scratch, 1);
    assert_eq!(one, FOOTSTEPS);
    assert_eq!(one, footsteps(&scratch, 4));
}

/// The tick and the clip of each step of the scenario `footsteps`, of its landing and of the step
/// after it (since fix-gravity, 2026-12-11, the jump lands at tick 300, 17 ticks sooner, and the
/// walk goes on for one more stride before the stick is let go).
const FOOTSTEPS: [(u64, u32); 11] = [
    (54, 0),
    (78, 0),
    (102, 0),
    (126, 1),
    (150, 0),
    (174, 0),
    (198, 0),
    (222, 0),
    (246, 0),
    (300, 1),
    (325, 0),
];

#[test]
fn the_mannequin_stands_on_the_capsule_s_feet_and_faces_forward() {
    let scratch = sample_copy("third-person-place");
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    run.step().unwrap();
    let matrix = |id: &str| {
        let at = entity(&run, id);
        run.host().sim().world.get::<WorldMatrix>(at).unwrap().0
    };
    let (character, mannequin) = (matrix("ent_player1"), matrix("ent_mannequin1"));
    let up = character.w_axis - mannequin.w_axis;
    assert!(
        (up.y - 0.92).abs() < 1e-6 && up.x.abs() < 1e-6 && up.z.abs() < 1e-6,
        "{up:?}"
    );
    // The model's front (+z) is the character's forward (-z).
    let facing = mannequin.z_axis + character.z_axis;
    assert!(
        facing.x.abs() + facing.y.abs() + facing.z.abs() < 1e-6,
        "{facing:?}"
    );
    // It is drawn skinned: the picture carries the palette of its eleven joints.
    let skins = run.extract().skins;
    assert_eq!(skins.len(), 1);
    assert_eq!(skins[0].1.len(), 11);
}

/// The clips of the mannequin: the seconds each lasts and the joints it moves, by their row in
/// the generator's table (Hips, Spine, Head, UpperArm.L, LowerArm.L, UpperArm.R, LowerArm.R,
/// UpperLeg.L, LowerLeg.L, UpperLeg.R, LowerLeg.R).
const CLIPS: [(&str, f64, &[usize]); 3] = [
    ("Idle", 2.0, &[0, 1, 2, 3, 5]),
    ("Walk", 0.8, &[0, 1, 3, 4, 5, 6, 7, 8, 9, 10]),
    ("Jump", 0.8, &[0, 1, 3, 5, 7, 8, 9, 10]),
];

#[test]
fn every_mannequin_clip_moves_joints() {
    for (clip, seconds, expected) in CLIPS {
        let scratch = sample_copy("third-person-clip");
        scratch.write(
            "scenes/course.atl",
            &format!(
                "//! atlas scene 1\n{{ entities: [ {{ id: \"ent_clip1\", transform: {{ position: [0.0, 0.0, 0.0] }}, \
                 Animator: {{ skeleton: \"models/mannequin.glb\", clip: \"{clip}\", time: 0.0, pose_hash: 0 }} }} ] }}\n"
            ),
        );
        let mut run = run_project(scratch.path(), |_| {}).unwrap();
        let animated = entity(&run, "ent_clip1");
        let mut poses = Vec::new();
        for _ in 0..(seconds * 60.0).round() as usize {
            run.step().unwrap();
            poses.push(joints(&run, animated));
        }
        assert_eq!(poses[0].len(), 11, "{clip}");
        // A joint moves when it goes nine millimetres or turns a degree (0.0087 is the sine of
        // half of one).
        let moved: Vec<usize> = (0..11)
            .filter(|&j| {
                (0..3).any(|i| range(&poses, |p| p[j].0[i]) >= 0.009)
                    || (0..4).any(|i| range(&poses, |p| p[j].1[i]) >= 0.0087)
            })
            .collect();
        assert_eq!(moved, expected, "{clip}");
    }
}

/// HO-8: the course opens as a short tree, and no two rows of one parent have the same name.
#[test]
fn course_has_no_repeated_sibling_names() {
    let text = std::fs::read_to_string(sample().join("scenes/course.atl")).unwrap();
    let rows = scene_rows(&text);
    has_the_five_sections(&rows);
    assert_eq!(repeated_sibling_names(&rows), Vec::<&str>::new());
    let crates: Vec<&str> = rows
        .iter()
        .map(|r| r.name.as_str())
        .filter(|n| n.starts_with("Crate 0.5 m"))
        .collect();
    assert_eq!(
        crates,
        [
            "Crate 0.5 m 1",
            "Crate 0.5 m 2",
            "Crate 0.5 m 3",
            "Crate 0.5 m 4"
        ]
    );
}
