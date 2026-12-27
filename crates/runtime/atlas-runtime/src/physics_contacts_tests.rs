//! Contacts, sensors and layers in a running project (PH-4 of the physics plan): scene bodies
//! with several offset colliders, sensor parts and layers named by the project's
//! `collision.layer_names`; the contact and sensor events of each step reach the run as a list
//! of entity pairs in entity order, the same at every thread count, after a restore and in a
//! replay; the character controller passes through the layers its own does not collide with.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::Entity;
use atlas_math::{Quat, Vec3};
use atlas_physics::ContactPhase;
use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};
use atlas_scene::LocalTransform;
use atlas_sim::System;

use crate::physics::{ColliderPart, Colliders, EntityContact, RigidBody};
use crate::project::{run_project, Project, ProjectRun, SceneId};

/// A temporary project folder with a settings text, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str, settings: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-contacts-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"level\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("settings.atl"),
            format!("//! atlas settings 1\n{settings}\n"),
        )
        .unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn v3(v: Vec3) -> String {
    format!("{{ x: {:?}, y: {:?}, z: {:?} }}", v.x, v.y, v.z)
}

fn at(position: Vec3) -> String {
    format!(
        "transform: {{ position: [{:?}, {:?}, {:?}] }}",
        position.x, position.y, position.z
    )
}

fn names(list: &[&str]) -> String {
    format!("\"{}\"", list.join(", "))
}

/// `RigidBody` and `Collider` of a box.
fn body_box(kind: &str, half: Vec3) -> String {
    format!(
        "RigidBody: {{ kind: \"{kind}\", ccd: false }}, Collider: {{ shape: \"box\", \
         half_extents: {}, radius: 0.0, half_height: 0.0, boxes: [], friction: 0.5, \
         restitution: 0.0, density: 1000.0 }}",
        v3(half)
    )
}

/// A `CollisionLayers` component.
fn layers(on: &[&str], mask: &[&str], events: bool) -> String {
    format!(
        "CollisionLayers: {{ layers: {}, mask: {}, contact_events: {events} }}",
        names(on),
        names(mask)
    )
}

/// One box part of a `Colliders` component.
fn part(position: Vec3, half: Vec3, sensor: bool, on: &[&str]) -> String {
    format!(
        "{{ shape: \"box\", half_extents: {}, radius: 0.0, half_height: 0.0, position: {}, \
         rotation: {{ x: 0.0, y: 0.0, z: 0.0, w: 1.0 }}, friction: 0.5, restitution: 0.0, \
         density: 1000.0, sensor: {sensor}, layers: {}, mask: \"\" }}",
        v3(half),
        v3(position),
        names(on)
    )
}

/// An entity line of the scene.
fn entity_line(id: &str, position: Vec3, components: &[String]) -> String {
    let mut fields = vec![format!("id: \"{id}\""), at(position)];
    fields.extend(components.iter().cloned());
    format!("    {{ {} }},\n", fields.join(", "))
}

fn character(extra: &[String]) -> String {
    let mut out = vec![
        "CharacterController: { radius: 0.3, half_height: 0.6, skin: 0.02, \
         max_step: 0.35, max_slope: 45.0, snap: 0.3, speed: 2.0, jump_speed: 5.0, \
         gravity: 9.81, up: { x: 0.0, y: 1.0, z: 0.0 } }"
            .to_owned(),
    ];
    out.extend(extra.iter().cloned());
    out.join(", ")
}

fn scene(entities: &str) -> String {
    format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n")
}

fn floor() -> String {
    entity_line(
        "ent_floor",
        Vec3::new(0.0, -0.5, 0.0),
        &[body_box("static", Vec3::new(20.0, 0.5, 20.0))],
    )
}

/// Where a standing character's centre is above a floor at height 0.
const STANDING: f64 = 0.6 + 0.3 + 0.02; // fixed: the capsule of `character` plus its skin

fn key(key: Key, state: ButtonState) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state,
        repeat: false,
    }
}

/// The entity of scene id `id`.
fn entity(run: &mut ProjectRun, id: &str) -> Entity {
    let mut found = None;
    run.host
        .sim_mut()
        .world
        .for_each::<(&SceneId,)>(|entity, (scene_id,)| {
            if scene_id.0 == id {
                found = Some(entity);
            }
        })
        .unwrap();
    found.unwrap()
}

fn position(run: &mut ProjectRun, id: &str) -> Vec3 {
    let e = entity(run, id);
    run.host
        .sim()
        .world
        .get::<LocalTransform>(e)
        .unwrap()
        .0
        .translation
}

/// The scene id of `entity`.
fn id_of(run: &ProjectRun, entity: Entity) -> String {
    run.host
        .sim()
        .world
        .get::<SceneId>(entity)
        .map_or_else(|| format!("{entity:?}"), |s| s.0.clone())
}

/// A contact event by the scene ids of its pair.
type Named = (String, String, ContactPhase);

/// The contact events of the last tick, by scene id.
fn events(run: &ProjectRun) -> Vec<Named> {
    run.physics()
        .unwrap()
        .contact_events()
        .iter()
        .map(|e| (id_of(run, e.a), id_of(run, e.b), e.phase))
        .collect()
}

/// Steps `ticks` ticks applying the events of `script` at their tick, and gives the contact
/// events of every tick that had some, with the tick (the `ctx.tick` of its systems).
fn play(
    run: &mut ProjectRun,
    raw: &mut InputState,
    ticks: u64,
    script: &[(u64, PlatformEvent)],
) -> Vec<(u64, Vec<Named>)> {
    let mut out = Vec::new();
    for _ in 0..ticks {
        let tick = run.ticks();
        raw.begin_frame();
        for (_, event) in script.iter().filter(|(t, _)| *t == tick) {
            raw.apply(event);
        }
        run.feed(raw);
        run.step().unwrap();
        let now = events(run);
        if !now.is_empty() {
            out.push((tick, now));
        }
    }
    out
}

#[test]
fn a_sensor_entity_gets_one_entered_event() {
    let mut text = floor();
    text.push_str(&entity_line(
        "ent_sensor",
        Vec3::new(0.0, 1.0, -2.0),
        &[
            "RigidBody: { kind: \"static\", ccd: false }".to_owned(),
            format!(
                "Colliders: {{ parts: [{}] }}",
                part(Vec3::ZERO, Vec3::new(1.0, 1.0, 0.5), true, &[])
            ),
        ],
    ));
    text.push_str(&entity_line(
        "ent_walker",
        Vec3::new(0.0, STANDING, 0.0),
        &[character(&[])],
    ));
    let folder = Folder::new(&scene(&text), "{}");
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let walk = [
        (0, key(Key::Char('W'), ButtonState::Pressed)),
        (90, key(Key::Char('W'), ButtonState::Released)),
    ];
    let seen = play(&mut run, &mut InputState::default(), 120, &walk);
    let phases: Vec<(u64, ContactPhase)> = seen
        .iter()
        .flat_map(|(tick, list)| {
            list.iter()
                .filter(|(a, b, _)| a == "ent_sensor" && b == "ent_walker")
                .map(move |(_, _, phase)| (*tick, *phase))
        })
        .collect();
    let entered: Vec<_> = phases
        .iter()
        .filter(|(_, p)| *p == ContactPhase::Entered)
        .collect();
    let left: Vec<_> = phases
        .iter()
        .filter(|(_, p)| *p == ContactPhase::Left)
        .collect();
    assert_eq!(entered.len(), 1, "{seen:?}");
    assert_eq!(left.len(), 1, "it walks out the other side: {seen:?}");
    assert!(entered[0].0 > 0 && entered[0].0 < left[0].0, "{seen:?}");
    assert_eq!(phases.len(), 2, "{seen:?}");
    // The zone senses and never blocks: the walker is past it.
    assert!(position(&mut run, "ent_walker").z < -2.6, "{seen:?}");
}

/// Two static sensor zones and a kinematic probe: zone A comes first in the scene but gets its
/// body later (a project system adds it at tick 5), so its body id is above zone B's and the
/// probe's; the probe moves into both zones at tick 20 and out at tick 30.
fn zones_scene() -> String {
    let zone = |x: f64| {
        format!(
            "Colliders: {{ parts: [{}] }}",
            part(Vec3::new(x, 0.0, 0.0), Vec3::splat(0.5), true, &[])
        )
    };
    let mut text = entity_line("ent_zonea", Vec3::new(0.0, 0.5, 0.0), &[zone(-0.6)]);
    text.push_str(&entity_line(
        "ent_zoneb",
        Vec3::new(0.0, 0.5, 0.0),
        &[
            "RigidBody: { kind: \"static\", ccd: false }".to_owned(),
            zone(0.6),
        ],
    ));
    text.push_str(&entity_line(
        "ent_probe",
        Vec3::new(0.0, 6.0, 0.0),
        &[body_box("kinematic", Vec3::splat(0.3))],
    ));
    // A box resting on a floor that asks for contact events, and one that does not.
    text.push_str(&floor());
    text.push_str(&entity_line(
        "ent_asking",
        Vec3::new(5.0, 0.5, 0.0),
        &[
            body_box("dynamic", Vec3::splat(0.5)),
            layers(&[], &[], true),
        ],
    ));
    text.push_str(&entity_line(
        "ent_quiet",
        Vec3::new(-5.0, 0.5, 0.0),
        &[body_box("dynamic", Vec3::splat(0.5))],
    ));
    scene(&text)
}

/// Gives zone A its body at tick 5 and moves the probe in at tick 20 and out at tick 30.
fn zones_setup(project: &mut Project) {
    project.add(System::new("zones", |ctx| {
        let mut zone_a = None;
        let mut probe = None;
        ctx.world
            .for_each::<(&SceneId,)>(|entity, (id,)| match id.0.as_str() {
                "ent_zonea" => zone_a = Some(entity),
                "ent_probe" => probe = Some(entity),
                _ => {}
            })?;
        if let (5, Some(zone_a)) = (ctx.tick, zone_a) {
            ctx.world.insert(
                zone_a,
                RigidBody {
                    kind: "static".to_owned(),
                    ccd: false,
                    ..RigidBody::default()
                },
            );
        }
        let to = match ctx.tick {
            20 | 40 => Some(0.5),
            30 => Some(6.0),
            _ => None,
        };
        if let (Some(y), Some(probe)) = (to, probe) {
            if let Some(local) = ctx.world.get_mut::<LocalTransform>(probe) {
                local.0.translation.y = y;
            }
        }
        if let (50, Some(probe)) = (ctx.tick, probe) {
            ctx.world.despawn(probe);
        }
        Ok(())
    }));
}

fn run_zones(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
        zones_setup(p);
    })
    .unwrap()
}

#[test]
fn contact_events_reach_the_ecs_in_entity_order() {
    let folder = Folder::new(&zones_scene(), "{}");
    let mut run = run_zones(&folder, 1);
    let seen = play(&mut run, &mut InputState::default(), 40, &[]);
    let at = |tick: u64| {
        seen.iter()
            .find(|(t, _)| *t == tick)
            .map(|(_, list)| list.clone())
            .unwrap_or_default()
    };
    let pair = |a: &str, b: &str, phase| (a.to_owned(), b.to_owned(), phase);
    // The box that asks touches the floor in the first step; the quiet one reports nothing.
    assert_eq!(
        at(0),
        vec![pair("ent_floor", "ent_asking", ContactPhase::Started)],
        "{seen:?}"
    );
    // A kinematic body reaches its target during the step and its contacts are found at the
    // start of the next one, so moved at tick 20 it is seen at tick 21. Zone A is the lower
    // entity of its pair although its body is the newest, and its pair comes before zone B's
    // although zone B's body is older.
    assert_eq!(
        at(21),
        vec![
            pair("ent_zonea", "ent_probe", ContactPhase::Entered),
            pair("ent_zoneb", "ent_probe", ContactPhase::Entered),
        ],
        "{seen:?}"
    );
    assert_eq!(
        at(31),
        vec![
            pair("ent_zonea", "ent_probe", ContactPhase::Left),
            pair("ent_zoneb", "ent_probe", ContactPhase::Left),
        ],
        "{seen:?}"
    );
    let ticks: Vec<u64> = seen.iter().map(|(t, _)| *t).collect();
    assert_eq!(
        ticks,
        [0, 21, 31],
        "events only when something began or ended"
    );
    // The list is the last step's: empty in a tick where nothing began or ended.
    let last: &[EntityContact] = run.physics().unwrap().contact_events();
    assert!(last.is_empty(), "{last:?}");
}

#[test]
fn contact_events_are_the_same_at_1_and_4_threads_and_after_a_restore_and_in_a_replay() {
    let folder = Folder::new(&zones_scene(), "{}");
    let mut one = run_zones(&folder, 1);
    one.record();
    let mut raw = InputState::default();
    let before = play(&mut one, &mut raw, 22, &[]);
    let saved = one.save_physics().unwrap().unwrap();
    let after = play(&mut one, &mut raw, 18, &[]);
    let mut four = run_zones(&folder, 4);
    let mut all = before.clone();
    all.extend(after.iter().cloned());
    assert_eq!(
        play(&mut four, &mut InputState::default(), 40, &[]),
        all,
        "4 threads"
    );
    // A run restored at tick 22 (its last step had events) sees the same events from there,
    // and none for the restore.
    let mut restored = run_zones(&folder, 1);
    let _ = play(&mut restored, &mut InputState::default(), 22, &[]);
    assert!(!restored.physics().unwrap().contact_events().is_empty());
    restored.restore_physics(&saved).unwrap();
    assert!(restored.physics().unwrap().contact_events().is_empty());
    assert_eq!(
        play(&mut restored, &mut InputState::default(), 18, &[]),
        after,
        "after a restore"
    );
    // The recording replays to the same events.
    let mut replay = run_zones(&folder, 1);
    replay.replay(&one.take_recording().unwrap()).unwrap();
    assert_eq!(
        play(&mut replay, &mut InputState::default(), 40, &[]),
        all,
        "a replay"
    );
}

#[test]
fn a_despawned_entity_names_its_pairs_that_end() {
    let folder = Folder::new(&zones_scene(), "{}");
    let mut run = run_zones(&folder, 1);
    let probe = entity(&mut run, "ent_probe");
    let (zone_a, zone_b) = (entity(&mut run, "ent_zonea"), entity(&mut run, "ent_zoneb"));
    let _ = play(&mut run, &mut InputState::default(), 50, &[]);
    assert_eq!(
        run.physics().unwrap().contact_events().len(),
        0,
        "inside both zones since tick 41"
    );
    // The probe is despawned at tick 50: its body leaves before that step, which ends its
    // pairs and still names the entity.
    run.step().unwrap();
    let left = |zone| EntityContact {
        a: zone,
        b: probe,
        phase: ContactPhase::Left,
    };
    assert_eq!(
        run.physics().unwrap().contact_events(),
        [left(zone_a), left(zone_b)]
    );
    run.step().unwrap();
    assert!(run.physics().unwrap().contact_events().is_empty());
}

/// The layer setting of the tests: three named layers, two of them that ignore each other.
const LAYERS: &str = "{ collision: { layer_names: \"solid, ghost, mover\", \
     response: \"solid:ghost=ignore, mover:ghost=ignore\" } }";

#[test]
fn layers_named_by_the_project_let_a_body_pass_through() {
    let mut text = floor();
    text.push_str(&entity_line(
        "ent_ghost",
        Vec3::new(2.0, 1.0, 0.0),
        &[
            body_box("dynamic", Vec3::splat(0.5)),
            layers(&["ghost"], &[], false),
        ],
    ));
    text.push_str(&entity_line(
        "ent_solid",
        Vec3::new(-2.0, 1.0, 0.0),
        &[
            body_box("dynamic", Vec3::splat(0.5)),
            layers(&["solid"], &[], false),
        ],
    ));
    // A layer named by its number is the same layer.
    text.push_str(&entity_line(
        "ent_number",
        Vec3::new(6.0, 1.0, 0.0),
        &[
            body_box("dynamic", Vec3::splat(0.5)),
            layers(&["1"], &[], false),
        ],
    ));
    let folder = Folder::new(&scene(&text), LAYERS);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let _ = play(&mut run, &mut InputState::default(), 90, &[]);
    assert!(position(&mut run, "ent_ghost").y < -3.0, "falls through");
    assert!(
        position(&mut run, "ent_number").y < -3.0,
        "layer 1 is ghost"
    );
    assert!(
        (position(&mut run, "ent_solid").y - 0.5).abs() < 0.05,
        "rests"
    );
}

#[test]
fn the_character_walks_through_a_layer_its_own_ignores() {
    let mut text = floor();
    let barrier = |id: &str, x: f64, on: &str| {
        entity_line(
            id,
            Vec3::new(x, 1.0, -1.5),
            &[
                body_box("static", Vec3::new(0.6, 1.0, 0.1)),
                layers(&[on], &[], false),
            ],
        )
    };
    text.push_str(&barrier("ent_glass", -1.5, "ghost"));
    text.push_str(&barrier("ent_glassb", 1.5, "ghost"));
    text.push_str(&entity_line(
        "ent_mover",
        Vec3::new(-1.5, STANDING, 0.0),
        &[character(&[layers(&["mover"], &[], false)])],
    ));
    // On layer 0 (`solid`), which also ignores `ghost`, with a mask that names `ghost`: the
    // matrix still keeps the walls out of its queries.
    text.push_str(&entity_line(
        "ent_other",
        Vec3::new(1.5, STANDING, 0.0),
        &[character(&[layers(&[], &["solid", "ghost"], false)])],
    ));
    let folder = Folder::new(&scene(&text), LAYERS);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let walk = [(0, key(Key::Char('W'), ButtonState::Pressed))];
    let _ = play(&mut run, &mut InputState::default(), 90, &walk);
    assert!(position(&mut run, "ent_mover").z < -2.0, "through the wall");
    assert!(
        position(&mut run, "ent_other").z < -2.0,
        "the matrix filters its mask"
    );
    let blocked = Folder::new(
        &scene(&text),
        "{ collision: { layer_names: \"solid, ghost, mover\" } }",
    );
    let mut run = run_project(blocked.path(), |_| {}).unwrap();
    let _ = play(&mut run, &mut InputState::default(), 90, &walk);
    assert!(
        position(&mut run, "ent_mover").z > -1.5,
        "without the setting every layer collides"
    );
}

#[test]
fn several_offset_colliders_of_one_body_hold_boxes() {
    // A static body at the origin with no `Collider`: two offset slabs, one turned a quarter
    // around Y (its long side along Z).
    let slab = |x: f64, turned: bool| {
        let rotation = if turned {
            Quat::from_rotation_y(std::f64::consts::FRAC_PI_2)
        } else {
            Quat::IDENTITY
        };
        let text = part(Vec3::new(x, 0.0, 0.0), Vec3::new(3.0, 0.1, 0.5), false, &[]);
        text.replace(
            "rotation: { x: 0.0, y: 0.0, z: 0.0, w: 1.0 }",
            &format!(
                "rotation: {{ x: {:?}, y: {:?}, z: {:?}, w: {:?} }}",
                rotation.x, rotation.y, rotation.z, rotation.w
            ),
        )
    };
    let mut text = entity_line(
        "ent_shelf",
        Vec3::ZERO,
        &[
            "RigidBody: { kind: \"static\", ccd: false }".to_owned(),
            format!(
                "Colliders: {{ parts: [{}, {}] }}",
                slab(-4.0, false),
                slab(4.0, true)
            ),
        ],
    );
    for (id, x, z) in [("ent_onleft", -4.0, 0.0), ("ent_onright", 4.0, 2.0)] {
        text.push_str(&entity_line(
            id,
            Vec3::new(x, 1.0, z),
            &[body_box("dynamic", Vec3::splat(0.2))],
        ));
    }
    // Off the turned slab's short side: nothing holds it.
    text.push_str(&entity_line(
        "ent_falls",
        Vec3::new(6.0, 1.0, 0.0),
        &[body_box("dynamic", Vec3::splat(0.2))],
    ));
    let folder = Folder::new(&scene(&text), "{}");
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let _ = play(&mut run, &mut InputState::default(), 90, &[]);
    for id in ["ent_onleft", "ent_onright"] {
        let y = position(&mut run, id).y;
        assert!((y - 0.3).abs() < 0.03, "{id} rests on its slab: {y}");
    }
    assert!(position(&mut run, "ent_falls").y < -3.0);
}

#[test]
fn an_unknown_layer_name_is_a_coded_error() {
    let mut text = floor();
    text.push_str(&entity_line(
        "ent_lostbody",
        Vec3::new(0.0, 1.0, 0.0),
        &[
            body_box("dynamic", Vec3::splat(0.5)),
            layers(&["nowhere"], &[], false),
        ],
    ));
    text.push_str(&entity_line(
        "ent_lostpart",
        Vec3::new(3.0, 1.0, 0.0),
        &[
            "RigidBody: { kind: \"dynamic\", ccd: false }".to_owned(),
            format!(
                "Colliders: {{ parts: [{}] }}",
                part(Vec3::ZERO, Vec3::splat(0.5), false, &["elsewhere"])
            ),
        ],
    ));
    let folder = Folder::new(&scene(&text), LAYERS);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    for _ in 0..3 {
        run.step().unwrap();
    }
    let lines = run.diagnostic_lines().unwrap();
    assert_eq!(lines.len(), 2, "each refused body once: {lines:?}");
    for (id, layer) in [
        ("ent_lostbody", "`nowhere`"),
        ("ent_lostpart", "`elsewhere`"),
    ] {
        let line = lines.iter().find(|line| line.contains(layer)).unwrap();
        assert!(line.contains("ATL-PHYS-0006"), "{line}");
        assert!(line.contains(&format!("entity {id}")), "{line}");
        assert!(line.contains("solid, ghost, mover"), "known names: {line}");
    }
    assert_eq!(run.physics().unwrap().bodies(), 1, "the floor only");
    let part_error = crate::physics::collider_parts(
        &Colliders {
            parts: vec![ColliderPart {
                layers: "elsewhere".to_owned(),
                ..ColliderPart::default()
            }],
        },
        &["solid".to_owned()],
        &crate::physics::PhysicsMaterials::default(),
    )
    .unwrap_err();
    assert_eq!(
        part_error.code().to_string(),
        "ATL-PHYS-0006",
        "{part_error}"
    );
    assert!(part_error.to_string().contains("elsewhere"), "{part_error}");
    // A layer setting that does not read fails the load with the code of atlas-collision.
    let bad = Folder::new(
        &scene(&floor()),
        "{ collision: { layer_names: \"Not A Name\" } }",
    );
    let error = run_project(bad.path(), |_| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-COLL-0004", "{error}");
    let bad = Folder::new(
        &scene(&floor()),
        "{ collision: { layer_names: \"solid\", response: \"solid:mist=sense\" } }",
    );
    let error = run_project(bad.path(), |_| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-COLL-0003", "{error}");
}
