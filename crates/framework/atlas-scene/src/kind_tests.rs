//! Tests of entity kinds and sections (HO-1): the kind follows the role order, a package
//! component's declared kind wins over the name rules, a Folder's `place` round-trips through the
//! text and is not written when empty, and `section_for` finds the first root Folder of a kind.

use atlas_core::AtlasError;
use atlas_ecs::{Entity, World};
use atlas_format::{parse, to_text, Limits};
use atlas_reflect::{reflect, Reflect, Value};

use crate::{
    engine_components, entity_kind, flatten, kind_by_name, section_for, spawn_flat_registered,
    ComponentNames, FlattenLimits, Folder, Group, Kind, Kinds, Parent, Prefab, PrefabLibrary,
    Registry,
};

/// One component of each kind, in the role order (an empty entity has none).
const ONE_OF_EACH: [(&str, Kind); 12] = [
    ("Light", Kind::Light),
    ("Environment", Kind::Environment),
    ("Camera", Kind::Camera),
    ("CharacterController", Kind::Character),
    ("UiScreen", Kind::Interface),
    ("ScriptRunner", Kind::Script),
    ("Look", Kind::Drawn),
    ("ParticleEmitter", Kind::Effect),
    ("AudioSource", Kind::Audio),
    ("RigidBody", Kind::Physics),
    ("Folder", Kind::Folder),
    ("Group", Kind::Group),
];

#[test]
fn kind_follows_the_role_order() {
    let names: Vec<&str> = Kind::ALL.iter().map(|k| k.name()).collect();
    assert_eq!(
        names,
        [
            "light",
            "environment",
            "camera",
            "character",
            "interface",
            "script",
            "drawn",
            "effect",
            "audio",
            "physics",
            "folder",
            "group",
            "empty"
        ]
    );
    let kinds = Kinds::new();
    for (at, (name, kind)) in ONE_OF_EACH.iter().enumerate() {
        assert_eq!(Kind::ALL[at], *kind, "{name}");
        assert_eq!(entity_kind([*name], &kinds), *kind, "{name} alone");
        // With every later kind beside it, in either order, the earlier wins.
        let rest: Vec<&str> = ONE_OF_EACH[at..].iter().map(|(n, _)| *n).collect();
        assert_eq!(entity_kind(rest.iter().copied(), &kinds), *kind, "{rest:?}");
        assert_eq!(entity_kind(rest.iter().rev().copied(), &kinds), *kind);
        // `Kind` orders as the role order, so a caller may sort by it.
        if at > 0 {
            assert!(Kind::ALL[at - 1] < *kind);
        }
    }
    assert_eq!(entity_kind([], &kinds), Kind::Empty);
    assert_eq!(entity_kind(["transform"], &kinds), Kind::Empty);
    assert_eq!(entity_kind(["Animator", "Wobble"], &kinds), Kind::Empty);
    assert_eq!(entity_kind(["Animator", "Look"], &kinds), Kind::Drawn);
    for kind in Kind::ALL {
        assert_eq!(Kind::from_name(kind.name()), Some(kind));
    }
    assert_eq!(Kind::from_name("Light"), None, "names are lowercase");
    assert_eq!(Kind::from_name("sky"), None);
}

#[test]
fn every_engine_component_has_its_kind() {
    let mut names = ComponentNames::default();
    engine_components(&mut names);
    let want = |name: &str| match name {
        "Look" | "Mesh" => Some(Kind::Drawn),
        "Light" => Some(Kind::Light),
        "Environment" => Some(Kind::Environment),
        "Camera" | "CameraFollow" | "CameraShake" | "CameraLayer" => Some(Kind::Camera),
        "RigidBody" | "Collider" | "Colliders" | "CollisionLayers" => Some(Kind::Physics),
        "CharacterController" => Some(Kind::Character),
        "AudioSource" | "AudioListener" => Some(Kind::Audio),
        "UiScreen" => Some(Kind::Interface),
        "Folder" => Some(Kind::Folder),
        "Group" => Some(Kind::Group),
        // The animator and its root motion move what another component draws: they say nothing
        // by themselves; the render layers say which cameras draw it. An area is a box in the air,
        // what follows a path is a character, and what a joint holds is a body.
        "Animator" | "RootMotion" | "RenderLayers" | "NavArea" | "PathFollower" | "Joint" => None,
        other => panic!("a new engine component `{other}`: give it its kind here and in kind.rs"),
    };
    for name in names.0 {
        assert_eq!(kind_by_name(name), want(name), "{name}");
        assert_eq!(Kinds::new().of(name), want(name), "{name}");
    }
    assert_eq!(kind_by_name("transform"), None);
}

#[test]
fn kind_falls_back_to_name_rules() {
    let kinds = Kinds::new();
    for (name, kind) in [
        ("DirectionalLight", Some(Kind::Light)),
        ("SunDisc", Some(Kind::Light)),
        ("SpotCone", Some(Kind::Light)),
        ("AreaLight", Some(Kind::Light)),
        ("ParticleEmitter", Some(Kind::Effect)),
        ("Sprite", Some(Kind::Drawn)),
        ("TileMap", Some(Kind::Drawn)),
        ("Tilemap", Some(Kind::Drawn)),
        ("CameraRig", Some(Kind::Camera)),
        ("CharacterStats", Some(Kind::Character)),
        ("SoftBody", Some(Kind::Physics)),
        ("TriggerCollider", Some(Kind::Physics)),
        ("CollisionFilter", Some(Kind::Physics)),
        ("SoundCue", Some(Kind::Audio)),
        ("UiPanel", Some(Kind::Interface)),
        ("ScriptRunner", Some(Kind::Script)),
        ("AnimCurve", None),
        ("Wobble", None),
        ("light", None),
    ] {
        assert_eq!(kind_by_name(name), kind, "{name}");
        assert_eq!(kinds.of(name), kind, "{name}");
    }
    // The order of the rules decides a name that two of them match, as the Studio's icons do.
    assert_eq!(kind_by_name("SpriteLight"), Some(Kind::Light));
    assert_eq!(kind_by_name("CharacterBody"), Some(Kind::Character));
    assert_eq!(kind_by_name("UiScript"), Some(Kind::Interface));
    assert_eq!(kind_by_name("ParticleSprite"), Some(Kind::Effect));
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Glow {
    strength: f64,
}
reflect!(Glow {
    strength: f64[default(1.0)]
});

#[derive(Clone, Debug, Default, PartialEq)]
struct BodyPaint {
    shade: f64,
}
reflect!(BodyPaint {
    shade: f64[default(0.5)]
});

#[test]
fn kind_of_a_package_component_is_its_declared_kind() {
    let mut registry = Registry::new();
    registry.register_kind::<Glow>(Kind::Light).unwrap();
    registry.register_kind::<BodyPaint>(Kind::Drawn).unwrap();
    registry.register::<Folder>().unwrap();
    let kinds = registry.kinds();
    assert_eq!(kinds.of("Glow"), Some(Kind::Light));
    assert_eq!(
        Kinds::new().of("Glow"),
        None,
        "undeclared, no rule names it"
    );
    // The declared kind wins over the name rules ("Body" would be physics).
    assert_eq!(kinds.of("BodyPaint"), Some(Kind::Drawn));
    assert_eq!(Kinds::new().of("BodyPaint"), Some(Kind::Physics));
    assert_eq!(entity_kind(["BodyPaint", "Glow"], kinds), Kind::Light);
    assert_eq!(entity_kind(["BodyPaint", "RigidBody"], kinds), Kind::Drawn);
    assert_eq!(
        entity_kind(["Folder"], kinds),
        Kind::Folder,
        "engine kinds stay"
    );
    // A name taken twice is refused and declares nothing.
    let again = registry.register_kind::<Glow>(Kind::Audio);
    let text = again.err().map(|e: AtlasError| e.to_string()).unwrap();
    assert!(text.contains("ATL-SCENE-0016"), "{text}");
    assert_eq!(registry.kinds().of("Glow"), Some(Kind::Light));
    let mut declared = Kinds::new();
    declared
        .declare("Glow", Kind::Effect)
        .declare("Glow", Kind::Audio);
    assert_eq!(
        declared.of("Glow"),
        Some(Kind::Audio),
        "the last declaration"
    );
}

const PLACED: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_plain\", name: \"Plain\", Folder: {} },
    { id: \"ent_lights\", name: \"Lighting\", Folder: { place: [\"light\", \"environment\"] } },
    { id: \"ent_rig01\", name: \"Rig\", Group: {} }
  ],
  relations: [
    { from: \"ent_rig01\", kind: \"parent\", to: \"ent_lights\" }
  ]
}
";

fn registry() -> Registry {
    let mut r = Registry::new();
    r.register::<Folder>().unwrap();
    r.register::<Group>().unwrap();
    r
}

/// Spawns the scene `text` through [`registry`]; the names are dropped first (they are data the
/// registry does not spawn).
fn spawn_text(world: &mut World, text: &str) -> atlas_core::Result<Vec<Entity>> {
    let document = parse("scenes/main.atl", text, &Limits::default())?;
    let mut value = document.value;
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
    let prefab = Prefab::from_value("scenes/main.atl", &value)?;
    let flat = flatten(&prefab, &PrefabLibrary::new(), &FlattenLimits::default())?;
    spawn_flat_registered(world, &flat, &registry())
}

#[test]
fn folder_place_round_trips_and_is_omitted_when_empty() {
    let limits = Limits::default();
    let document = parse("scenes/main.atl", PLACED, &limits).unwrap();
    let again = parse("scenes/main.atl", &to_text(&document).unwrap(), &limits).unwrap();
    assert_eq!(again, document, "the canonical text reads back the same");
    let mut world = World::new();
    let spawned = spawn_text(&mut world, PLACED).unwrap();
    let [plain, lights, _rig] = spawned[..] else {
        panic!("{spawned:?}")
    };
    let lighting = world.get::<Folder>(lights).unwrap().clone();
    assert_eq!(lighting.place, [Kind::Light, Kind::Environment]);
    assert_eq!(world.get::<Folder>(plain), Some(&Folder::default()));
    // What the component writes is what the text holds: `place` only when it lists a kind.
    let row = |at: usize| {
        let Some(Value::List(rows)) = document.value.field("entities") else {
            panic!("{:?}", document.value)
        };
        rows[at].field("Folder").unwrap().clone()
    };
    assert_eq!(Folder::default().to_value(), Value::Struct(Vec::new()));
    assert_eq!(Folder::default().to_value(), row(0));
    assert_eq!(lighting.to_value(), row(1));
    let mut back = Folder::default();
    back.apply(&lighting.to_value()).unwrap();
    assert_eq!(back, lighting);
    // A Folder loaded from `{}` takes the empty default; the field reads as a list of words.
    assert_eq!(
        lighting.field("place").map(Reflect::to_value),
        Some(Value::List(vec![
            Value::Str("light".into()),
            Value::Str("environment".into())
        ]))
    );
    // A word that is no kind is refused, naming the entity and the field; nothing changes.
    let bad = PLACED.replace("\"environment\"", "\"sky\"");
    let text = spawn_text(&mut World::new(), &bad).unwrap_err().to_string();
    assert!(
        text.contains("ATL-SCENE-0014") && text.contains("ent_lights") && text.contains("place"),
        "{text}"
    );
    let mut folder = lighting.clone();
    let words = |w: &[&str]| {
        let list = w.iter().map(|s| Value::Str((*s).into())).collect();
        Value::Struct(vec![("place".into(), Value::List(list))])
    };
    assert!(folder.apply(&words(&["light", "sky"])).is_err());
    assert_eq!(folder, lighting, "a refused write changes nothing");
    folder.apply(&words(&[])).unwrap();
    assert_eq!(
        folder,
        Folder::default(),
        "an empty place is a plain folder"
    );
}

#[test]
fn section_for_finds_the_first_root_folder_with_the_kind() {
    let mut world = World::new();
    let folder = |world: &mut World, place: &[Kind], parent: Option<Entity>| {
        let e = world
            .spawn((Folder {
                place: place.to_vec(),
            },))
            .unwrap();
        if let Some(p) = parent {
            world.insert(e, Parent(p));
        }
        e
    };
    let plain = folder(&mut world, &[], None);
    let first = folder(&mut world, &[Kind::Light], None);
    let second = folder(&mut world, &[Kind::Camera, Kind::Light], None);
    let nested = folder(&mut world, &[Kind::Audio], Some(first));
    assert_eq!(section_for(&mut world, Kind::Light).unwrap(), Some(first));
    assert_eq!(section_for(&mut world, Kind::Camera).unwrap(), Some(second));
    assert_eq!(
        section_for(&mut world, Kind::Audio).unwrap(),
        None,
        "a folder under another is not a section"
    );
    assert!(world.set_enabled::<Parent>(nested, false));
    assert_eq!(
        section_for(&mut world, Kind::Audio).unwrap(),
        Some(nested),
        "its parent is off: a root"
    );
    assert_eq!(section_for(&mut world, Kind::Drawn).unwrap(), None);
    // A Folder whose parent is gone is a root, as the hierarchy places it.
    let gone = world.spawn((Group::default(),)).unwrap();
    let orphan = folder(&mut world, &[Kind::Effect], Some(gone));
    assert!(world.despawn(gone));
    assert_eq!(section_for(&mut world, Kind::Effect).unwrap(), Some(orphan));
    // The first in tree order, whatever order the folders were written in.
    world.get_mut::<Folder>(plain).unwrap().place = vec![Kind::Light];
    assert_eq!(section_for(&mut world, Kind::Light).unwrap(), Some(plain));
}

#[cfg(feature = "sim")]
mod threads {
    use atlas_math::{Seed, Transform, Vec3};
    use atlas_reflect::TypeRegistry;
    use atlas_replay::{check_hash_registry, hash_world};
    use atlas_sim::{SimConfig, Simulation, System};

    use super::{spawn_text, PLACED};
    use crate::{
        add_propagation, section_for, set_group_pivot, Folder, Group, Kind, LocalTransform,
    };

    /// The placed scene, its group turning a step every tick while a system finds the section of
    /// lights; the hash of the world after 12 ticks.
    fn run(threads: usize) -> u64 {
        let mut sim = Simulation::new(SimConfig {
            seed: Seed::new(7),
            rate_hz: 60,
            threads,
        })
        .unwrap();
        let spawned = spawn_text(&mut sim.world, PLACED).unwrap();
        let (lights, rig) = (spawned[1], spawned[2]);
        sim.add(System::new("place.find", move |ctx| {
            let found = section_for(ctx.world, Kind::Light)?;
            if found != Some(lights) {
                return Err(atlas_core::AtlasError::Internal(format!("{found:?}")));
            }
            #[expect(clippy::cast_precision_loss, reason = "few ticks")]
            let x = ctx.tick as f64 * 0.5;
            let pivot = Transform {
                translation: Vec3::new(x, 0.0, 0.0),
                ..Transform::default()
            };
            set_group_pivot(ctx.world, rig, pivot)
        }));
        add_propagation(&mut sim).unwrap();
        for _ in 0..12 {
            sim.step().unwrap();
        }
        let place = &sim.world.get::<Folder>(lights).unwrap().place;
        assert_eq!(place, &[Kind::Light, Kind::Environment]);
        let mut types = TypeRegistry::new();
        types.register_component::<LocalTransform>().unwrap();
        types.register_component::<Folder>().unwrap();
        types.register_component::<Group>().unwrap();
        check_hash_registry(&types).unwrap();
        hash_world(&sim.world, &types)
    }

    #[test]
    fn place_scene_hash_is_the_same_at_1_2_4_8_threads() {
        let one = run(1);
        for threads in [2, 4, 8] {
            assert_eq!(run(threads), one, "{threads} threads");
        }
        // The place is part of the hash: another place gives another hash.
        let mut sim = Simulation::new(SimConfig {
            seed: Seed::new(7),
            rate_hz: 60,
            threads: 1,
        })
        .unwrap();
        let other = PLACED.replace("\"light\", \"environment\"", "\"light\"");
        spawn_text(&mut sim.world, &other).unwrap();
        let mut types = TypeRegistry::new();
        types.register_component::<Folder>().unwrap();
        let mut first = Simulation::new(SimConfig {
            seed: Seed::new(7),
            rate_hz: 60,
            threads: 1,
        })
        .unwrap();
        spawn_text(&mut first.world, PLACED).unwrap();
        assert_ne!(
            hash_world(&sim.world, &types),
            hash_world(&first.world, &types)
        );
    }
}
