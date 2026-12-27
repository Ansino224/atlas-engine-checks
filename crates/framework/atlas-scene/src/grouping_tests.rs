//! Tests of folders and groups (GR-1): a Folder never moves its children, a Group moves its parts
//! as one, the readers walk the tree in tree order, and the two components load from text.

#![expect(
    clippy::float_cmp,
    reason = "a folder or a pivot write must keep matrices bit for bit"
)]

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_format::{parse, to_text, Limits, StableId};
use atlas_math::{Mat4, Quat, Transform, Vec3};
use atlas_reflect::{reflect, Describe, Reflect, Value};

use crate::{
    children, descendants, find_in, flatten, group_pivot, propagate, set_group_pivot,
    set_local_transform, spawn_flat_registered, Flat, FlatEntity, FlatRelation, FlattenLimits,
    Folder, Group, LocalTransform, Parent, Prefab, PrefabLibrary, Registry, WorldMatrix,
};

/// A name for the tests to find things by (a run finds by its scene id the same way).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Label {
    text: String,
}
reflect!(Label { text: String });

fn at(x: f64, y: f64, z: f64) -> LocalTransform {
    LocalTransform(Transform {
        translation: Vec3::new(x, y, z),
        ..Transform::default()
    })
}

fn turned(x: f64, y: f64, z: f64, angle: f64, scale: f64) -> Transform {
    Transform {
        translation: Vec3::new(x, y, z),
        rotation: Quat::from_rotation_y(angle),
        scale: Vec3::splat(scale),
    }
}

fn world_of(world: &World, entity: Entity) -> Mat4 {
    world.get::<WorldMatrix>(entity).unwrap().0
}

fn local_of(world: &World, entity: Entity) -> Transform {
    world.get::<LocalTransform>(entity).unwrap().0
}

fn code(result: Result<impl std::fmt::Debug>) -> String {
    let error: AtlasError = result.unwrap_err();
    error.to_string()
}

fn named(world: &mut World, text: &str, local: LocalTransform, parent: Option<Entity>) -> Entity {
    let label = Label {
        text: text.to_owned(),
    };
    let entity = world.spawn((local, label)).unwrap();
    if let Some(parent) = parent {
        world.insert(entity, Parent(parent));
    }
    entity
}

/// A Folder at the root holding a Group at x = 10 with two parts, and a loose box.
struct Scene {
    world: World,
    folder: Entity,
    group: Entity,
    parts: [Entity; 2],
    loose: Entity,
}

fn scene() -> Scene {
    let mut world = World::new();
    let folder = named(&mut world, "Spawns", LocalTransform::default(), None);
    world.insert(folder, Folder::default());
    let group = named(&mut world, "Cart", at(10.0, 0.0, 0.0), Some(folder));
    world.insert(group, Group::default());
    let a = named(&mut world, "Wheel", at(1.0, 0.0, 0.0), Some(group));
    let b = named(&mut world, "Body", at(-1.0, 2.0, 0.0), Some(group));
    let loose = named(&mut world, "Crate", at(3.0, 0.0, 4.0), Some(folder));
    propagate(&mut world).unwrap();
    Scene {
        world,
        folder,
        group,
        parts: [a, b],
        loose,
    }
}

#[test]
fn folder_never_moves_its_children() {
    let mut s = scene();
    let before = world_of(&s.world, s.loose);
    assert_eq!(before, at(3.0, 0.0, 4.0).0.matrix(), "local equals world");
    for moved in [
        turned(5.0, 0.0, 0.0, 0.0, 1.0),
        turned(0.0, 0.0, 0.0, 0.5, 1.0),
        turned(0.0, 0.0, 0.0, 0.0, 2.0),
    ] {
        let text = code(set_local_transform(&mut s.world, s.folder, moved));
        assert!(text.contains("ATL-SCENE-0019"), "{text}");
        assert_eq!(local_of(&s.world, s.folder), Transform::default());
    }
    set_local_transform(&mut s.world, s.folder, Transform::default()).unwrap();
    propagate(&mut s.world).unwrap();
    assert_eq!(world_of(&s.world, s.loose), before);
    assert_eq!(world_of(&s.world, s.folder), Mat4::IDENTITY);
    // Any entity that is not a folder takes the write.
    set_local_transform(&mut s.world, s.loose, turned(7.0, 0.0, 0.0, 0.0, 1.0)).unwrap();
    assert_eq!(local_of(&s.world, s.loose).translation.x, 7.0);
}

fn id(text: &str) -> StableId {
    StableId::parse(text).unwrap()
}

fn row(name: &str, fields: Vec<(&str, Value)>) -> FlatEntity {
    FlatEntity {
        id: id(name),
        origin: Vec::new(),
        fields: fields.into_iter().map(|(n, v)| (n.to_owned(), v)).collect(),
    }
}

fn floats(values: &[f64]) -> Value {
    Value::List(values.iter().map(|&v| Value::Float(v)).collect())
}

fn position(p: [f64; 3]) -> Value {
    Value::Struct(vec![("position".into(), floats(&p))])
}

fn registry() -> Registry {
    let mut r = Registry::new();
    r.register::<Folder>().unwrap();
    r.register::<Group>().unwrap();
    r.register::<Label>().unwrap();
    r
}

fn folder_scene(folder_transform: Option<Value>) -> Flat {
    let mut folder = vec![("Folder", Value::Struct(Vec::new()))];
    if let Some(t) = folder_transform {
        folder.push(("transform", t));
    }
    Flat {
        entities: vec![
            row("ent_cart1", vec![("Group", Group::default().to_value())]),
            row("ent_spawns", folder),
            row("ent_point1", vec![("transform", position([1.0, 2.0, 3.0]))]),
        ],
        relations: vec![
            FlatRelation {
                from: id("ent_spawns"),
                kind: "parent".into(),
                to: id("ent_cart1"),
            },
            FlatRelation {
                from: id("ent_point1"),
                kind: "parent".into(),
                to: id("ent_spawns"),
            },
        ],
        ..Flat::default()
    }
}

#[test]
fn folder_without_transform_loads_as_identity() {
    let mut world = World::new();
    let spawned = spawn_flat_registered(&mut world, &folder_scene(None), &registry()).unwrap();
    let [cart, spawns, point] = spawned[..] else {
        panic!("{spawned:?}")
    };
    assert_eq!(local_of(&world, spawns), Transform::default());
    assert_eq!(local_of(&world, cart), Transform::default(), "a group too");
    let report = propagate(&mut world).unwrap();
    assert!(report.orphans.is_empty(), "{:?}", report.orphans);
    assert_eq!(
        report.depth, 2,
        "the point is under the folder, under the group"
    );
    assert_eq!(
        world_of(&world, point),
        at(1.0, 2.0, 3.0).0.matrix(),
        "a folder adds nothing to the place of its children"
    );
}

#[test]
fn folder_with_a_transform_is_refused() {
    for (transform, part) in [
        (position([1.0, 0.0, 0.0]), "translation"),
        (
            Value::Struct(vec![("scale".into(), floats(&[2.0, 2.0, 2.0]))]),
            "scale",
        ),
        (
            Value::Struct(vec![("rotation".into(), floats(&[0.0, 1.0, 0.0, 1.0]))]),
            "rotation",
        ),
    ] {
        let mut world = World::new();
        let flat = folder_scene(Some(transform));
        let text = code(spawn_flat_registered(&mut world, &flat, &registry()));
        assert!(text.contains("ATL-SCENE-0019"), "{text}");
        assert!(text.contains("ent_spawns") && text.contains(part), "{text}");
        assert_eq!(world.len(), 0, "nothing is spawned");
    }
    // The identity written out is a transform a folder may have.
    for identity in [
        Value::Struct(Vec::new()),
        position([0.0, 0.0, 0.0]),
        Value::Struct(vec![
            ("rotation".into(), floats(&[0.0, 0.0, 0.0, 2.0])),
            ("scale".into(), floats(&[1.0, 1.0, 1.0])),
        ]),
    ] {
        let mut world = World::new();
        let flat = folder_scene(Some(identity));
        spawn_flat_registered(&mut world, &flat, &registry()).unwrap();
    }
}

#[test]
fn group_moves_its_children_as_one() {
    let mut s = scene();
    let offsets: Vec<Mat4> = s
        .parts
        .iter()
        .map(|&p| world_of(&s.world, s.group).inverse() * world_of(&s.world, p))
        .collect();
    let pivot = turned(20.0, 1.0, -3.0, 0.75, 2.0);
    set_group_pivot(&mut s.world, s.group, pivot).unwrap();
    propagate(&mut s.world).unwrap();
    let group = world_of(&s.world, s.group);
    assert_eq!(group, pivot.matrix(), "the folder above adds nothing");
    for (&part, offset) in s.parts.iter().zip(&offsets) {
        let local = local_of(&s.world, part).matrix();
        assert_eq!(world_of(&s.world, part), group * local);
        let kept = group.inverse() * world_of(&s.world, part);
        assert!(kept.abs_diff_eq(*offset, 1e-12), "{kept:?} {offset:?}");
    }
    // The pivot reader gives the matrix the pass gives, without a pass.
    assert_eq!(group_pivot(&s.world, s.group).unwrap(), group);
    let text = code(group_pivot(&s.world, s.folder));
    assert!(text.contains("ATL-SCENE-0020"), "{text}");
}

#[test]
fn group_pivot_reads_a_nested_group_without_a_pass() {
    let mut s = scene();
    let inner = named(&mut s.world, "Axle", at(0.0, 0.5, 0.0), Some(s.parts[0]));
    s.world.insert(inner, Group::default());
    s.world.get_mut::<LocalTransform>(s.group).unwrap().0 = turned(4.0, 0.0, 1.0, 0.3, 1.5);
    let read = group_pivot(&s.world, inner).unwrap();
    propagate(&mut s.world).unwrap();
    assert_eq!(read, world_of(&s.world, inner), "the same bits as the pass");
}

#[test]
fn the_pivot_of_a_group_does_not_follow_a_parent_that_is_off() {
    let mut s = scene();
    let inner = named(&mut s.world, "Axle", at(0.0, 0.5, 0.0), Some(s.parts[0]));
    s.world.insert(inner, Group::default());
    let check = |world: &mut World, place: Vec3| {
        let read = group_pivot(world, inner).unwrap();
        propagate(world).unwrap();
        assert_eq!(read, world_of(world, inner), "the same bits as the pass");
        assert_eq!(read.w_axis.truncate(), place);
    };
    check(&mut s.world, Vec3::new(11.0, 0.5, 0.0));
    assert!(s.world.set_enabled::<Parent>(s.parts[0], false));
    check(&mut s.world, Vec3::new(1.0, 0.5, 0.0));
    assert!(s.world.set_enabled::<LocalTransform>(s.parts[0], false));
    check(&mut s.world, Vec3::new(0.0, 0.5, 0.0));
}

#[test]
fn set_group_pivot_is_one_write() {
    let mut s = scene();
    let everyone = [s.folder, s.group, s.parts[0], s.parts[1], s.loose];
    let before: Vec<Transform> = everyone.iter().map(|&e| local_of(&s.world, e)).collect();
    let pivot = turned(-4.0, 0.0, 9.0, 1.25, 0.5);
    set_group_pivot(&mut s.world, s.group, pivot).unwrap();
    for (&entity, old) in everyone.iter().zip(&before) {
        let now = local_of(&s.world, entity);
        if entity == s.group {
            assert_eq!(now, pivot);
        } else {
            assert_eq!(now, *old, "only the group's transform is written");
        }
    }
    // Not a group, or not a finite pivot: refused, and nothing changes.
    for (entity, bad) in [
        (s.folder, pivot),
        (s.loose, pivot),
        (s.group, turned(f64::NAN, 0.0, 0.0, 0.0, 1.0)),
    ] {
        let result = set_group_pivot(&mut s.world, entity, bad);
        assert!(result.is_err(), "{entity:?}");
        assert_eq!(local_of(&s.world, s.group), pivot);
        assert_eq!(local_of(&s.world, s.loose), before[4]);
        assert_eq!(local_of(&s.world, s.folder), Transform::default());
    }
    let text = code(set_group_pivot(&mut s.world, s.loose, pivot));
    assert!(text.contains("ATL-SCENE-0020"), "{text}");
    let text = code(set_group_pivot(
        &mut s.world,
        s.group,
        turned(0.0, f64::INFINITY, 0.0, 0.0, 1.0),
    ));
    assert!(text.contains("ATL-SCENE-0018"), "{text}");
}

fn label_of(world: &World, entity: Entity) -> String {
    world.get::<Label>(entity).unwrap().text.clone()
}

#[test]
fn find_in_is_depth_first_in_tree_order() {
    let mut world = World::new();
    let root = named(&mut world, "Root", at(0.0, 0.0, 0.0), None);
    let a = named(&mut world, "A", at(0.0, 0.0, 0.0), Some(root));
    let b = named(&mut world, "Point", at(0.0, 0.0, 0.0), Some(root));
    let a1 = named(&mut world, "A1", at(0.0, 0.0, 0.0), Some(a));
    let a11 = named(&mut world, "Point", at(0.0, 0.0, 0.0), Some(a1));
    let a2 = named(&mut world, "A2", at(0.0, 0.0, 0.0), Some(a));
    let other = named(&mut world, "Point", at(0.0, 0.0, 0.0), None);
    assert_eq!(children(&mut world, root).unwrap(), [a, b]);
    assert_eq!(children(&mut world, a).unwrap(), [a1, a2]);
    assert!(children(&mut world, b).unwrap().is_empty());
    assert_eq!(descendants(&mut world, root).unwrap(), [a, a1, a11, a2, b]);
    let is = |text: &'static str| move |w: &World, e: Entity| label_of(w, e) == text;
    assert_eq!(find_in(&mut world, root, is("Point")).unwrap(), Some(a11));
    assert_eq!(find_in(&mut world, a2, is("Point")).unwrap(), None);
    assert_eq!(
        find_in(&mut world, root, is("Root")).unwrap(),
        None,
        "not itself"
    );
    assert_ne!(find_in(&mut world, root, is("Point")).unwrap(), Some(other));
    // A dead entity has nothing under it.
    assert!(world.despawn(other));
    assert!(descendants(&mut world, other).unwrap().is_empty());
}

#[test]
fn descendants_refuse_a_cycle() {
    let mut world = World::new();
    let a = named(&mut world, "A", at(0.0, 0.0, 0.0), None);
    let b = named(&mut world, "B", at(0.0, 0.0, 0.0), Some(a));
    world.insert(a, Parent(b));
    let text = code(descendants(&mut world, a));
    assert!(text.contains("ATL-SCENE-0001"), "{text}");
    let mut world = World::new();
    let a = named(&mut world, "A", at(0.0, 0.0, 0.0), None);
    world.insert(a, Group::default());
    world.insert(a, Parent(a));
    let text = code(group_pivot(&world, a));
    assert!(text.contains("ATL-SCENE-0001"), "{text}");
}

const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_spawns\", name: \"Spawns\", Folder: {} },
    { id: \"ent_cart1\", name: \"Cart\", transform: { position: [4.0, 0.0, 0.0] }, Group: { primary: \"ent_body1\" } },
    { id: \"ent_body1\", name: \"Body\", transform: { position: [0.0, 1.0, 0.0] } },
    { id: \"ent_empty\", Group: {} }
  ],
  relations: [
    { from: \"ent_cart1\", kind: \"parent\", to: \"ent_spawns\" },
    { from: \"ent_body1\", kind: \"parent\", to: \"ent_cart1\" }
  ]
}
";

#[test]
fn folder_and_group_round_trip_through_text() {
    let limits = Limits::default();
    let document = parse("scenes/main.atl", SCENE, &limits).unwrap();
    let again = parse("scenes/main.atl", &to_text(&document).unwrap(), &limits).unwrap();
    assert_eq!(again, document, "the canonical text reads back the same");
    // Names are data the registry does not spawn.
    let mut value = document.value.clone();
    if let Value::Struct(fields) = &mut value {
        for (name, field) in fields.iter_mut() {
            if let (true, Value::List(rows)) = (name == "entities", field) {
                for row in rows {
                    if let Value::Struct(f) = row {
                        f.retain(|(k, _)| k != "name");
                    }
                }
            }
        }
    }
    let prefab = Prefab::from_value("scenes/main.atl", &value).unwrap();
    let flat = flatten(&prefab, &PrefabLibrary::new(), &FlattenLimits::default()).unwrap();
    let mut world = World::new();
    let spawned = spawn_flat_registered(&mut world, &flat, &registry()).unwrap();
    let [spawns, cart, body, empty] = spawned[..] else {
        panic!("{spawned:?}")
    };
    assert_eq!(world.get::<Folder>(spawns), Some(&Folder::default()));
    let group = world.get::<Group>(cart).unwrap();
    assert_eq!(group.primary, "ent_body1");
    assert_eq!(
        world.get::<Group>(empty).unwrap().primary,
        "",
        "the default"
    );
    // What the components write is what the text holds.
    let Some(Value::List(entities)) = value.field("entities") else {
        panic!("{value:?}")
    };
    let row = |at: usize, name: &str| entities[at].field(name).unwrap().clone();
    assert_eq!(Folder::default().to_value(), row(0, "Folder"));
    assert_eq!(group.to_value(), row(1, "Group"));
    assert_eq!(Folder::type_info().name, "Folder");
    let fields = Folder::type_info().fields;
    assert_eq!(fields.iter().map(|f| f.name).collect::<Vec<_>>(), ["place"]);
    let mut back = Group::default();
    back.apply(&group.to_value()).unwrap();
    assert_eq!(&back, group);
    let mut folder = Folder::default();
    assert!(
        folder.apply(&row(1, "Group")).is_err(),
        "a folder has no such field"
    );
    assert!(folder.apply(&Value::Int(1)).is_err());
    propagate(&mut world).unwrap();
    assert_eq!(
        world_of(&world, body),
        at(4.0, 1.0, 0.0).0.matrix(),
        "the body follows the cart's pivot through the folder"
    );
}

#[cfg(feature = "sim")]
mod threads {
    use atlas_ecs::Entity;
    use atlas_math::{Seed, Transform};
    use atlas_reflect::TypeRegistry;
    use atlas_replay::{check_hash_registry, hash_world};
    use atlas_sim::{SimConfig, Simulation, System};

    use super::{at, named, turned, Label};
    use crate::{
        add_propagation, group_pivot, set_group_pivot, Folder, Group, LocalTransform, WorldMatrix,
    };

    /// Folders of groups of parts; every tick each group turns about its pivot and the first
    /// moves along x.
    fn run(threads: usize) -> u64 {
        let mut sim = Simulation::new(SimConfig {
            seed: Seed::new(11),
            rate_hz: 60,
            threads,
        })
        .unwrap();
        let mut groups: Vec<Entity> = Vec::new();
        for f in 0..4 {
            let folder = named(&mut sim.world, "Folder", LocalTransform::default(), None);
            sim.world.insert(folder, Folder::default());
            for g in 0..8 {
                let x = f64::from(f * 8 + g);
                let group = named(&mut sim.world, "Group", at(x, 0.0, 0.0), Some(folder));
                sim.world.insert(group, Group::default());
                for p in 0..6 {
                    let y = f64::from(p);
                    named(&mut sim.world, "Part", at(0.5, y, -0.25), Some(group));
                }
                groups.push(group);
            }
        }
        let first = groups[0];
        sim.add(System::new("turn.groups", move |ctx| {
            #[expect(clippy::cast_precision_loss, reason = "few ticks")]
            let angle = ctx.tick as f64 * 0.1;
            for (n, &group) in groups.iter().enumerate() {
                let place = ctx.world.get::<LocalTransform>(group).map(|l| l.0);
                let place = place.unwrap_or_default();
                let step = if n == 0 { 0.25 } else { 0.0 };
                let pivot = Transform {
                    rotation: turned(0.0, 0.0, 0.0, angle, 1.0).rotation,
                    translation: place.translation + atlas_math::Vec3::new(step, 0.0, 0.0),
                    ..place
                };
                set_group_pivot(ctx.world, group, pivot)?;
                group_pivot(ctx.world, group)?;
            }
            Ok(())
        }));
        add_propagation(&mut sim).unwrap();
        for _ in 0..12 {
            sim.step().unwrap();
        }
        let moved = sim
            .world
            .get::<LocalTransform>(first)
            .unwrap()
            .0
            .translation
            .x;
        assert!((moved - 3.0).abs() < 1e-12, "the system ran: {moved}");
        let mut types = TypeRegistry::new();
        types.register_component::<LocalTransform>().unwrap();
        types.register_component::<Folder>().unwrap();
        types.register_component::<Group>().unwrap();
        types.register_component::<Label>().unwrap();
        check_hash_registry(&types).unwrap();
        let mut hash = hash_world(&sim.world, &types);
        // The derived world matrices count too, bit for bit, in entity order.
        let mut placed: Vec<(Entity, [f64; 16])> = Vec::new();
        sim.world
            .for_each::<(&WorldMatrix,)>(|e, (m,)| placed.push((e, m.0.to_cols_array())))
            .unwrap();
        placed.sort_by_key(|(e, _)| *e);
        for (_, cols) in placed {
            for c in cols {
                hash = hash.rotate_left(5) ^ c.to_bits();
            }
        }
        hash
    }

    #[test]
    fn grouped_scene_hash_is_the_same_at_1_2_4_8_threads() {
        let one = run(1);
        for threads in [2, 4, 8] {
            assert_eq!(run(threads), one, "{threads} threads");
        }
    }
}
