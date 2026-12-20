//! Tests of spawning a flattened scene through the component registry.

use atlas_core::AtlasError;
use atlas_ecs::{Entity, World};
use atlas_format::StableId;
use atlas_math::{Quat, Vec3};
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_replay::{check_hash_registry, hash_world};
use proptest::prelude::*;

use crate::{
    flatten, propagate, spawn_flat_registered, Flat, FlatEntity, FlatRelation, FlattenLimits,
    LocalTransform, Parent, Prefab, PrefabLibrary, Registry, WorldMatrix,
};

#[derive(Clone, Debug, Default, PartialEq)]
struct Body {
    x: f64,
    y: f64,
}
reflect!(Body { x: f64, y: f64 });

#[derive(Clone, Debug, Default, PartialEq)]
struct Tag {
    name: String,
}
reflect!(Tag { name: String });

fn id(text: &str) -> StableId {
    StableId::parse(text).unwrap()
}

fn registry() -> Registry {
    let mut r = Registry::new();
    r.register::<Body>().unwrap();
    r.register::<Tag>().unwrap();
    r
}

fn body(x: f64, y: f64) -> Value {
    Value::Struct(vec![
        ("x".into(), Value::Float(x)),
        ("y".into(), Value::Float(y)),
    ])
}

fn tag(name: &str) -> Value {
    Value::Struct(vec![("name".into(), Value::Str(name.into()))])
}

fn row(name: &str, fields: Vec<(&str, Value)>) -> FlatEntity {
    FlatEntity {
        id: id(name),
        origin: Vec::new(),
        fields: fields.into_iter().map(|(n, v)| (n.to_owned(), v)).collect(),
    }
}

fn flat_of(entities: Vec<FlatEntity>) -> Flat {
    Flat {
        entities,
        ..Flat::default()
    }
}

fn floats(values: &[f64]) -> Value {
    Value::List(values.iter().map(|&v| Value::Float(v)).collect())
}

fn transform(position: [f64; 3], scale: [f64; 3]) -> Value {
    Value::Struct(vec![
        ("position".into(), floats(&position)),
        ("rotation".into(), floats(&[0.0, 0.0, 0.0, 1.0])),
        ("scale".into(), floats(&scale)),
    ])
}

fn hash(world: &World) -> u64 {
    let mut types = TypeRegistry::new();
    types.register_component::<Body>().unwrap();
    types.register_component::<Tag>().unwrap();
    check_hash_registry(&types).unwrap();
    hash_world(world, &types)
}

fn message(error: &AtlasError) -> String {
    error.to_string()
}

#[test]
fn registry_builds_bundles_from_the_document() {
    let flat = flat_of(vec![
        row(
            "ent_alpha",
            vec![("Body", body(1.0, 2.0)), ("Tag", tag("a"))],
        ),
        row("ent_bravo", vec![("Body", body(3.0, 4.0))]),
    ]);
    let mut world = World::new();
    let spawned = spawn_flat_registered(&mut world, &flat, &registry()).unwrap();
    assert_eq!(spawned.len(), 2);
    assert_eq!(
        world.get::<Body>(spawned[0]),
        Some(&Body { x: 1.0, y: 2.0 })
    );
    assert_eq!(world.get::<Tag>(spawned[0]).unwrap().name, "a");
    assert_eq!(
        world.get::<Body>(spawned[1]),
        Some(&Body { x: 3.0, y: 4.0 })
    );
    assert!(world.get::<Tag>(spawned[1]).is_none());
}

#[test]
fn registered_spawn_hash_equals_hand_built_spawn_hash() {
    let flat = flat_of(
        (0..20)
            .map(|n| {
                row(
                    &format!("ent_node{n:03}"),
                    vec![("Body", body(f64::from(n), 0.5)), ("Tag", tag("t"))],
                )
            })
            .collect(),
    );
    let mut registered = World::new();
    spawn_flat_registered(&mut registered, &flat, &registry()).unwrap();
    let mut manual = World::new();
    for n in 0..20 {
        manual
            .spawn((
                Body {
                    x: f64::from(n),
                    y: 0.5,
                },
                Tag { name: "t".into() },
            ))
            .unwrap();
    }
    assert_eq!(hash(&registered), hash(&manual));
}

#[test]
fn registered_spawn_is_deterministic_across_thread_counts() {
    let flat = flat_of(
        (0..50)
            .map(|n| {
                row(
                    &format!("ent_node{n:03}"),
                    vec![("Body", body(f64::from(n), 1.0))],
                )
            })
            .collect(),
    );
    let expected = {
        let mut w = World::new();
        spawn_flat_registered(&mut w, &flat, &registry()).unwrap();
        hash(&w)
    };
    let hashes: Vec<u64> = (1..=8)
        .map(|_| {
            let flat = flat.clone();
            std::thread::spawn(move || {
                let mut w = World::new();
                spawn_flat_registered(&mut w, &flat, &registry()).unwrap();
                hash(&w)
            })
            .join()
            .unwrap()
        })
        .collect();
    assert!(hashes.iter().all(|&h| h == expected));
}

#[test]
fn unknown_component_is_a_coded_error_naming_entity_and_component() {
    let flat = flat_of(vec![row("ent_alpha", vec![("Nope", body(0.0, 0.0))])]);
    let text = message(&spawn_flat_registered(&mut World::new(), &flat, &registry()).unwrap_err());
    assert!(text.contains("ATL-SCENE-0012"), "{text}");
    assert!(
        text.contains("ent_alpha") && text.contains("Nope"),
        "{text}"
    );
}

#[test]
fn wrong_field_type_is_a_coded_error_naming_the_field() {
    let wrong = Value::Struct(vec![
        ("x".into(), Value::Str("far".into())),
        ("y".into(), Value::Float(0.0)),
    ]);
    let flat = flat_of(vec![row("ent_alpha", vec![("Body", wrong)])]);
    let text = message(&spawn_flat_registered(&mut World::new(), &flat, &registry()).unwrap_err());
    assert!(text.contains("ATL-SCENE-0014"), "{text}");
    assert!(
        text.contains("ent_alpha") && text.contains("Body") && text.contains("`x`"),
        "{text}"
    );
}

#[test]
fn missing_required_field_is_a_coded_error() {
    let partial = Value::Struct(vec![("x".into(), Value::Float(1.0))]);
    let flat = flat_of(vec![row("ent_alpha", vec![("Body", partial)])]);
    let text = message(&spawn_flat_registered(&mut World::new(), &flat, &registry()).unwrap_err());
    assert!(text.contains("ATL-SCENE-0015"), "{text}");
    assert!(text.contains("`y`") && text.contains("Body"), "{text}");
}

/// A component whose `damping` declares a reflected default that differs from its Rust
/// `Default` (so the test sees which one a missing field takes); `stiffness` declares none.
#[derive(Clone, Debug, PartialEq)]
struct Spring {
    stiffness: f64,
    damping: f64,
}
impl Default for Spring {
    fn default() -> Self {
        Self {
            stiffness: 1.0,
            damping: 0.0,
        }
    }
}
reflect!(Spring {
    stiffness: f64,
    damping: f64[default(0.5)]
});

#[test]
fn a_missing_field_takes_its_reflected_default() {
    let mut registry = Registry::new();
    registry.register::<Spring>().unwrap();
    let spring = |fields: Vec<(&str, f64)>| {
        let fields = fields
            .into_iter()
            .map(|(n, v)| (n.to_owned(), Value::Float(v)))
            .collect();
        flat_of(vec![row(
            "ent_alpha",
            vec![("Spring", Value::Struct(fields))],
        )])
    };
    let mut world = World::new();
    let e = spawn_flat_registered(&mut world, &spring(vec![("stiffness", 3.0)]), &registry);
    let got = world.get::<Spring>(e.unwrap()[0]).cloned();
    assert_eq!(
        got,
        Some(Spring {
            stiffness: 3.0,
            damping: 0.5
        }),
        "the declared default, not the Rust one"
    );
    // A field that is given keeps its value.
    let mut world = World::new();
    let e = spawn_flat_registered(
        &mut world,
        &spring(vec![("stiffness", 3.0), ("damping", 0.25)]),
        &registry,
    )
    .unwrap();
    assert_eq!(world.get::<Spring>(e[0]).map(|s| s.damping), Some(0.25));
    // A field without a declared default is still required.
    let error = spawn_flat_registered(
        &mut World::new(),
        &spring(vec![("damping", 0.5)]),
        &registry,
    )
    .unwrap_err();
    let text = message(&error);
    assert!(
        text.contains("ATL-SCENE-0015") && text.contains("`stiffness`"),
        "{text}"
    );
}

#[test]
fn an_error_spawns_nothing() {
    let flat = flat_of(vec![
        row("ent_alpha", vec![("Body", body(1.0, 1.0))]),
        row("ent_bravo", vec![("Body", body(2.0, 2.0))]),
        row("ent_chuck", vec![("Nope", body(0.0, 0.0))]),
    ]);
    let mut world = World::new();
    assert!(spawn_flat_registered(&mut world, &flat, &registry()).is_err());
    assert_eq!(world.len(), 0);
}

fn scene_text() -> &'static str {
    "//! atlas prefab 1\n{ entities: [\n\
     { id: \"ent_rootroot\", transform: { position: [10.0, 0.0, 0.0] } },\n\
     { id: \"ent_child\", transform: { position: [0.0, 5.0, 0.0] } },\n\
     { id: \"ent_freedom\" },\n\
     ], relations: [ { kind: \"parent\", from: \"ent_child\", to: \"ent_rootroot\" } ] }"
}

fn flatten_scene() -> Flat {
    let root = Prefab::from_text("scene.atl", scene_text()).unwrap();
    flatten(&root, &PrefabLibrary::new(), &FlattenLimits::default()).unwrap()
}

#[test]
fn parent_link_comes_from_the_flatten_tree() {
    let flat = flatten_scene();
    let mut world = World::new();
    let e = spawn_flat_registered(&mut world, &flat, &registry()).unwrap();
    assert_eq!(world.get::<Parent>(e[1]), Some(&Parent(e[0])));
    assert!(world.get::<Parent>(e[0]).is_none());
    assert!(world.get::<Parent>(e[2]).is_none());
}

#[test]
fn local_transform_from_the_transform_field() {
    let flat = flat_of(vec![row(
        "ent_alpha",
        vec![("transform", transform([1.0, 2.0, 3.0], [2.0, 2.0, 2.0]))],
    )]);
    let mut world = World::new();
    let e = spawn_flat_registered(&mut world, &flat, &registry()).unwrap();
    let local = world.get::<LocalTransform>(e[0]).unwrap();
    assert_eq!(local.0.translation, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(local.0.rotation, Quat::IDENTITY);
    assert_eq!(local.0.scale, Vec3::new(2.0, 2.0, 2.0));
}

#[test]
fn propagate_after_registered_spawn_gives_expected_world_matrices() {
    let flat = flatten_scene();
    let mut world = World::new();
    let e = spawn_flat_registered(&mut world, &flat, &registry()).unwrap();
    propagate(&mut world).unwrap();
    let child = world.get::<WorldMatrix>(e[1]).unwrap().0;
    assert_eq!(child.w_axis.truncate(), Vec3::new(10.0, 5.0, 0.0));
}

#[test]
fn duplicate_registration_is_refused() {
    let mut r = Registry::new();
    r.register::<Body>().unwrap();
    let text = message(&r.register::<Body>().err().unwrap());
    assert!(
        text.contains("ATL-SCENE-0016") && text.contains("Body"),
        "{text}"
    );
}

#[test]
fn bad_parent_links_are_coded_errors() {
    let mut flat = flat_of(vec![row("ent_alpha", vec![]), row("ent_bravo", vec![])]);
    flat.relations = vec![FlatRelation {
        from: id("ent_alpha"),
        kind: "parent".into(),
        to: id("ent_missing"),
    }];
    let text = message(&spawn_flat_registered(&mut World::new(), &flat, &registry()).unwrap_err());
    assert!(
        text.contains("ATL-SCENE-0017") && text.contains("ent_alpha"),
        "{text}"
    );
    flat.relations = vec![
        FlatRelation {
            from: id("ent_alpha"),
            kind: "parent".into(),
            to: id("ent_bravo"),
        },
        FlatRelation {
            from: id("ent_alpha"),
            kind: "parent".into(),
            to: id("ent_alpha"),
        },
    ];
    let text = message(&spawn_flat_registered(&mut World::new(), &flat, &registry()).unwrap_err());
    assert!(text.contains("ATL-SCENE-0017"), "{text}");
}

#[test]
fn bad_transform_is_a_coded_error() {
    for bad in [
        transform([0.0; 3], [0.0, 1.0, 1.0]),
        Value::Float(1.0),
        Value::Struct(vec![("rotation".into(), floats(&[0.0, 0.0, 0.0, 0.0]))]),
        Value::Struct(vec![("shear".into(), floats(&[0.0]))]),
        Value::Struct(vec![("position".into(), floats(&[1.0, 2.0]))]),
        Value::Struct(vec![("position".into(), floats(&[f64::NAN, 0.0, 0.0]))]),
    ] {
        let flat = flat_of(vec![row("ent_alpha", vec![("transform", bad)])]);
        let text =
            message(&spawn_flat_registered(&mut World::new(), &flat, &registry()).unwrap_err());
        assert!(
            text.contains("ATL-SCENE-001") && text.contains("transform"),
            "{text}"
        );
    }
}

#[test]
fn id_component_is_added_to_every_entity() {
    let mut r = registry();
    r.id_component(|id| Tag {
        name: id.as_str().to_owned(),
    });
    let flat = flat_of(vec![row("ent_alpha", vec![])]);
    let mut world = World::new();
    let e = spawn_flat_registered(&mut world, &flat, &r).unwrap();
    assert_eq!(world.get::<Tag>(e[0]).unwrap().name, "ent_alpha");
}

#[test]
fn rotation_is_normalised_and_integers_are_numbers() {
    let value = Value::Struct(vec![
        ("rotation".into(), floats(&[0.0, 0.0, 0.0, 2.0])),
        (
            "position".into(),
            Value::List(vec![Value::Int(-1), Value::UInt(2), Value::Float(0.5)]),
        ),
    ]);
    let flat = flat_of(vec![row("ent_alpha", vec![("transform", value)])]);
    let mut world = World::new();
    let e = spawn_flat_registered(&mut world, &flat, &registry()).unwrap();
    let local = world.get::<LocalTransform>(e[0]).unwrap();
    assert_eq!(local.0.rotation, Quat::IDENTITY);
    assert_eq!(local.0.translation, Vec3::new(-1.0, 2.0, 0.5));
}

#[test]
fn an_id_field_is_the_identity_and_not_a_component() {
    let flat = flat_of(vec![row(
        "ent_alpha",
        vec![
            ("id", Value::Str("ent_alpha".into())),
            ("Body", body(1.0, 1.0)),
        ],
    )]);
    spawn_flat_registered(&mut World::new(), &flat, &registry()).unwrap();
}

#[test]
fn reserved_names_cannot_be_registered() {
    #[expect(non_camel_case_types, reason = "the name the document uses")]
    #[derive(Default)]
    struct transform {
        x: f64,
    }
    reflect!(transform { x: f64 });
    let text = message(&Registry::new().register::<transform>().err().unwrap());
    assert!(text.contains("ATL-SCENE-0016"), "{text}");
}

fn arb_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        any::<u64>().prop_map(Value::UInt),
        any::<f64>().prop_map(Value::Float),
        "[a-z]{0,6}".prop_map(Value::Str),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::List),
            prop::collection::vec(("[a-z]{1,3}", inner), 0..4).prop_map(Value::Struct),
        ]
    })
}

proptest! {
    #[test]
    fn arbitrary_field_values_never_panic_the_registry(
        names in prop::collection::vec(prop::sample::select(vec!["Body", "Tag", "transform", "Nope", "x"]), 0..4),
        values in prop::collection::vec(arb_value(), 4),
    ) {
        let fields = names.into_iter().zip(values).collect::<Vec<_>>();
        let flat = flat_of(vec![row("ent_alpha", fields)]);
        let mut world = World::new();
        let result = spawn_flat_registered(&mut world, &flat, &registry());
        if result.is_err() {
            prop_assert_eq!(world.len(), 0);
        }
    }

    #[test]
    fn random_trees_spawn_like_sequential_spawn(
        nodes in prop::collection::vec((0u8..3, -50i32..50, prop::option::of(0usize..1000)), 1..30),
    ) {
        let mut rows = Vec::new();
        let mut relations = Vec::new();
        for (n, &(kind, x, parent)) in nodes.iter().enumerate() {
            let mut fields = vec![("Body", body(f64::from(x), 0.0))];
            if kind > 0 {
                fields.push(("transform", transform([f64::from(x), 1.0, 2.0], [1.0, 1.0, 1.0])));
            }
            rows.push(row(&format!("ent_node{n:03}"), fields));
            if let Some(p) = parent.filter(|_| n > 0) {
                relations.push(FlatRelation {
                    from: id(&format!("ent_node{n:03}")),
                    kind: "parent".into(),
                    to: id(&format!("ent_node{:03}", p % n)),
                });
            }
        }
        let mut flat = flat_of(rows);
        flat.relations = relations.clone();
        let mut registered = World::new();
        let ids = spawn_flat_registered(&mut registered, &flat, &registry()).unwrap();

        let mut manual = World::new();
        let mut made: Vec<Entity> = Vec::new();
        for &(kind, x, _) in &nodes {
            let entity = manual.spawn((Body { x: f64::from(x), y: 0.0 },)).unwrap();
            if kind > 0 {
                manual.insert(entity, LocalTransform(atlas_math::Transform {
                    translation: Vec3::new(f64::from(x), 1.0, 2.0),
                    rotation: Quat::IDENTITY,
                    scale: Vec3::ONE,
                }));
            }
            made.push(entity);
        }
        for r in &relations {
            let from = flat.entities.iter().position(|e| e.id == r.from).unwrap();
            let to = flat.entities.iter().position(|e| e.id == r.to).unwrap();
            manual.insert(made[from], Parent(made[to]));
        }
        prop_assert_eq!(hash(&registered), hash(&manual));
        for (a, b) in ids.iter().zip(&made) {
            prop_assert_eq!(registered.get::<LocalTransform>(*a), manual.get::<LocalTransform>(*b));
            prop_assert_eq!(
                registered.get::<Parent>(*a).map(|p| p.0.index()),
                manual.get::<Parent>(*b).map(|p| p.0.index())
            );
        }
    }
}
