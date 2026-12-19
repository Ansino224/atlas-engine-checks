//! Old files keep loading (docs/design/foundations/format-upgrades.md): every fixture of the
//! format under `tests/fixtures/formats/<format>/v<N>/` is read and a few values are checked.

#![allow(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "a test unwraps what its own fixtures must give and compares numbers read from text"
)]

use atlas_ecs::World;
use atlas_scene::{
    flatten, spawn_flat_registered, CharacterController, FlattenLimits, Prefab, PrefabLibrary,
    Registry, PREFAB_VERSION,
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
