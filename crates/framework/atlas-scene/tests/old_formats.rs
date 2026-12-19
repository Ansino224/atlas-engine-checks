//! Old files keep loading (docs/design/foundations/format-upgrades.md): every fixture of the
//! format under `tests/fixtures/formats/<format>/v<N>/` is read and a few values are checked.

#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "a test unwraps what its own fixtures must give and compares numbers read from text"
)]

use atlas_ecs::World;
use atlas_scene::{
    cook_scene, flatten, propagate, spawn_flat_registered, CharacterController, CookedScene, Flat,
    FlattenLimits, LocalTransform, Parent, Prefab, PrefabLibrary, Registry, WorldMatrix,
    COOKED_SCENE_VERSION, PREFAB_VERSION,
};

fn fixture(format: &str, version: u32, file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(format)
        .join(format!("v{version}"))
        .join(file);
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn old_prefab_fixtures_load() {
    let prefab = Prefab::from_text("house.atl", &fixture("prefab", 1, "house.atl")).unwrap();
    assert_eq!(prefab.entities.len(), 8);
    assert_eq!(prefab.relations.len(), 7);
    assert_eq!(prefab.entities[0].id.as_str(), "ent_house");
}

#[test]
fn an_old_scene_without_the_new_character_fields_loads_with_defaults() {
    let prefab =
        Prefab::from_text("character.atl", &fixture("prefab", 1, "character.atl")).unwrap();
    let flat = flatten(&prefab, &PrefabLibrary::new(), &FlattenLimits::default()).unwrap();
    let mut registry = Registry::new();
    registry.register::<CharacterController>().unwrap();
    let mut world = World::new();
    let spawned = spawn_flat_registered(&mut world, &flat, &registry).unwrap();
    let character = world.get::<CharacterController>(spawned[0]).unwrap();
    let defaults = CharacterController::default();
    assert_eq!(
        (
            character.mass,
            character.push_strength,
            character.depenetration_speed
        ),
        (70.0, 100.0, 5.0),
        "the controller's defaults"
    );
    assert_eq!(
        (
            character.mass,
            character.push_strength,
            character.depenetration_speed
        ),
        (
            defaults.mass,
            defaults.push_strength,
            defaults.depenetration_speed
        )
    );
    assert_eq!(character.speed, 2.0, "the fields it gives are kept");
}

#[test]
fn prefab_newer_version_is_refused() {
    let text = fixture("prefab", 1, "house.atl");
    let (_, rest) = text.split_once('\n').unwrap();
    let newer = format!("//! atlas prefab {}\n{rest}", PREFAB_VERSION + 1);
    let error = Prefab::from_text("house.atl", &newer).err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-FORMAT-0007");
}

/// The key of the cooked fixture.
const COOKED_KEY: [u8; 32] = [6; 32];

fn cooked_fixture() -> Vec<u8> {
    let path = "tests/fixtures/formats/cooked_scene/v1/house.cooked";
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
}

/// The scene the cooked fixture was made from.
fn house() -> Flat {
    let prefab = Prefab::from_text("house.atl", &fixture("prefab", 1, "house.atl")).unwrap();
    flatten(&prefab, &PrefabLibrary::new(), &FlattenLimits::default()).unwrap()
}

/// The fixture was cooked in `f64`: a build of the other precision computes its own matrices.
#[test]
fn old_cooked_scene_fixtures_load() {
    let bytes = cooked_fixture();
    let scene = CookedScene::open("house.cooked", &bytes, &COOKED_KEY).unwrap();
    let mut cooked = World::new();
    let entities = scene.spawn(&mut cooked, &Registry::new()).unwrap();
    propagate(&mut cooked).unwrap();
    let mut text = World::new();
    let mut flat = house();
    for entity in &mut flat.entities {
        entity.fields.retain(|(name, _)| name == "transform");
    }
    spawn_flat_registered(&mut text, &flat, &Registry::new()).unwrap();
    propagate(&mut text).unwrap();
    assert_eq!(entities.len(), 8);
    for entity in entities {
        assert_eq!(
            cooked.get::<LocalTransform>(entity),
            text.get::<LocalTransform>(entity)
        );
        assert_eq!(
            cooked.get::<WorldMatrix>(entity),
            text.get::<WorldMatrix>(entity)
        );
        assert_eq!(cooked.get::<Parent>(entity), text.get::<Parent>(entity));
    }
}

/// The layout did not drift without a version change.
#[test]
fn the_v1_cook_still_writes_the_fixture() {
    if COOKED_SCENE_VERSION != 1 || size_of::<atlas_math::Real>() != 8 {
        return;
    }
    assert_eq!(
        cook_scene(&house(), &[], &COOKED_KEY).unwrap(),
        cooked_fixture()
    );
}
