//! The sample `samples/feature-lab`: one zone per merged engine feature, walked by the
//! mannequin character of `samples/third-person`. The project loads with every zone's sign and no
//! diagnostic, and each zone's scenario passes at one and at four threads against its golden
//! replay; the feet play the same clips at both counts and the crowd is drawn. The sample is
//! copied to a folder of the test, so the run writes nothing into the repository.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own setup must give"
)]

use std::path::Path;

use crate::common::Scratch;
use crate::pictures;
use crate::third_person::{copy, has_the_five_sections, repeated_sibling_names, scene_rows, Row};

use atlas_ecs::Entity;
use atlas_runtime::project::{run_project, LocalTransform, ProjectRun};
use atlas_runtime::{Physics, SceneId, SoundCommands};
use atlas_test::{Harness, Options, Scenario, Status};

#[path = "../../../../../samples/feature-lab/loads/src/loads.rs"]
mod loads;

/// The zones of the lab: the scenario of each, and the codes its log may hold (a zone that
/// shows a warning on purpose names it).
const ZONES: [(&str, &[&str]); 12] = [
    ("stairs_and_slopes", &[]),
    ("materials", &[]),
    ("platforms", &[]),
    ("teleport", &[]),
    ("world_bounds", &[]),
    ("animation", &[]),
    ("sound_and_hud", &[]),
    ("crowd", &[]),
    ("body_parameters", &[]),
    ("menus", &[]),
    ("shift_lock", &[]),
    ("surfaces", &[]),
];

/// A copy of the sample.
fn lab_copy(tag: &str) -> Scratch {
    let scratch = Scratch::new(tag);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/feature-lab"),
        scratch.path(),
    );
    scratch
}

/// A copy of a zone that is a project of its own inside the lab.
fn own_project(zone: &str) -> Scratch {
    let scratch = Scratch::new(&format!("feature-lab-{zone}"));
    let lab = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/feature-lab");
    copy(&lab.join(zone), scratch.path());
    scratch
}

/// The zone's scenario passes at one and at four threads, with no warning or coded error in
/// its log but the codes it names.
fn zone_passes(name: &str) {
    let (_, allowed) = ZONES.iter().find(|(zone, _)| *zone == name).unwrap();
    let scratch = lab_copy(&format!("feature-lab-{name}"));
    scenario_passes(&scratch, name, allowed);
}

/// The scenario `name` of the project in `scratch` passes as [`zone_passes`] says.
fn scenario_passes(scratch: &Scratch, name: &str, allowed: &[&str]) {
    scenario_passes_with(&pictures::harness(), scratch, name, allowed);
}

/// The same, on a harness of the test (a native project has a setup).
fn scenario_passes_with(harness: &Harness, scratch: &Scratch, name: &str, allowed: &[&str]) {
    let file = format!("tests/{name}.scenario.atl");
    let scenario = Scenario::from_atl(&file, &scratch.read(&file)).unwrap();
    assert_eq!(scenario.threads, [1, 4], "{name} compares 1 and N threads");
    let options = Options {
        filter: Some(name.to_owned()),
        ..Options::default()
    };
    let report = harness.run_folder(scratch.path(), &options);
    assert_eq!(report.cases.len(), 1, "{:?}", report.cases);
    let case = &report.cases[0];
    assert_eq!(
        case.status,
        Status::Passed,
        "{:?}\n{:#?}",
        case.message,
        case.log
    );
    let counts: Vec<&String> = case
        .log
        .iter()
        .filter(|l| l.starts_with("threads "))
        .collect();
    assert_eq!(counts, ["threads 1", "threads 4"]);
    let unexpected: Vec<&String> = case
        .log
        .iter()
        .filter(|l| l.contains("warning") || l.contains("ATL-"))
        .filter(|l| !allowed.iter().any(|code| l.contains(code)))
        .collect();
    assert!(unexpected.is_empty(), "{unexpected:?}");
    for code in allowed {
        assert!(
            case.log.iter().any(|l| l.contains(code)),
            "{name} shows {code}: {:#?}",
            case.log
        );
    }
}

/// The entity with the scene id `id`, if the world has it.
fn find(run: &ProjectRun, id: &str) -> Option<Entity> {
    let world = &run.host().sim().world;
    world
        .iter_entities()
        .find(|&e| world.get::<SceneId>(e).is_some_and(|s| s.0 == id))
}

#[test]
fn feature_lab_loads_with_a_sign_for_every_zone() {
    let scratch = lab_copy("feature-lab-load");
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
    for sign in [
        "stairs",
        "materials",
        "ice",
        "glue",
        "rubber",
        "platforms",
        "teleport",
        "bounds",
        "anim",
        "sound",
        "crowd",
        "bodies",
        "menu",
        "shiftlock",
    ] {
        assert!(
            find(&run, &format!("ent_sign{sign}")).is_some(),
            "{sign} has a sign"
        );
        let model = format!("models/signs/{sign}.glb");
        assert!(scratch.path().join(&model).is_file(), "{model}");
    }
    // Every zone has its scenario, and every scenario is a zone of the table.
    let mut scenarios: Vec<String> = std::fs::read_dir(scratch.path().join("tests"))
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".scenario.atl").map(str::to_owned)
        })
        .collect();
    scenarios.sort();
    let mut zones: Vec<&str> = ZONES.iter().map(|(zone, _)| *zone).collect();
    zones.sort_unstable();
    assert_eq!(scenarios, zones);
}

/// The rows of the lab's scene.
fn lab_rows() -> Vec<Row> {
    let lab = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/feature-lab");
    scene_rows(&std::fs::read_to_string(lab.join("scenes/lab.atl")).unwrap())
}

#[test]
fn feature_lab_has_five_sections() {
    let rows = lab_rows();
    has_the_five_sections(&rows);
    assert_eq!(repeated_sibling_names(&rows), Vec::<&str>::new());
}

/// HO-8: World holds the ground and the zones, one Group each, and the character. Every Group
/// stays at the origin, so the local place of what is in it, which the scripts read and write,
/// is its world place.
#[test]
fn every_feature_lab_zone_is_a_group_in_world() {
    let rows = lab_rows();
    let world = &rows.iter().find(|r| r.name == "World").unwrap().id;
    let (groups, others): (Vec<&Row>, Vec<&Row>) = rows
        .iter()
        .filter(|r| r.parent.as_ref() == Some(world))
        .partition(|r| r.has("Group"));
    let others: Vec<&str> = others.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(others, ["ent_player1"]);
    let names: Vec<&str> = groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Ground",
            "Stairs and slopes",
            "Materials",
            "Platforms",
            "Teleport",
            "Bounds",
            "Animation",
            "Sound and HUD",
            "Bodies",
            "Menus",
            "Crowd",
            "Shift lock",
            "Surfaces",
        ]
    );
    assert_eq!(groups.len(), ZONES.len() + 1, "the ground and every zone");
    for group in rows.iter().filter(|r| r.has("Group")) {
        assert!(!group.has("transform"), "{} is at the origin", group.id);
    }
    // Each zone has its sign and its post directly inside, and no sign is outside a zone.
    for zone in &groups[1..] {
        let inside = |part: &str| {
            let prefix = format!("ent_{part}");
            let parts = rows.iter().filter(|r| r.id.starts_with(&prefix));
            parts
                .filter(|r| r.parent.as_ref() == Some(&zone.id))
                .count()
        };
        assert!(inside("sign") >= 1, "{} has its sign", zone.name);
        assert_eq!(inside("sign"), inside("post"), "{}", zone.name);
    }
    for sign in rows.iter().filter(|r| r.name.starts_with("Sign")) {
        let zone = groups[1..]
            .iter()
            .any(|g| Some(&g.id) == sign.parent.as_ref());
        assert!(zone, "{} is in a zone", sign.id);
    }
}

#[test]
fn feature_lab_stairs_and_slopes() {
    zone_passes("stairs_and_slopes");
}

#[test]
fn feature_lab_materials() {
    zone_passes("materials");
}

#[test]
fn feature_lab_platforms() {
    zone_passes("platforms");
}

#[test]
fn feature_lab_teleport() {
    zone_passes("teleport");
}

/// Owner bug (2026-12-06): the pit crate was removed at the kill height and never came back, so
/// the zone could be tried once. `scripts/pitcrate.as` now catches it in the pit and puts it back
/// by the pit; the scenario pushes it in twice. Both entities stay and the run reports nothing.
#[test]
fn feature_lab_world_bounds_brings_the_crate_and_the_player_back() {
    zone_passes("world_bounds");
    let scratch = lab_copy("feature-lab-bounds");
    let text = scratch.read("tests/world_bounds.scenario.atl");
    let scenario = Scenario::from_atl("world_bounds", &text).unwrap();
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    run.replay(&scenario.recording().unwrap()).unwrap();
    for _ in 0..scenario.total_ticks() {
        run.step().unwrap();
    }
    assert!(find(&run, "ent_cratepit").is_some(), "the crate is back");
    assert!(find(&run, "ent_player1").is_some(), "and the character");
    let lines = run.diagnostic_lines().unwrap();
    assert!(
        lines.is_empty(),
        "nothing reaches the kill height: {lines:?}"
    );
}

#[test]
fn feature_lab_body_parameters() {
    zone_passes("body_parameters");
}

#[test]
fn feature_lab_shift_lock() {
    zone_passes("shift_lock");
}

#[test]
fn feature_lab_animation() {
    zone_passes("animation");
}

/// How many sounds the scenario `sound_and_hud` plays at `threads` simulation threads.
fn sounds_played(scratch: &Scratch, threads: usize) -> u64 {
    let text = scratch.read("tests/sound_and_hud.scenario.atl");
    let scenario = Scenario::from_atl("sound_and_hud", &text).unwrap();
    let mut run = run_project(scratch.path(), |p| {
        p.threads(threads);
    })
    .unwrap();
    run.replay(&scenario.recording().unwrap()).unwrap();
    for _ in 0..scenario.total_ticks() {
        run.step().unwrap();
    }
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
    let resources = &run.host().sim().resources;
    resources.get::<SoundCommands>().unwrap().last().0
}

#[test]
fn feature_lab_sound_and_hud_plays_the_same_feet_at_one_and_four_threads() {
    zone_passes("sound_and_hud");
    let scratch = lab_copy("feature-lab-sound");
    let one = sounds_played(&scratch, 1);
    // Four strides of 1.6 m in 6 m of walk and the landing.
    assert!(one >= 4, "{one} sounds");
    assert_eq!(one, sounds_played(&scratch, 4));
}

#[test]
fn feature_lab_crowd_draws_every_pillar() {
    zone_passes("crowd");
    let scratch = lab_copy("feature-lab-crowd");
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    run.step().unwrap();
    let pillars = (0..144)
        .filter(|i| find(&run, &format!("ent_crowd{i:03}")).is_some())
        .count();
    assert_eq!(pillars, 144);
    let drawn = run.extract().items().len();
    assert!(drawn > 144, "{drawn} items drawn");
}

/// SH-4: the four rocks are one model, each drawn with the material its `Mesh` names.
#[test]
fn feature_lab_surfaces_draws_each_rock_with_its_material() {
    zone_passes("surfaces");
    let scratch = lab_copy("feature-lab-surfaces");
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    run.step().unwrap();
    let names: std::collections::BTreeSet<String> = run
        .extract()
        .items()
        .iter()
        .filter_map(|i| run.draw_table().material(i.item.material?))
        .filter(|name| name.starts_with("material/"))
        .map(str::to_owned)
        .collect();
    assert_eq!(names.len(), 4, "{names:?}");
}

#[test]
fn feature_lab_menus_open_with_pause_and_load_only_a_saved_slot() {
    zone_passes("menus");
}

/// The zone of AN-8 is a project of its own inside the lab (`root_motion/`): the lab's
/// character script ticks every entity with an `Animator`, and no script can leave one out.
#[test]
fn feature_lab_root_motion_walks_by_its_clips() {
    let scratch = own_project("root_motion");
    scenario_passes(&scratch, "root_motion", &[]);
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
    let skins = run.extract().skins.len();
    assert_eq!(skins, 2, "both figures are drawn in their pose");
}

/// The zone of NAV-3 is a project of its own too (`path_follow/`): the lab's scripts tick every
/// entity with a `CharacterController`.
#[test]
fn feature_lab_path_follow_walks_round_the_wall_and_says_when_it_cannot() {
    let scratch = own_project("path_follow");
    scenario_passes(&scratch, "path_follow", &[]);
}

/// The zone of PH-12 and PH-13 is a project of its own too (`joints/`): its bodies stay out of
/// the replays of the other zones.
#[test]
fn feature_lab_joints_hold_drive_and_break() {
    let scratch = own_project("joints");
    scenario_passes(&scratch, "joints", &[]);
}

/// The zone of PH-14 is a project of its own too (`one_way/`), like the joints.
#[test]
fn feature_lab_one_way_shelves_hold_from_above_and_carry() {
    let scratch = own_project("one_way");
    scenario_passes(&scratch, "one_way", &[]);
}

/// The zone of SCP-5 is a project of its own too (`camera_stack/`): a camera layer draws over
/// the whole window, in every zone of the lab.
#[test]
fn feature_lab_camera_stack_draws_the_gauge_over_the_world() {
    let scratch = own_project("camera_stack");
    scenario_passes(&scratch, "camera_stack", &[]);
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
}

/// Steps `run` once; nothing may have been reported.
fn quiet_step(run: &mut ProjectRun) {
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
}

/// The zone of the behaviour scripts (`behaviours/`). The scenario reads the entities of the scene;
/// the ones of the prefab are here, by their place: the instance has the speed of its override and
/// the spawner made three copies.
#[test]
fn feature_lab_behaviours_give_each_entity_its_own_values() {
    let scratch = own_project("behaviours");
    scenario_passes(&scratch, "behaviours", &[]);
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    let at_z = |run: &mut ProjectRun, z: f64| -> Vec<f64> {
        let places = run.places().unwrap().into_iter();
        places
            .filter(|(_, at)| (at[2] - z).abs() < 1e-9)
            .map(|(_, at)| at[0])
            .collect()
    };
    for _ in 0..30 {
        quiet_step(&mut run);
    }
    // Half a second at 6 m/s, where the prefab says 1.5.
    let instance = at_z(&mut run, 1.0);
    assert!(
        instance.len() == 1 && (instance[0] - 3.0).abs() < 1e-9,
        "{instance:?}"
    );
    for _ in 30..240 {
        quiet_step(&mut run);
    }
    for z in [3.2, 4.4, 5.6] {
        assert_eq!(at_z(&mut run, z).len(), 1, "a copy at {z}");
    }
    assert!(at_z(&mut run, 6.8).is_empty(), "three copies and no more");
}

/// The zone of the engine's own language (`atlasscript/`). Its two rows are as high at every tick,
/// and the crates are taken away by a script in a project without prefabs.
#[test]
fn feature_lab_atlasscript_moves_as_the_other_language_and_empties_its_bin() {
    let scratch = own_project("atlasscript");
    scenario_passes(&scratch, "atlasscript", &[]);
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    let height = |run: &ProjectRun, id: &str| {
        let world = &run.host().sim().world;
        let entity = find(run, id).unwrap();
        world.get::<LocalTransform>(entity).unwrap().0.translation.y
    };
    assert!(find(&run, "ent_crate5").is_some());
    for tick in 0..600 {
        quiet_step(&mut run);
        for column in 1..=7 {
            let ats = height(&run, &format!("ent_atscol{column}"));
            let other = height(&run, &format!("ent_ascol{column}"));
            assert!((ats - other).abs() < 1e-9, "tick {tick}: {ats} and {other}");
        }
    }
    let left: Vec<u32> = (1..=5)
        .filter(|i| find(&run, &format!("ent_crate{i}")).is_some())
        .collect();
    assert!(left.is_empty(), "crates {left:?} are still there");
}

/// The zone of the loads (`loads/`, OWN-22), a native project: its source is compiled here, as the
/// crowd of `samples/rp1-0` is. In 20 seconds no body is ever faster than the stream that takes it.
#[test]
fn feature_lab_loads_take_a_body_to_the_speed_of_its_medium_and_no_further() {
    let scratch = own_project("loads");
    let harness = Harness::new(loads::setup);
    scenario_passes_with(&harness, &scratch, "loads", &[]);
    let mut run = run_project(scratch.path(), loads::setup).unwrap();
    let mut fastest = [0.0_f64; 2];
    let mut turning = [0.0_f64; 2];
    for _ in 0..1200 {
        quiet_step(&mut run);
        let state = |id: &str| {
            let physics = run.host().sim().resources.get::<Physics>().unwrap();
            let body = physics.body_of(find(&run, id).unwrap()).unwrap();
            physics.backend().body(body).unwrap()
        };
        for (most, id) in fastest
            .iter_mut()
            .zip(["ent_streamlight", "ent_streamheavy"])
        {
            *most = most.max(state(id).linear_velocity.length());
        }
        turning = ["ent_spinner1", "ent_whirl1"].map(|id| state(id).angular_velocity.y);
    }
    assert!(
        fastest.iter().all(|v| (1.5..=2.0 + 1e-6).contains(v)),
        "{fastest:?}"
    );
    // 2 N m against a drag of 1 N m s, and the speed of the whirl.
    assert!((turning[0] - 2.0).abs() < 1e-3, "{turning:?}");
    assert!((turning[1] + 4.0).abs() < 1e-3, "{turning:?}");
}

/// The zone of the still things (`many_still/`, SCL-2 and MV-9): all of them are drawn, and only
/// the camera moves.
#[test]
fn feature_lab_many_still_draws_every_column_under_a_moving_camera() {
    let scratch = own_project("many_still");
    scenario_passes(&scratch, "many_still", &[]);
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    quiet_step(&mut run);
    let before = run.places().unwrap();
    quiet_step(&mut run);
    let after = run.places().unwrap();
    let moved: Vec<&str> = before
        .iter()
        .zip(&after)
        .filter(|(a, b)| a != b)
        .map(|(a, _)| a.0.as_str())
        .collect();
    assert_eq!(moved, ["ent_camera1"]);
    let drawn = run.extract().items().len();
    assert!(drawn > 40_000, "{drawn} items drawn");
}
