//! The `resource_state` section of a save: the fixture of every version reads, the text is
//! written as the fixture, a section that is not one is a coded error, and which types are of an
//! engine crate.

use atlas_reflect::Value;

use super::{of_the_engine, resource_state_of, resource_state_text, Declared};

const V1: &str = include_str!("../tests/fixtures/formats/resource_state/v1/resources.atl");

fn resources() -> Vec<(String, Value)> {
    let field = |name: &str, value| (name.to_owned(), value);
    vec![
        (
            "Tally".to_owned(),
            Value::Struct(vec![
                field("count", Value::UInt(4)),
                field("total", Value::Float(12.5)),
            ]),
        ),
        (
            "Board".to_owned(),
            Value::Struct(vec![
                field(
                    "rows",
                    Value::List(vec![Value::UInt(1), Value::UInt(2), Value::UInt(3)]),
                ),
                field("title", Value::Str("first".to_owned())),
                field("open", Value::Bool(true)),
            ]),
        ),
    ]
}

#[test]
fn old_resource_state_fixtures_load() {
    assert_eq!(
        resource_state_of("slot", V1.as_bytes()).unwrap(),
        resources()
    );
    assert_eq!(
        resource_state_text(&resources()).unwrap(),
        V1,
        "as it is written"
    );
    let text = resource_state_text(&[]).unwrap();
    assert!(resource_state_of("slot", text.as_bytes())
        .unwrap()
        .is_empty());
}

#[test]
fn what_is_not_a_resource_state_is_refused() {
    let refused = [
        "not a document".to_owned(),
        V1.replace("resource_state 1", "anim_state 1"),
        V1.replace("resource_state 1", "resource_state 2"),
        V1.replace("name: \"Board\"", "name: \"Tally\""),
        V1.replace("name: \"Board\",", "name: 3,"),
        V1.replace("name: \"Board\",", ""),
        V1.replace("  resources: [", "  resources: 3,\n  old: ["),
    ];
    for text in &refused {
        assert_ne!(text, V1);
        let error = resource_state_of("slot", text.as_bytes()).unwrap_err();
        assert!(error.code().to_string().starts_with("ATL-"), "{text}");
    }
}

#[test]
fn the_types_of_the_engine_need_no_declaration() {
    for name in [
        "atlas_runtime::GameState",
        "core::option::Option<atlas_runtime::host::ActiveStack>",
        "alloc::vec::Vec<atlas_ecs::Entity>",
        "std::collections::BTreeMap<u32, atlas_math::Vec3>",
        "u32",
    ] {
        assert!(of_the_engine(name), "{name}");
    }
    for name in [
        "rp1_0::crowd::Map",
        "atlas_pkg_cards::Deck",
        "core::option::Option<my_game::Score>",
        "alloc::vec::Vec<(atlas_ecs::Entity, game::Hit)>",
        "integration::undeclared::Hidden",
    ] {
        assert!(!of_the_engine(name), "{name}");
    }
}

#[test]
fn a_type_is_declared_once() {
    #[derive(Default)]
    struct Score {
        points: u32,
    }
    atlas_reflect::reflect!(Score { points: u32 });
    let mut declared = Declared::default();
    declared.keep::<Score>().unwrap();
    assert!(declared.keep::<Score>().is_err());
    assert!(declared.fresh::<Score>("again").is_err());
    declared.fresh::<u64>("counted again").unwrap();
    assert!(declared.fresh::<u64>("twice").is_err());
    assert!(declared.has(std::any::type_name::<Score>()));
    assert!(declared.has("u64"));
    assert!(!declared.has("u32"));
    let _ = Score::default().points;
}
