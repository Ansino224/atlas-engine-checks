//! Contacts for scripts in a running project (GS-3b, game-script-calls sections 4.2 to 4.4): the
//! run's index lists, per entity, the contacts of the last step from that entity's side (began,
//! stays, ended; the other entity, the point, the normal towards it, the impulse); the `.as` and
//! Lua contact calls read it; it is the same at 1 and 4 threads, emptied by a restore and given
//! back by the steps after it.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(
    clippy::float_cmp,
    reason = "the counts and the impulses compared are exact"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_ecs::{Entity, World};
use atlas_math::Vec3;
use atlas_physics::{BodyId, ContactEvent, ContactPhase, ContactSample};
use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};
use atlas_script_as::GameValue;

use crate::physics::{ScriptContact, ScriptPhase};
use crate::project::{run_project, ProjectRun, SceneId};

/// A temporary project folder with a scene, settings and scripts, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str, settings: &str, scripts: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-script-contacts-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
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
        for (file, text) in scripts {
            std::fs::write(dir.join("scripts").join(file), text).unwrap();
        }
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

/// An entity line of the scene.
fn entity_line(id: &str, position: Vec3, components: &[String]) -> String {
    let mut fields = vec![
        format!("id: \"{id}\""),
        format!(
            "transform: {{ position: [{:?}, {:?}, {:?}] }}",
            position.x, position.y, position.z
        ),
    ];
    fields.extend(components.iter().cloned());
    format!("    {{ {} }},\n", fields.join(", "))
}

/// `RigidBody` and `Collider` of a box (`ccd` marks the box the scripts watch).
fn body_box(kind: &str, ccd: bool, half: Vec3) -> String {
    format!(
        "RigidBody: {{ kind: \"{kind}\", ccd: {ccd} }}, Collider: {{ shape: \"box\", \
         half_extents: {}, radius: 0.0, half_height: 0.0, boxes: [], friction: 0.5, \
         restitution: 0.0, density: 1000.0 }}",
        v3(half)
    )
}

/// A `CollisionLayers` component.
fn layers(on: &str, events: bool) -> String {
    format!("CollisionLayers: {{ layers: \"{on}\", mask: \"\", contact_events: {events} }}")
}

/// A static sensor zone of half size `half`.
fn zone(half: Vec3) -> String {
    format!(
        "RigidBody: {{ kind: \"static\", ccd: false }}, Colliders: {{ parts: [{{ shape: \"box\", \
         half_extents: {}, radius: 0.0, half_height: 0.0, position: {}, rotation: {{ x: 0.0, \
         y: 0.0, z: 0.0, w: 1.0 }}, friction: 0.5, restitution: 0.0, density: 1000.0, \
         sensor: true, layers: \"\", mask: \"\" }}] }}",
        v3(half),
        v3(Vec3::ZERO)
    )
}

fn scene(entities: &str) -> String {
    format!("//! atlas scene 1\n{{\n  entities: [\n{entities}  ],\n}}\n")
}

fn floor(extra: &[String]) -> String {
    let mut components = vec![body_box("static", false, Vec3::new(20.0, 0.5, 20.0))];
    components.extend(extra.iter().cloned());
    entity_line("ent_floor", Vec3::new(0.0, -0.5, 0.0), &components)
}

/// A floor and a box of 1 m (1000 kg) that asks for contact events, dropped from 2 m.
fn drop_scene() -> String {
    let mut text = floor(&[]);
    text.push_str(&entity_line(
        "ent_crate",
        Vec3::new(0.0, 2.0, 0.0),
        &[
            body_box("dynamic", true, Vec3::splat(0.5)),
            layers("", true),
        ],
    ));
    scene(&text)
}

/// The tick (counted by the script) at which the box is lifted away by a teleport.
const LIFT: u64 = 90;

/// An `.as` script on the box: counts the began, stays and ended contacts it reads into game
/// values, keeps the largest impulse of a began contact, and lifts the box out of reach at its
/// 90th tick.
const DROP_AS: &str = "int seen = 0;
void tick(const RigidBody& body) {
    if (body.ccd) {
        seen += 1;
        int i = 0;
        while (i < contact_count()) {
            if (contact_began(i)) {
                value_set_number(\"box.began\", value_number(\"box.began\") + 1);
                if (contact_impulse(i) > value_number(\"box.hit\")) {
                    value_set_number(\"box.hit\", contact_impulse(i));
                }
            } else if (contact_ended(i)) {
                value_set_number(\"box.ended\", value_number(\"box.ended\") + 1);
            } else {
                value_set_number(\"box.stays\", value_number(\"box.stays\") + 1);
            }
            i += 1;
        }
        if (seen == 90) { teleport(30.0, 5.0, 0.0); }
    }
}
";

/// The same in Lua.
const DROP_LUA: &str = "access = { reads = { \"RigidBody\" } }
local seen = 0
function tick(e)
    if e.RigidBody.ccd then
        seen = seen + 1
        for i = 0, contact_count() - 1 do
            if contact_began(i) then
                value_set_number(\"box.began\", value_number(\"box.began\") + 1)
                if contact_impulse(i) > value_number(\"box.hit\") then
                    value_set_number(\"box.hit\", contact_impulse(i))
                end
            elseif contact_ended(i) then
                value_set_number(\"box.ended\", value_number(\"box.ended\") + 1)
            else
                value_set_number(\"box.stays\", value_number(\"box.stays\") + 1)
            end
        end
        if seen == 90 then teleport(30.0, 5.0, 0.0) end
    end
end
";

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

/// The index of `entity` after the last step.
fn listed(run: &ProjectRun, entity: Entity) -> Vec<ScriptContact> {
    run.physics().unwrap().script_contacts(entity).to_vec()
}

fn value(run: &ProjectRun, name: &str) -> f64 {
    run.game_state()
        .and_then(|s| s.value(name))
        .map_or(0.0, GameValue::number)
}

fn start(folder: &Folder, threads: usize) -> ProjectRun {
    run_project(folder.path(), |p| {
        p.threads(threads);
    })
    .unwrap()
}

/// Steps `ticks` ticks with the keys of `keys` (tick, event) and gives the index of every
/// entity of `watched` after each.
fn play(
    run: &mut ProjectRun,
    ticks: u64,
    keys: &[(u64, PlatformEvent)],
    watched: &[Entity],
) -> Vec<Vec<Vec<ScriptContact>>> {
    let mut raw = InputState::default();
    let mut out = Vec::new();
    for _ in 0..ticks {
        let tick = run.ticks();
        raw.begin_frame();
        for (_, event) in keys.iter().filter(|(t, _)| *t == tick) {
            raw.apply(event);
        }
        run.feed(&raw);
        run.step().unwrap();
        out.push(watched.iter().map(|e| listed(run, *e)).collect());
    }
    out
}

/// The phases of one entity's lists, tick by tick.
fn phases(lists: &[Vec<Vec<ScriptContact>>], at: usize) -> Vec<Vec<ScriptPhase>> {
    lists
        .iter()
        .map(|tick| tick[at].iter().map(|c| c.phase).collect())
        .collect()
}

#[test]
fn a_dropped_box_begins_stays_and_ends() {
    for (file, script) in [("drop.as", DROP_AS), ("drop.lua", DROP_LUA)] {
        let folder = Folder::new(&drop_scene(), "{}", &[(file, script)]);
        let mut run = start(&folder, 1);
        let (floor, crate_) = (entity(&mut run, "ent_floor"), entity(&mut run, "ent_crate"));
        let seen = play(&mut run, LIFT + 30, &[], &[crate_]);
        // The index: nothing while it falls, one began, stays each step, one ended, nothing.
        let mut runs: Vec<(ScriptPhase, usize)> = Vec::new();
        for tick in phases(&seen, 0) {
            match tick.as_slice() {
                [] => {}
                [phase] => match runs.last_mut() {
                    Some((last, n)) if last == phase => *n += 1,
                    _ => runs.push((*phase, 1)),
                },
                more => panic!("{file}: one contact at most: {more:?}"),
            }
        }
        let stays = runs.get(1).map_or(0, |(_, n)| *n);
        assert_eq!(
            runs,
            [
                (ScriptPhase::Began, 1),
                (ScriptPhase::Stays, stays),
                (ScriptPhase::Ended, 1)
            ],
            "{file}"
        );
        assert!(stays > 40, "{file}: {stays}");
        for tick in &seen {
            for contact in &tick[0] {
                assert_eq!(contact.other, floor, "{file}");
            }
        }
        // The script read the same: one began with the landing's impulse (about 1000 kg at
        // 5.4 m/s; a box at rest pushes 1000 kg * 9.81 m/s^2 * 1/60 s, about 164 N s, a step),
        // stays, one ended.
        assert_eq!(value(&run, "box.began"), 1.0, "{file}");
        assert_eq!(value(&run, "box.ended"), 1.0, "{file}");
        assert!(value(&run, "box.stays") > 40.0, "{file}");
        assert!(
            value(&run, "box.hit") > 1000.0,
            "{file}: {}",
            value(&run, "box.hit")
        );
    }
}

#[test]
fn each_side_of_a_pair_sees_the_other_and_its_own_normal() {
    let folder = Folder::new(&drop_scene(), "{}", &[]);
    let mut run = start(&folder, 1);
    let (floor, crate_) = (entity(&mut run, "ent_floor"), entity(&mut run, "ent_crate"));
    let seen = play(&mut run, 90, &[], &[crate_, floor]);
    let last = seen.last().unwrap();
    let ([on_box], [on_floor]) = (last[0].as_slice(), last[1].as_slice()) else {
        panic!("one contact each: {last:?}");
    };
    assert_eq!(on_box.other, floor);
    assert_eq!(on_floor.other, crate_);
    assert_eq!(on_box.phase, ScriptPhase::Stays);
    assert_eq!(on_floor.phase, ScriptPhase::Stays);
    // The normal points from the other towards the entity: up for the box, down for the floor.
    assert!((on_box.normal - Vec3::Y).length() < 1e-6, "{on_box:?}");
    assert!((on_floor.normal + Vec3::Y).length() < 1e-6, "{on_floor:?}");
    assert_eq!(on_box.point, on_floor.point);
    assert!(
        on_box.point.y.abs() < 0.05,
        "on the floor's top: {on_box:?}"
    );
    assert_eq!(on_box.impulse, on_floor.impulse);
    assert!(
        on_box.impulse > 100.0,
        "the box's weight in a step: {on_box:?}"
    );
    assert!(!on_box.sensor && !on_floor.sensor);
}

/// The settings of the zone scene: two named layers.
const ZONE_LAYERS: &str = "{ collision: { layer_names: \"solid, walker\" } }";

/// A zone script: counts the sensor contacts that began with an entity on the layer `walker`.
const ZONE_AS: &str = "void tick(const RigidBody& body) {
    int i = 0;
    while (i < contact_count()) {
        if (contact_began(i) && contact_sensor(i)) {
            value_set_number(\"zone.began\", value_number(\"zone.began\") + 1);
            if (contact_other_on(i, \"walker\")) {
                value_set_number(\"zone.walker\", value_number(\"zone.walker\") + 1);
            }
            if (contact_other_on(i, \"solid\") || contact_other_on(i, \"nowhere\")) {
                value_set_number(\"zone.wrong\", 1);
            }
            if (contact_other_on(i, \"1\")) {
                value_set_number(\"zone.numbered\", 1);
            }
        }
        i += 1;
    }
}
";

/// A floor, a sensor zone 2 m ahead and a character on the layer `walker` that walks through
/// it (W held from tick 0 to 90).
fn zone_scene() -> String {
    let mut text = floor(&[]);
    text.push_str(&entity_line(
        "ent_sensor",
        Vec3::new(0.0, 1.0, -2.0),
        &[zone(Vec3::new(1.0, 1.0, 0.5))],
    ));
    text.push_str(&entity_line(
        "ent_walker",
        Vec3::new(0.0, 0.92, 0.0),
        &[
            "CharacterController: { radius: 0.3, half_height: 0.6, skin: 0.02, max_step: 0.35, \
             max_slope: 45.0, snap: 0.3, speed: 2.0, jump_speed: 5.0, gravity: 9.81, \
             up: { x: 0.0, y: 1.0, z: 0.0 } }"
                .to_owned(),
            layers("walker", false),
        ],
    ));
    scene(&text)
}

fn walk() -> [(u64, PlatformEvent); 2] {
    let key = |state| PlatformEvent::Key {
        key: Key::Char('W'),
        state,
        repeat: false,
    };
    [
        (0, key(ButtonState::Pressed)),
        (90, key(ButtonState::Released)),
    ]
}

#[test]
fn a_sensor_zone_sees_the_walker_layer() {
    let folder = Folder::new(&zone_scene(), ZONE_LAYERS, &[("zone.as", ZONE_AS)]);
    let mut run = start(&folder, 1);
    let (zone, walker) = (
        entity(&mut run, "ent_sensor"),
        entity(&mut run, "ent_walker"),
    );
    let seen = play(&mut run, 120, &walk(), &[zone]);
    let began: Vec<&ScriptContact> = seen
        .iter()
        .flat_map(|tick| &tick[0])
        .filter(|c| c.phase == ScriptPhase::Began)
        .collect();
    assert_eq!(began.len(), 1, "{seen:?}");
    assert_eq!(began[0].other, walker);
    assert!(began[0].sensor);
    assert_eq!(
        (began[0].point, began[0].normal, began[0].impulse),
        (Vec3::ZERO, Vec3::ZERO, 0.0),
        "a sensor contact carries zeros"
    );
    assert_eq!(value(&run, "zone.began"), 1.0);
    assert_eq!(value(&run, "zone.walker"), 1.0);
    assert_eq!(value(&run, "zone.wrong"), 0.0);
    assert_eq!(value(&run, "zone.numbered"), 1.0, "layer 1 is `walker`");
}

#[test]
fn a_body_that_did_not_ask_reports_only_sensors() {
    // A box that does not ask rests on a floor that does not ask, inside a sensor zone.
    let mut text = floor(&[]);
    text.push_str(&entity_line(
        "ent_crate",
        Vec3::new(0.0, 0.5, 0.0),
        &[body_box("dynamic", false, Vec3::splat(0.5))],
    ));
    text.push_str(&entity_line(
        "ent_sensor",
        Vec3::new(0.0, 0.5, 0.0),
        &[zone(Vec3::splat(2.0))],
    ));
    let folder = Folder::new(&scene(&text), "{}", &[]);
    let mut run = start(&folder, 1);
    let (floor, crate_, zone) = (
        entity(&mut run, "ent_floor"),
        entity(&mut run, "ent_crate"),
        entity(&mut run, "ent_sensor"),
    );
    let seen = play(&mut run, 30, &[], &[crate_, floor]);
    for tick in &seen {
        assert!(
            tick[0].iter().all(|c| c.sensor && c.other == zone),
            "{tick:?}"
        );
        assert!(tick[1].iter().all(|c| c.sensor), "{tick:?}");
    }
    assert_eq!(seen.last().unwrap()[0].len(), 1, "the zone's overlap stays");
}

fn body(raw: u64) -> BodyId {
    BodyId::from_raw(raw)
}

fn sample(a: u64, b: u64, sensor: bool, y: f64) -> ContactSample {
    let (normal, point) = if sensor {
        (Vec3::ZERO, Vec3::ZERO)
    } else {
        (Vec3::Y, Vec3::new(0.0, y, 0.0))
    };
    ContactSample {
        body_a: body(a),
        body_b: body(b),
        sensor,
        point,
        normal,
        impulse: if sensor { 0.0 } else { y },
    }
}

#[test]
fn contacts_are_sorted_by_the_other_entity_then_phase() {
    let mut world = World::new();
    let entities: Vec<Entity> = (0..5)
        .map(|_| world.spawn((SceneId(String::new()),)).unwrap())
        .collect();
    // Body k belongs to entity 4 - k, so the body order is not the entity order.
    let owners: BTreeMap<BodyId, Entity> = (0..5)
        .map(|k| (body(k), entities[4 - k as usize]))
        .collect();
    let events = [
        ContactEvent {
            body_a: body(0),
            body_b: body(3),
            phase: ContactPhase::Started,
        },
        ContactEvent {
            body_a: body(0),
            body_b: body(1),
            phase: ContactPhase::Stopped,
        },
        ContactEvent {
            body_a: body(0),
            body_b: body(4),
            phase: ContactPhase::Left,
        },
        // Body 2 also begins to sense body 1 (no sensor sample of that pair in the step).
        ContactEvent {
            body_a: body(1),
            body_b: body(2),
            phase: ContactPhase::Entered,
        },
        // A pair whose body has no entity is left out.
        ContactEvent {
            body_a: body(0),
            body_b: body(9),
            phase: ContactPhase::Started,
        },
    ];
    let samples = [
        sample(0, 2, false, 2.0),
        sample(0, 3, false, 3.0),
        sample(0, 4, true, 0.0),
        sample(1, 2, false, 5.0),
        sample(0, 9, false, 9.0),
    ];
    let index = crate::script_contacts::index(&events, &samples, &owners);
    // Entity 4 owns body 0: it touches body 1 (entity 3, ended), body 2 (entity 2, stays),
    // body 3 (entity 1, began) and body 4 (entity 0: the zone left and the sensor sample stays
    // in the same step, so both are listed).
    let of = |e: usize| index.get(&entities[e]).cloned().unwrap_or_default();
    let summary: Vec<(Entity, ScriptPhase, bool)> =
        of(4).iter().map(|c| (c.other, c.phase, c.sensor)).collect();
    assert_eq!(
        summary,
        [
            (entities[0], ScriptPhase::Stays, true),
            (entities[0], ScriptPhase::Ended, true),
            (entities[1], ScriptPhase::Began, false),
            (entities[2], ScriptPhase::Stays, false),
            (entities[3], ScriptPhase::Ended, false),
        ]
    );
    // From the side of body 0's entity the normal points from the other towards it: the
    // sample's normal runs from body 0 to body 3, so it is turned round; body 3's entity keeps
    // it. An ended contact carries zeros.
    let began = of(4)[2];
    assert_eq!(
        (began.normal, began.point, began.impulse),
        (-Vec3::Y, Vec3::new(0.0, 3.0, 0.0), 3.0)
    );
    let other_side = of(1);
    assert_eq!(other_side.len(), 1);
    assert_eq!(
        (other_side[0].other, other_side[0].phase),
        (entities[4], ScriptPhase::Began)
    );
    assert_eq!(other_side[0].normal, Vec3::Y);
    let ended = of(4)[4];
    assert_eq!(
        (ended.normal, ended.point, ended.impulse),
        (Vec3::ZERO, Vec3::ZERO, 0.0)
    );
    // Entity 2 (body 2) touches body 0 and body 1, both staying, and began to sense body 1:
    // began comes before stays for the same other entity, whatever the kind of contact.
    let summary: Vec<(Entity, ScriptPhase, bool)> =
        of(2).iter().map(|c| (c.other, c.phase, c.sensor)).collect();
    assert_eq!(
        summary,
        [
            (entities[3], ScriptPhase::Began, true),
            (entities[3], ScriptPhase::Stays, false),
            (entities[4], ScriptPhase::Stays, false),
        ]
    );
    assert!(of(0).iter().all(|c| c.other == entities[4]));
    assert_eq!(index.len(), 5, "every entity of a listed pair has its list");
}

#[test]
fn script_contacts_are_the_same_at_1_and_4_threads_after_a_restore_and_in_a_replay() {
    let folder = Folder::new(&drop_scene(), "{}", &[]);
    let mut lists = Vec::new();
    for threads in [1, 4] {
        let mut run = start(&folder, threads);
        let watched = [entity(&mut run, "ent_crate"), entity(&mut run, "ent_floor")];
        lists.push(play(&mut run, 90, &[], &watched));
    }
    assert_eq!(lists[0], lists[1], "1 and 4 threads");
    // A replay of the same run from a restore at tick 30 lists the same contacts.
    let mut run = start(&folder, 1);
    let watched = [entity(&mut run, "ent_crate"), entity(&mut run, "ent_floor")];
    play(&mut run, 30, &[], &watched);
    let save = run.save_physics().unwrap().unwrap();
    let first = play(&mut run, 60, &[], &watched);
    assert_eq!(first, lists[0][30..], "the run that saved");
    run.restore_physics(&save).unwrap();
    assert!(
        watched.iter().all(|e| listed(&run, *e).is_empty()),
        "a restore empties the index"
    );
    let again = play(&mut run, 60, &[], &watched);
    assert_eq!(again, first, "the replay after the restore");
}
