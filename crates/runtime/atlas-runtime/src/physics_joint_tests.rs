//! Joints in scenes (PH-12): the `Joint` component makes a joint of the physics world between its
//! entity's body and the one it names, and the joint leaves with the component or either body.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_ecs::Entity;
use atlas_math::{Real, Vec3};
use atlas_scene::LocalTransform;

use crate::physics::{Collider, Joint, Physics, RigidBody};
use crate::project::{run_project, ProjectRun, SceneId};
use crate::run_state_tests::{entity, hashes, lines_with, Folder};

/// A box body; `more` is its other components.
fn body(id: &str, kind: &str, at: [f64; 3], half: [f64; 3], more: &str) -> String {
    format!(
        "    {{ id: \"{id}\", transform: {{ position: [{:?}, {:?}, {:?}] }}, \
         RigidBody: {{ kind: \"{kind}\", ccd: false, linear_damping: 0.5 }}, \
         Collider: {{ shape: \"box\", half_extents: {{ x: {:?}, y: {:?}, z: {:?} }} }}{more} }},\n",
        at[0], at[1], at[2], half[0], half[1], half[2]
    )
}

/// A post and a door on a hinge at its edge, which stops at -20 and 90 degrees.
fn door() -> String {
    let hinge =
        ", Joint: { kind: \"hinge\", other: \"ent_post1\", anchor: { x: -0.6, y: 0.0, z: 0.0 }, \
                 axis: { x: 0.0, y: 1.0, z: 0.0 }, limited: true, min: -20.0, max: 90.0 }";
    body("ent_post1", "static", [0.0, 1.0, 0.0], [0.1, 1.0, 0.1], "")
        + &body(
            "ent_door1",
            "dynamic",
            [0.6, 1.0, 0.0],
            [0.5, 0.9, 0.05],
            hinge,
        )
}

/// A hook and five balls, each on a rope of half a metre to the one before, let go to the side.
fn chain() -> String {
    let mut out = body("ent_hook1", "static", [10.0, 5.0, 0.0], [0.1; 3], "");
    let mut before = "ent_hook1".to_owned();
    for i in 1..=5_u8 {
        let id = format!("ent_bead{i}");
        let rope = format!(", Joint: {{ kind: \"distance\", other: \"{before}\", length: 0.5 }}");
        let at = [10.0 + 0.45 * f64::from(i), 5.0, 0.0];
        out += &body(&id, "dynamic", at, [0.1; 3], &rope);
        before = id;
    }
    out
}

/// Two crates one fixed to the other's corner, a drawer on a slider and a weight on a spring.
fn others() -> String {
    let joint = |text: &str| format!(", Joint: {{ {text} }}");
    body("ent_crate1", "dynamic", [0.0, 4.0, 8.0], [0.5; 3], "")
        + &body(
            "ent_crate2",
            "dynamic",
            [1.0, 5.0, 8.0],
            [0.5; 3],
            &joint(
                "kind: \"fixed\", other: \"ent_crate1\", anchor: { x: -0.5, y: -0.5, z: 0.0 }, other_anchor: { x: 0.5, y: 0.5, z: 0.0 }",
            ),
        )
        + &body(
            "ent_floor1",
            "static",
            [0.0, -0.5, 8.0],
            [9.0, 0.5, 3.0],
            "",
        )
        + &body(
            "ent_drawer1",
            "dynamic",
            [0.0, 1.0, -8.0],
            [0.3; 3],
            &joint(
                "kind: \"slider\", other: \"ent_post1\", other_anchor: { x: 0.0, y: 0.0, z: -8.0 }, axis: { x: 0.0, y: 1.0, z: 0.0 }, limited: true, min: -0.5, max: 0.5",
            ),
        )
        + &body(
            "ent_weight1",
            "dynamic",
            [0.0, 1.0, -12.0],
            [0.3; 3],
            &joint(
                "kind: \"spring\", other: \"ent_post1\", other_anchor: { x: 0.0, y: 3.0, z: -12.0 }, length: 1.0, stiffness: 60.0, damping: 2.0",
            ),
        )
        + &body(
            "ent_ball1",
            "dynamic",
            [1.0, 4.0, -16.0],
            [0.3; 3],
            &joint(
                "kind: \"ball\", other: \"ent_post1\", anchor: { x: -1.0, y: 0.0, z: 0.0 }, other_anchor: { x: 0.0, y: 3.0, z: -16.0 }",
            ),
        )
}

fn open(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap()
}

fn physics(run: &mut ProjectRun) -> &mut Physics {
    run.host.sim_mut().resources.get_mut::<Physics>().unwrap()
}

fn joints(run: &ProjectRun) -> usize {
    run.physics().unwrap().joints()
}

fn place(run: &ProjectRun, id: &str) -> Vec3 {
    let world = &run.host().sim().world;
    world
        .get::<LocalTransform>(entity(run, id))
        .unwrap()
        .0
        .translation
}

/// The angle of the door in degrees.
fn angle(run: &ProjectRun) -> Real {
    let world = &run.host().sim().world;
    let turn = world
        .get::<LocalTransform>(entity(run, "ent_door1"))
        .unwrap()
        .0
        .rotation;
    (2.0 * turn.y.atan2(turn.w)).to_degrees()
}

fn push(run: &mut ProjectRun, id: &str, impulse: Vec3) {
    let entity = entity(run, id);
    let physics = physics(run);
    let body = physics.body_of(entity).unwrap();
    physics.backend_mut().apply_impulse(body, impulse).unwrap();
}

/// Steps `ticks` ticks and gives the least and the greatest angle of the door.
fn swing(run: &mut ProjectRun, ticks: u32) -> (Real, Real) {
    (0..ticks).fold((Real::INFINITY, Real::NEG_INFINITY), |(low, high), _| {
        run.step().unwrap();
        (low.min(angle(run)), high.max(angle(run)))
    })
}

#[test]
fn a_hinged_door_stops_at_its_limits() {
    let folder = Folder::new(&door(), &[]);
    let mut run = open(&folder, 1);
    run.step().unwrap();
    assert_eq!(joints(&run), 1);
    assert!(angle(&run).abs() < 0.01, "closed at the start");
    // About +y a positive angle takes +x towards -z.
    push(&mut run, "ent_door1", Vec3::new(0.0, 0.0, -400.0));
    let (_, opened) = swing(&mut run, 240);
    assert!((89.0..91.5).contains(&opened), "{opened}");
    push(&mut run, "ent_door1", Vec3::new(800.0, 0.0, 0.0));
    let (closed, _) = swing(&mut run, 240);
    assert!((-21.5..-19.0).contains(&closed), "{closed}");
    // The hinge kept the edge on the post all along.
    let door = place(&run, "ent_door1");
    assert!(
        (door.y - 1.0).abs() < 0.01 && (door.x.hypot(door.z) - 0.6).abs() < 0.01,
        "{door:?}"
    );
    assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
}

#[test]
fn a_distance_chain_hangs_at_its_length() {
    let folder = Folder::new(&chain(), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 1800);
    let mut above = place(&run, "ent_hook1");
    for i in 1..=5_u8 {
        let here = place(&run, &format!("ent_bead{i}"));
        let gap = (above - here).length();
        assert!((gap - 0.5).abs() < 0.01, "bead {i}: {gap}");
        above = here;
    }
    assert!(
        // It falls asleep at the end of its last small swing, a little to the side.
        (above.y - 2.5).abs() < 0.01 && (above.x - 10.0).abs() < 0.15,
        "{above:?}"
    );
}

#[test]
fn every_kind_of_joint_holds_what_it_names() {
    let folder = Folder::new(&(door() + &others()), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 900);
    assert_eq!(joints(&run), 5);
    let apart = place(&run, "ent_crate2") - place(&run, "ent_crate1");
    assert!(
        (apart.length() - Real::sqrt(2.0)).abs() < 0.02,
        "fixed: {apart:?}"
    );
    let drawer = place(&run, "ent_drawer1");
    assert!(
        (drawer - Vec3::new(0.0, 0.5, -8.0)).length() < 0.02,
        "slider: {drawer:?}"
    );
    let weight = place(&run, "ent_weight1");
    assert!(
        (weight.y - (3.0 - 9.81 / 60.0)).abs() < 0.02,
        "spring: {weight:?}"
    );
    let ball = place(&run, "ent_ball1");
    let arm = (ball - Vec3::new(0.0, 4.0, -16.0)).length();
    assert!((arm - 1.0).abs() < 0.02 && ball.y < 3.9, "ball: {ball:?}");
    assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
}

#[test]
fn removing_a_body_removes_its_joints() {
    let folder = Folder::new(&chain(), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 30);
    assert_eq!(joints(&run), 5);
    // The third bead leaves: the joint to the second and the one of the fourth go with it.
    let bead = entity(&run, "ent_bead3");
    assert!(run.host.sim_mut().world.despawn(bead));
    hashes(&mut run, 60);
    assert_eq!(joints(&run), 3);
    assert!(place(&run, "ent_bead4").y < 1.0, "the rest falls");
    // A body taken from an entity that stays, and a component taken off.
    let (second, first) = (entity(&run, "ent_bead2"), entity(&run, "ent_bead1"));
    let world = &mut run.host.sim_mut().world;
    assert!(world.remove::<RigidBody>(second));
    assert!(world.remove::<Joint>(first));
    hashes(&mut run, 1);
    assert_eq!(joints(&run), 1);
    assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
    // The body comes back, and its joint with it, to the first bead.
    let body = RigidBody::default();
    run.host.sim_mut().world.insert(second, body);
    hashes(&mut run, 1);
    assert_eq!(joints(&run), 2);
    // A new component finds an entity that has been there all along.
    let rope = Joint {
        kind: "distance".to_owned(),
        other: "ent_hook1".to_owned(),
        ..Joint::default()
    };
    run.host.sim_mut().world.insert(first, rope);
    hashes(&mut run, 1);
    assert_eq!(joints(&run), 3);
    assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
}

#[test]
fn joint_to_an_unknown_entity_is_a_coded_error() {
    let ask = |id: &str, kind: &str, other: &str, at: f64| {
        let joint = format!(", Joint: {{ kind: \"{kind}\", other: \"{other}\" }}");
        body(id, "dynamic", [at, 3.0, 0.0], [0.2; 3], &joint)
    };
    let scene = ask("ent_lost1", "ball", "ent_ghost", 0.0)
        + &ask("ent_self1", "ball", "ent_self1", 2.0)
        + &ask("ent_none1", "ball", "", 4.0)
        + &ask("ent_sign1", "ball", "ent_plain1", 6.0)
        + &ask("ent_word1", "rope", "ent_lost1", 8.0)
        + "    { id: \"ent_plain1\", transform: { position: [6.0, 4.0, 0.0] } },\n";
    let folder = Folder::new(&scene, &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 20);
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 5, "each once: {lines:#?}");
    for (who, what) in [
        ("ent_lost1", "ent_ghost"),
        ("ent_self1", "the entity itself"),
        ("ent_none1", "names no entity"),
        ("ent_sign1", "ent_plain1"),
    ] {
        let line = lines.iter().find(|l| l.contains(&format!("entity {who}")));
        let line = line.unwrap_or_else(|| panic!("{who}: {lines:#?}"));
        assert!(
            line.contains("ATL-PHYS-0020") && line.contains(what),
            "{line}"
        );
    }
    assert!(
        lines
            .iter()
            .any(|l| l.contains("ATL-PHYS-0006") && l.contains("`rope`")),
        "{lines:#?}"
    );
    assert_eq!(joints(&run), 0);
    assert!(place(&run, "ent_lost1").y < 2.9, "the run goes on");
    // The entity it names comes later: the joint is made then.
    let at = place(&run, "ent_lost1") + Vec3::new(0.0, 1.0, 0.0);
    let anchor = (
        SceneId("ent_ghost".to_owned()),
        LocalTransform(atlas_math::Transform {
            translation: at,
            ..atlas_math::Transform::default()
        }),
        RigidBody {
            kind: "static".to_owned(),
            ..RigidBody::default()
        },
        Collider::default(),
    );
    run.host.sim_mut().world.spawn(anchor).unwrap();
    hashes(&mut run, 2);
    assert_eq!(joints(&run), 1);
    assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
}

#[test]
fn a_changed_joint_is_made_again_and_a_remade_body_keeps_its_joints() {
    let folder = Folder::new(&door(), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 2);
    let door = entity(&run, "ent_door1");
    let first = run.physics().unwrap().joint_of(door).unwrap();
    hashes(&mut run, 2);
    assert_eq!(
        run.physics().unwrap().joint_of(door),
        Some(first),
        "left alone"
    );
    let world = &mut run.host.sim_mut().world;
    world.get_mut::<Joint>(door).unwrap().max = 30.0;
    hashes(&mut run, 1);
    assert_ne!(run.physics().unwrap().joint_of(door), Some(first));
    push(&mut run, "ent_door1", Vec3::new(0.0, 0.0, -400.0));
    let (_, opened) = swing(&mut run, 120);
    assert!((29.0..31.5).contains(&opened), "{opened}");
    // The post is made again (another size): the door hangs on the new one.
    let post = entity(&run, "ent_post1");
    let world = &mut run.host.sim_mut().world;
    world.get_mut::<Collider>(post).unwrap().half_extents.x = 0.05;
    push(&mut run, "ent_door1", Vec3::new(0.0, 0.0, 300.0));
    let (closed, _) = swing(&mut run, 120);
    assert!((-21.5..-19.0).contains(&closed), "{closed}");
    assert_eq!(joints(&run), 1);
}

#[test]
fn anchors_follow_the_scale_of_their_entity() {
    // Twice as large: the anchor half a metre to its left is one metre from its centre.
    let scene = body("ent_post1", "static", [0.0, 1.0, 0.0], [0.1; 3], "")
        + "    { id: \"ent_arm01\", transform: { position: [1.0, 1.0, 0.0], scale: [2.0, 2.0, 2.0] }, \
           RigidBody: { kind: \"dynamic\", ccd: false, gravity_scale: 0.0 }, \
           Collider: { shape: \"box\", half_extents: { x: 0.2, y: 0.1, z: 0.1 } }, \
           Joint: { kind: \"ball\", other: \"ent_post1\", anchor: { x: -0.5, y: 0.0, z: 0.0 } } },\n";
    let folder = Folder::new(&scene, &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 60);
    let arm = place(&run, "ent_arm01");
    assert!((arm - Vec3::new(1.0, 1.0, 0.0)).length() < 1e-3, "{arm:?}");
}

/// Every kind of joint, moving.
fn everything() -> String {
    door() + &chain() + &others()
}

#[test]
fn joints_hash_the_same_at_1_and_4_threads() {
    let folder = Folder::new(&everything(), &[]);
    let run_at = |threads: usize| {
        let mut run = open(&folder, threads);
        hashes(&mut run, 1);
        push(&mut run, "ent_door1", Vec3::new(0.0, 0.0, -300.0));
        let out: Vec<_> = (0..300)
            .map(|_| {
                run.step().unwrap();
                (run.state_hash().unwrap(), run.physics_hash().unwrap())
            })
            .collect();
        out
    };
    let (one, four) = (run_at(1), run_at(4));
    assert_eq!(one, four);
}

#[test]
fn joints_survive_save_and_restore() {
    let folder = Folder::new(&everything(), &[]);
    for threads in [1, 4] {
        let mut run = open(&folder, threads);
        hashes(&mut run, 1);
        push(&mut run, "ent_door1", Vec3::new(0.0, 0.0, -300.0));
        hashes(&mut run, 60);
        // In memory.
        let saved = run.save_physics().unwrap().unwrap();
        let replay = |run: &mut ProjectRun| -> Vec<u64> {
            (0..120)
                .map(|_| {
                    run.step().unwrap();
                    run.physics_hash().unwrap()
                })
                .collect()
        };
        let first = replay(&mut run);
        run.restore_physics(&saved).unwrap();
        assert_eq!(replay(&mut run), first, "{threads} threads, restored");
        // In a slot, loaded by the run in progress and by a new one.
        run.save_slot("held").unwrap();
        let whole = hashes(&mut run, 240);
        run.load_slot("held").unwrap();
        assert_eq!(hashes(&mut run, 240), whole, "{threads} threads, loaded");
        let mut new = open(&folder, threads);
        new.load_slot("held").unwrap();
        assert_eq!(joints(&new), 10);
        assert_eq!(hashes(&mut new, 240), whole, "{threads} threads, a new run");
        assert_eq!(joints(&new), 10, "no joint twice");
        assert_eq!(new.diagnostic_lines().unwrap(), Vec::<String>::new());
        // The loaded joints are still those of their components.
        let door: Entity = entity(&new, "ent_door1");
        assert!(new.host.sim_mut().world.remove::<Joint>(door));
        push(&mut new, "ent_door1", Vec3::new(0.0, 0.0, -400.0));
        hashes(&mut new, 60);
        assert_eq!(joints(&new), 9);
        assert!(place(&new, "ent_door1").y < 0.9, "the door fell off");
    }
}

#[test]
fn a_joint_taken_off_before_the_save_is_gone_after_the_load() {
    let folder = Folder::new(&door(), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 10);
    let door = entity(&run, "ent_door1");
    assert!(run.host.sim_mut().world.remove::<Joint>(door));
    run.save_slot("off").unwrap();
    let whole = hashes(&mut run, 30);
    let mut new = open(&folder, 1);
    new.load_slot("off").unwrap();
    assert_eq!(hashes(&mut new, 30), whole);
    assert!(place(&new, "ent_door1").y < 0.95, "nothing holds it");
}

#[test]
fn a_restore_mends_what_broke_since() {
    let folder = Folder::new(&weights(1, |_| 150.0), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 5);
    let saved = run.save_physics().unwrap().unwrap();
    push(&mut run, "ent_load0", Vec3::new(0.0, -40.0, 0.0));
    hashes(&mut run, 1);
    assert_eq!(broken(&run).len(), 1);
    run.restore_physics(&saved).unwrap();
    assert_eq!(broken(&run), Vec::new());
    assert!(!joint_mut(&mut run, "ent_load0").broken);
    hashes(&mut run, 60);
    assert_eq!(joints(&run), 1);
    assert!((place(&run, "ent_load0").y - 4.0).abs() < 0.01);
    // Saved in the tick it broke, it is broken after the restore.
    push(&mut run, "ent_load0", Vec3::new(0.0, -40.0, 0.0));
    hashes(&mut run, 1);
    let saved = run.save_physics().unwrap().unwrap();
    hashes(&mut run, 20);
    joint_mut(&mut run, "ent_load0").broken = false;
    run.restore_physics(&saved).unwrap();
    assert!(joint_mut(&mut run, "ent_load0").broken);
    hashes(&mut run, 20);
    assert_eq!(joints(&run), 0);
    assert!(place(&run, "ent_load0").y < 3.5);
}

#[test]
fn joints_of_an_older_physics_section_are_made_again() {
    let folder = Folder::new(&door(), &[]);
    let mut run = open(&folder, 1);
    hashes(&mut run, 10);
    run.save_slot("old").unwrap();
    let mut file = folder.slots().read("old").unwrap().file;
    let whole = file.section("physics").unwrap().to_vec();
    let text = whole.split(|b| *b == 0).next().unwrap();
    let text = String::from_utf8(text.to_vec()).unwrap();
    file.add_section(
        "physics",
        text.replace("physics_state 2", "physics_state 1")
            .into_bytes(),
    );
    folder.slots().write(&file).unwrap();
    run.load_slot("old").unwrap();
    assert_eq!(lines_with(&mut run, "ATL-SAVE-0012").len(), 1);
    hashes(&mut run, 1);
    assert_eq!(joints(&run), 1);
    push(&mut run, "ent_door1", Vec3::new(0.0, 0.0, -400.0));
    let (_, opened) = swing(&mut run, 240);
    assert!((89.0..91.5).contains(&opened), "{opened}");
}

// PH-13: motors and breaking.

/// The joint component of `id`, to write to.
fn joint_mut<'a>(run: &'a mut ProjectRun, id: &str) -> &'a mut Joint {
    let entity = entity(run, id);
    run.host.sim_mut().world.get_mut::<Joint>(entity).unwrap()
}

fn joint_id(run: &ProjectRun, id: &str) -> Option<atlas_physics::JointId> {
    run.physics().unwrap().joint_of(entity(run, id))
}

#[test]
fn motorised_hinge_reaches_its_target() {
    let folder = Folder::new(&door(), &[]);
    let mut run = open(&folder, 1);
    let door = entity(&run, "ent_door1");
    let world = &mut run.host.sim_mut().world;
    // Without drag, which a speed motor loses some speed to.
    world.get_mut::<RigidBody>(door).unwrap().linear_damping = 0.0;
    let joint = joint_mut(&mut run, "ent_door1");
    joint.motor = "target".to_owned();
    joint.motor_target = 60.0;
    hashes(&mut run, 180);
    assert!((angle(&run) - 60.0).abs() < 1.0, "{}", angle(&run));
    let first = joint_id(&run, "ent_door1");
    assert!(first.is_some());
    // Another target turns the same joint, which the bodies asleep on it hear of.
    joint_mut(&mut run, "ent_door1").motor_target = -10.0;
    hashes(&mut run, 180);
    assert!((angle(&run) + 10.0).abs() < 1.0, "{}", angle(&run));
    // A speed, for as long as the limits let it.
    let joint = joint_mut(&mut run, "ent_door1");
    joint.motor = "speed".to_owned();
    joint.motor_speed = 45.0;
    hashes(&mut run, 60);
    let from = angle(&run);
    hashes(&mut run, 60);
    let turned = angle(&run) - from;
    assert!((turned - 45.0).abs() < 1.5, "{turned} in a second");
    assert_eq!(joint_id(&run, "ent_door1"), first, "only its motor changed");
    // Off, it turns free again: the push takes it to its limit and it stays there.
    joint_mut(&mut run, "ent_door1").motor = "off".to_owned();
    push(&mut run, "ent_door1", Vec3::new(600.0, 0.0, 600.0));
    let (closed, _) = swing(&mut run, 240);
    assert!((-21.5..-19.0).contains(&closed), "{closed}");
    assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
}

#[test]
fn a_motor_too_weak_for_its_load_does_not_move_it() {
    // A slider that lifts 10 kg: 98.1 N of weight.
    let lift = ", Joint: { kind: \"slider\", other: \"ent_post1\", other_anchor: { x: 3.0, y: 0.0, z: 0.0 }, \
                axis: { x: 0.0, y: 1.0, z: 0.0 }, limited: true, min: 0.0, max: 2.0, \
                motor: \"target\", motor_target: 1.5, motor_force: 90.0 }";
    let scene = door() + &body("ent_lift1", "dynamic", [3.0, 1.0, 0.0], [0.2; 3], lift);
    let folder = Folder::new(&scene, &[]);
    let mut run = open(&folder, 1);
    let lift = entity(&run, "ent_lift1");
    let world = &mut run.host.sim_mut().world;
    world.get_mut::<RigidBody>(lift).unwrap().mass = 10.0;
    hashes(&mut run, 120);
    assert!((place(&run, "ent_lift1").y - 1.0).abs() < 0.02);
    joint_mut(&mut run, "ent_lift1").motor_force = 500.0;
    hashes(&mut run, 240);
    let up = place(&run, "ent_lift1").y;
    assert!((up - 2.5).abs() < 0.15, "{up}");
}

/// `n` weights of 10 kg (98.1 N each), each a ball joint under its own hook; the one with index
/// `i` breaks above `force(i)` newtons.
fn weights(n: u8, force: impl Fn(u8) -> f64) -> String {
    let mut out = String::new();
    for i in 0..n {
        let x = 2.0 * f64::from(i);
        out += &body(
            &format!("ent_hook{i}"),
            "static",
            [x, 5.0, 0.0],
            [0.1; 3],
            "",
        );
        let load = format!(
            "    {{ id: \"ent_load{i}\", transform: {{ position: [{x:?}, 4.0, 0.0] }}, \
             RigidBody: {{ kind: \"dynamic\", ccd: false, mass: 10.0 }}, Collider: {{ shape: \"sphere\", radius: 0.2 }}, \
             Joint: {{ kind: \"ball\", other: \"ent_hook{i}\", anchor: {{ x: 0.0, y: 1.0, z: 0.0 }}, \
             break_force: {:?} }} }},\n",
            force(i)
        );
        out += &load;
    }
    out
}

/// What broke in the last step, by scene id, with the force.
fn broken(run: &ProjectRun) -> Vec<(String, String, Real)> {
    let world = &run.host().sim().world;
    let id = |entity: Entity| world.get::<SceneId>(entity).unwrap().0.clone();
    let events = run.physics().unwrap().joints_broken();
    events
        .iter()
        .map(|e| (id(e.entity), id(e.other), e.force))
        .collect()
}

#[test]
fn joint_breaks_once_above_its_force() {
    let folder = Folder::new(&weights(2, |i| [90.0, 0.0][usize::from(i)]), &[]);
    let mut run = open(&folder, 1);
    let mut events = Vec::new();
    for _ in 0..120 {
        run.step().unwrap();
        events.extend(broken(&run));
    }
    assert_eq!(events.len(), 1, "{events:?}");
    let (who, other, force) = &events[0];
    assert_eq!((who.as_str(), other.as_str()), ("ent_load0", "ent_hook0"));
    assert!((force - 98.1).abs() < 2.0, "{force} N carried");
    assert_eq!(joints(&run), 1, "the one without a force never breaks");
    assert!(joint_mut(&mut run, "ent_load0").broken);
    assert!(!joint_mut(&mut run, "ent_load1").broken);
    assert!(place(&run, "ent_load0").y < 0.0, "it fell");
    assert!((place(&run, "ent_load1").y - 4.0).abs() < 0.01);
    // Another break force does not mend it; `broken` taken off does.
    joint_mut(&mut run, "ent_load0").break_force = 0.0;
    hashes(&mut run, 1);
    assert_eq!(joints(&run), 1);
    joint_mut(&mut run, "ent_load0").broken = false;
    hashes(&mut run, 1);
    assert_eq!(joints(&run), 2);
    assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
}

#[test]
fn joint_below_its_force_holds() {
    let folder = Folder::new(&weights(1, |_| 110.0), &[]);
    let mut run = open(&folder, 1);
    for _ in 0..300 {
        run.step().unwrap();
        assert_eq!(broken(&run), Vec::new());
    }
    assert!((place(&run, "ent_load0").y - 4.0).abs() < 0.01);
    // A force changed while it holds keeps the joint, and is the one that counts from then on.
    let held = joint_id(&run, "ent_load0");
    joint_mut(&mut run, "ent_load0").break_force = 400.0;
    hashes(&mut run, 2);
    assert_eq!(joint_id(&run, "ent_load0"), held);
    // A pull down of 4 m/s at once: more than it holds.
    push(&mut run, "ent_load0", Vec3::new(0.0, -40.0, 0.0));
    run.step().unwrap();
    let events = broken(&run);
    assert_eq!(events.len(), 1);
    assert!(events[0].2 > 400.0, "{events:?}");
    run.step().unwrap();
    assert_eq!(broken(&run), Vec::new(), "told once");
}

/// What a tick left: the joints it broke and the hash of the state.
type Tick = (Vec<(String, String, Real)>, u64);

/// Steps the ticks `ticks` of eight [`weights`] pushed down ever harder.
fn press(run: &mut ProjectRun, ticks: std::ops::Range<u8>) -> Vec<Tick> {
    ticks
        .map(|tick| {
            for i in 0..8_u8 {
                let load = entity(run, &format!("ent_load{i}"));
                let down = Vec3::new(0.0, -0.5 * Real::from(tick), 0.0);
                let physics = physics(run);
                let body = physics.body_of(load).unwrap();
                physics.backend_mut().apply_impulse(body, down).unwrap();
            }
            run.step().unwrap();
            (broken(run), run.state_hash().unwrap())
        })
        .collect()
}

#[test]
fn broken_joint_event_is_the_same_at_every_thread_count() {
    // The joints break at different ticks, two in each.
    let folder = Folder::new(&weights(8, |i| 150.0 + 40.0 * f64::from(i % 4)), &[]);
    let ready = |threads: usize| {
        let mut run = open(&folder, threads);
        hashes(&mut run, 2);
        run
    };
    let one = press(&mut ready(1), 0..20);
    let names: Vec<_> = one.iter().flat_map(|t| &t.0).map(|e| &e.0).collect();
    assert_eq!(names.len(), 8, "every joint, once: {names:?}");
    for (events, _) in &one {
        assert!(events.is_sorted_by_key(|e| e.0.clone()), "{events:?}");
    }
    let first = one.iter().position(|t| t.0.len() > 1).unwrap();
    assert_eq!(press(&mut ready(2), 0..20), one);
    assert_eq!(press(&mut ready(4), 0..20), one);
    // Saved after the first ones broke: they stay broken and the others break as they did.
    let half = u8::try_from(first).unwrap() + 1;
    let mut run = ready(4);
    press(&mut run, 0..half);
    run.save_slot("half").unwrap();
    let mut new = open(&folder, 4);
    new.load_slot("half").unwrap();
    assert_eq!(broken(&new), Vec::new(), "an event is not told twice");
    assert_eq!(press(&mut new, half..20), one[usize::from(half)..]);
}
