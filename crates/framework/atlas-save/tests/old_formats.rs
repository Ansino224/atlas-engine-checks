//! Old save fixtures still load (docs/design/foundations/format-upgrades.md): every released
//! version of the save container under `tests/fixtures/formats/save/` reads, with its world.

use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_save::{restore_world, Chosen, SaveFile, DEFAULT_MAX_SIZE, SAVE_VERSION};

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
/// The section of a chosen save, written by hand from the wire format.
const CHOSEN_V1: &[u8] = include_bytes!("fixtures/formats/chosen_state/v1/chosen.state");

#[test]
fn old_chosen_state_fixtures_load() {
    let chosen = Chosen::decode("slot", CHOSEN_V1).unwrap();
    assert_eq!(chosen.kind, "checkpoint");
    assert_eq!(chosen.scene, "scenes/main.atl");
    let entity = &chosen.entities["ent_first"];
    assert_eq!(entity.keep["Health.now"], Value::Float(80.0));
    let place = entity.keep["LocalTransform"].field("translation").unwrap();
    assert_eq!(place.field("x"), Some(&Value::Float(4.5)));
    assert!(entity.disabled.contains("LocalTransform"));
    assert_eq!(chosen.values["bag.coins"], Value::Float(12.0));
    assert_eq!(chosen.values["bag.red_key"], Value::Bool(true));
    // This build still writes these bytes.
    assert_eq!(chosen.encode().unwrap(), CHOSEN_V1);
}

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
    // Written before the periods were in a save (EO-2): the default ones.
    assert_eq!(world.lod_periods(), [1, 4, 16, 64, 0]);
    let healths: Vec<Health> = world
        .iter_entities()
        .filter_map(|e| world.get::<Health>(e).cloned())
        .collect();
    assert_eq!(healths.len(), 2);
    assert!(healths
        .iter()
        .any(|h| h.name == "hero" && (h.value - 7.5).abs() < 1e-12));
}
