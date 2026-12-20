//! Old save fixtures still load (docs/design/foundations/format-upgrades.md): every released
//! version of the save container under `tests/fixtures/formats/save/` reads, with its world.

use atlas_reflect::{reflect, TypeRegistry};
use atlas_save::{restore_world, SaveFile, DEFAULT_MAX_SIZE, SAVE_VERSION};

/// The component of the fixture's world.
#[derive(Clone, Debug, Default, PartialEq)]
struct Health {
    value: f64,
    name: String,
}
reflect!(Health: Persisted {
    value: f64,
    name: String
});

const V1: &[u8] = include_bytes!("fixtures/formats/save/v1/slot.atlsave");

#[test]
fn old_save_fixtures_load() {
    let file = SaveFile::decode("slot.atlsave", V1, DEFAULT_MAX_SIZE).unwrap();
    assert_eq!(file.version, 1);
    assert!(SAVE_VERSION >= file.version);
    assert_eq!((file.game.as_str(), file.slot.as_str()), ("demo", "slot1"));
    assert_eq!((file.time, file.tick), (1_700_000_000, 42));
    assert_eq!(file.section("game"), Some(&b"level 3"[..]));
    let mut types = TypeRegistry::new();
    types.register_component::<Health>().unwrap();
    let world = restore_world("slot.atlsave", file.section("world").unwrap(), &types, &[])
        .unwrap()
        .world;
    assert_eq!(world.len(), 2);
    let healths: Vec<Health> = world
        .iter_entities()
        .filter_map(|e| world.get::<Health>(e).cloned())
        .collect();
    assert_eq!(healths.len(), 2);
    assert!(healths
        .iter()
        .any(|h| h.name == "hero" && (h.value - 7.5).abs() < 1e-12));
}
