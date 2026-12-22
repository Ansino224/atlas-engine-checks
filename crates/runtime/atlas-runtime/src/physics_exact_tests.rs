//! Exact physics after a load (SV-4, L-save-06): a save holds the backend's whole state, so
//! bodies resting on each other stay asleep, contacts keep their warm starts, and a load plus N
//! ticks is the run that never stopped, bit for bit, in the run in progress and in a new
//! process. An older section still reads, as before, and says so once; a damaged one is refused
//! and the run goes on as it was.

use crate::project::{run_project, ProjectRun};
use crate::run_state_tests::{code, entity, hashes, lines_with, Folder};

fn cube(id: &str, x: f64, y: f64, z: f64) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ position: [{x:?}, {y:?}, {z:?}] }}, \
         RigidBody: {{ kind: \"dynamic\", ccd: false }}, Collider: {{ shape: \"box\", \
         half_extents: {{ x: 0.5, y: 0.5, z: 0.5 }}, radius: 0.0, half_height: 0.0, boxes: [], \
         friction: 0.5, restitution: 0.0, density: 1000.0 }} }},\n"
    )
}

/// A floor; a pile of six boxes dropped onto each other, still tumbling and in contact a second
/// in; and a stack of three boxes that falls asleep on the floor.
fn scene() -> String {
    let mut out = String::from(
        "    { id: \"ent_floor\", transform: { position: [0.0, -0.5, 0.0] }, \
         RigidBody: { kind: \"static\", ccd: false }, Collider: { shape: \"box\", \
         half_extents: { x: 20.0, y: 0.5, z: 20.0 }, radius: 0.0, half_height: 0.0, boxes: [], \
         friction: 0.5, restitution: 0.0, density: 1000.0 } },\n",
    );
    for i in 0..6_u8 {
        let k = f64::from(i);
        out.push_str(&cube(
            &format!("ent_pile{i}"),
            0.3 * (k % 2.0) - 0.15,
            1.0 + 1.3 * k,
            0.2 * (k % 3.0) - 0.2,
        ));
    }
    for i in 0..3_u8 {
        out.push_str(&cube(
            &format!("ent_stack{i}"),
            6.0,
            0.5 + f64::from(i),
            0.0,
        ));
    }
    out
}

fn open(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap()
}

/// Whether the body of `id` is asleep.
fn asleep(run: &ProjectRun, id: &str) -> bool {
    let physics = run.physics().unwrap();
    let body = physics.body_of(entity(run, id)).unwrap();
    physics.backend().body(body).unwrap().sleeping
}

const STACK: [&str; 3] = ["ent_stack0", "ent_stack1", "ent_stack2"];

#[test]
fn bodies_in_contact_go_on_after_a_load_as_the_run_that_never_stopped() {
    let folder = Folder::new(&scene(), &[]);
    for threads in [1, 4] {
        let mut run = open(&folder, threads);
        hashes(&mut run, 60);
        assert!(
            !asleep(&run, "ent_pile3"),
            "the pile still moves at the save"
        );
        run.save_slot("proof").unwrap();
        let whole = hashes(&mut run, 240);
        hashes(&mut run, 50);
        run.load_slot("proof").unwrap();
        let running = hashes(&mut run, 240);
        for (tick, (a, b)) in running.iter().zip(&whole).enumerate() {
            assert_eq!(
                a,
                b,
                "{threads} threads, the run in progress, tick {}",
                60 + tick
            );
        }
        assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
        let mut new = open(&folder, threads);
        new.load_slot("proof").unwrap();
        let fresh = hashes(&mut new, 240);
        for (tick, (a, b)) in fresh.iter().zip(&whole).enumerate() {
            assert_eq!(a, b, "{threads} threads, a new process, tick {}", 60 + tick);
        }
        assert_eq!(new.diagnostic_lines().unwrap(), Vec::<String>::new());
    }
}

#[test]
fn a_stack_asleep_at_the_save_is_asleep_after_the_load() {
    let folder = Folder::new(&scene(), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 400);
    assert!(
        STACK.iter().all(|id| asleep(&run, id)),
        "asleep at the save"
    );
    run.save_slot("still").unwrap();
    let mut new = open(&folder, 1);
    new.load_slot("still").unwrap();
    hashes(&mut run, 1);
    run.load_slot("still").unwrap();
    for loaded in [&mut run, &mut new] {
        assert!(
            STACK.iter().all(|id| asleep(loaded, id)),
            "asleep at the load"
        );
        for tick in 0..30 {
            loaded.step().unwrap();
            for id in STACK {
                assert!(
                    asleep(loaded, id),
                    "{id} asleep {tick} ticks after the load"
                );
            }
        }
    }
}

/// The physics section of `whole` as an older build wrote it: the text alone, version 1.
fn older(whole: &[u8]) -> Vec<u8> {
    let text = whole.split(|b| *b == 0).next().unwrap();
    let text = String::from_utf8(text.to_vec()).unwrap();
    text.replace("physics_state 2", "physics_state 1")
        .into_bytes()
}

#[test]
fn an_older_physics_section_still_reads() {
    let folder = Folder::new(&scene(), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 60);
    run.save_slot("new").unwrap();
    let mut file = folder.slots().read("new").unwrap().file;
    let whole = file.section("physics").unwrap().to_vec();
    file.add_section("physics", older(&whole));
    folder.slots().write(&file).unwrap();
    // A section whose backend's bytes another Rapier release wrote reads the same way.
    let mut foreign = whole;
    let release = foreign.iter().position(|b| *b == 0).unwrap() + 1 + 14;
    foreign[release] = b'9';
    file.add_section("physics", foreign);
    let mut other = file.clone();
    other.slot = "other".to_owned();
    folder.slots().write(&other).unwrap();
    for (slot, why) in [("new", "an older section"), ("other", "rapier 9.36.1")] {
        for loaded in [&mut run, &mut open(&folder, 1)] {
            loaded.diagnostic_lines().unwrap();
            loaded.load_slot(slot).unwrap();
            let lines = lines_with(loaded, "ATL-SAVE-0012");
            assert_eq!(lines.len(), 1, "said once: {lines:?}");
            assert!(
                lines[0].contains("physics") && lines[0].contains(why),
                "{lines:?}"
            );
            // As before: every body is there, with its motion, and the run goes on.
            assert_eq!(loaded.physics().unwrap().bodies(), 10);
            assert!(!asleep(loaded, "ent_pile3"));
            hashes(loaded, 10);
            assert!(
                lines_with(loaded, "ATL-SAVE-0012").is_empty(),
                "once, not every tick"
            );
        }
    }
}

#[test]
fn a_damaged_physics_state_is_refused_and_changes_nothing() {
    let folder = Folder::new(&scene(), &[]);
    let (mut run, mut twin) = (open(&folder, 1), open(&folder, 1));
    hashes(&mut run, 60);
    hashes(&mut twin, 60);
    run.save_slot("good").unwrap();
    hashes(&mut run, 20);
    hashes(&mut twin, 20);
    let mut file = folder.slots().read("good").unwrap().file;
    let mut section = file.section("physics").unwrap().to_vec();
    assert!(
        section.contains(&0),
        "the section holds the backend's state"
    );
    let last = section.len() - 1;
    section[last] ^= 0x40;
    // The container's own hash agrees: only the physics state can find the change.
    file.add_section("physics", section);
    folder.slots().write(&file).unwrap();
    let before = run.state_hash().unwrap();
    let error = run.load_slot("good").unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0010", "{error}");
    assert!(error.to_string().contains("physics"), "{error}");
    assert_eq!(run.state_hash().unwrap(), before, "nothing changed");
    assert_eq!(hashes(&mut run, 30), hashes(&mut twin, 30));
}

#[test]
fn an_entity_refused_a_body_is_not_asked_again_after_a_load() {
    let bad = "    { id: \"ent_broken\", transform: { position: [9.0, 3.0, 0.0] }, \
               RigidBody: { kind: \"dynamic\", ccd: false }, Collider: { shape: \"box\", \
               half_extents: { x: -1.0, y: 0.5, z: 0.5 }, radius: 0.0, half_height: 0.0, \
               boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 } },\n";
    let folder = Folder::new(&format!("{}{bad}", scene()), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 20);
    assert_eq!(
        lines_with(&mut run, "ATL-PHYS-0002").len(),
        1,
        "refused once"
    );
    run.save_slot("refused").unwrap();
    let whole = hashes(&mut run, 20);
    run.load_slot("refused").unwrap();
    assert_eq!(hashes(&mut run, 20), whole);
    assert!(
        lines_with(&mut run, "ATL-PHYS-0002").is_empty(),
        "not asked again after the load"
    );
}

#[test]
fn a_body_whose_entity_left_before_the_save_leaves_with_the_load() {
    let folder = Folder::new(&scene(), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 60);
    // Between ticks, after the last sync: the save names a body whose entity is gone.
    let leaving = entity(&run, "ent_pile5");
    let body = run.physics().unwrap().body_of(leaving).unwrap();
    assert!(run.host.sim_mut().world.despawn(leaving));
    run.save_slot("left").unwrap();
    let whole = hashes(&mut run, 60);
    assert!(run.physics().unwrap().backend().body(body).is_err());
    for loaded in [&mut run, &mut open(&folder, 1)] {
        loaded.load_slot("left").unwrap();
        let physics = loaded.physics().unwrap();
        assert!(
            physics.backend().body(body).is_err(),
            "no body is left behind"
        );
        assert_eq!(physics.bodies(), 9);
        assert_eq!(hashes(loaded, 60), whole);
    }
}
