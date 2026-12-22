//! The section of a chosen save: the same things give the same bytes and read back equal, and
//! bytes that are not the section are refused without a panic.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_reflect::Value;

use crate::{Chosen, ChosenEntity, CHOSEN_STATE_VERSION};

fn sample() -> Chosen {
    let place = Value::Struct(vec![
        ("x".to_owned(), Value::Float(1.5)),
        ("y".to_owned(), Value::Float(-2.0)),
    ]);
    let first = ChosenEntity {
        keep: [
            ("Place".to_owned(), place),
            ("Health.now".to_owned(), Value::Float(80.0)),
        ]
        .into(),
        disabled: ["Place".to_owned()].into(),
    };
    Chosen {
        kind: "checkpoint".to_owned(),
        scene: "scenes/main.atl".to_owned(),
        entities: [
            ("ent_second".to_owned(), ChosenEntity::default()),
            ("ent_first".to_owned(), first),
        ]
        .into(),
        values: [
            ("bag.coins".to_owned(), Value::Float(12.0)),
            ("bag.red_key".to_owned(), Value::Bool(true)),
        ]
        .into(),
    }
}

fn code(value: &Value) -> String {
    let bytes = atlas_wire::encode(value).unwrap();
    let error = Chosen::decode("slot", &bytes).unwrap_err();
    assert!(error.to_string().contains("slot"), "{error}");
    error.code().to_string()
}

#[test]
fn a_chosen_section_reads_back_equal() {
    let chosen = sample();
    let bytes = chosen.encode().unwrap();
    assert_eq!(Chosen::decode("slot", &bytes).unwrap(), chosen);
    assert_eq!(sample().encode().unwrap(), bytes, "the same bytes twice");
    let empty = Chosen::default();
    let bytes = empty.encode().unwrap();
    assert_eq!(Chosen::decode("slot", &bytes).unwrap(), empty);
}

/// The sample as a value with the top field `name` replaced (removed with `None`).
fn with(name: &str, value: Option<Value>) -> Value {
    let bytes = sample().encode().unwrap();
    let Value::Struct(fields) = atlas_wire::decode(&bytes).unwrap() else {
        panic!("a section is a struct")
    };
    let mut fields: Vec<_> = fields.into_iter().filter(|(n, _)| n != name).collect();
    fields.extend(value.map(|v| (name.to_owned(), v)));
    Value::Struct(fields)
}

#[test]
fn a_section_that_breaks_its_shape_is_refused() {
    let id = |id: &str| ("id".to_owned(), Value::Str(id.to_owned()));
    let keep = || ("keep".to_owned(), Value::Struct(Vec::new()));
    let entity = |name: &str| Value::Struct(vec![id(name), keep()]);
    let marked = |disabled| {
        let disabled = ("disabled".to_owned(), disabled);
        Value::List(vec![Value::Struct(vec![id("ent_a"), keep(), disabled])])
    };
    let value = |value| Some(Value::Struct(vec![("a".to_owned(), value)]));
    for (name, value) in [
        ("version", None),
        ("version", Some(Value::Str("1".to_owned()))),
        ("kind", None),
        ("kind", Some(Value::UInt(1))),
        ("scene", None),
        ("entities", None),
        ("entities", Some(Value::Struct(Vec::new()))),
        ("entities", Some(Value::List(vec![Value::UInt(1)]))),
        (
            "entities",
            Some(Value::List(vec![Value::Struct(vec![keep()])])),
        ),
        (
            "entities",
            Some(Value::List(vec![Value::Struct(vec![id("ent_a")])])),
        ),
        (
            "entities",
            Some(Value::List(vec![entity("ent_a"), entity("ent_a")])),
        ),
        ("entities", Some(marked(Value::Bool(true)))),
        ("entities", Some(marked(Value::List(vec![Value::UInt(1)])))),
        ("values", None),
        ("values", value(Value::Float(f64::NAN))),
        ("values", value(Value::Float(f64::INFINITY))),
        ("values", value(Value::Str("12".to_owned()))),
    ] {
        let section = with(name, value.clone());
        assert_eq!(code(&section), "ATL-SAVE-0010", "{name}: {value:?}");
    }
}

#[test]
fn another_version_is_refused_as_one() {
    for version in [0, u64::from(CHOSEN_STATE_VERSION) + 1, u64::MAX] {
        let section = with("version", Some(Value::UInt(version)));
        assert_eq!(code(&section), "ATL-SAVE-0004", "{version}");
    }
}

/// Every cut of the section, and every byte of it changed to a few others: read or refused, never
/// a panic, and what reads is written back as what it is.
#[test]
fn a_damaged_section_never_panics() {
    let bytes = sample().encode().unwrap();
    for end in 0..bytes.len() {
        assert!(Chosen::decode("slot", &bytes[..end]).is_err(), "cut at {end}");
    }
    for at in 0..bytes.len() {
        for change in [1, 2, 4, 8, 0x40, 0x80, 0xff] {
            let mut damaged = bytes.clone();
            damaged[at] ^= change;
            if let Ok(read) = Chosen::decode("slot", &damaged) {
                let again = read.encode().unwrap();
                // The bytes, since a damaged number may be one that is not equal to itself.
                let read = Chosen::decode("slot", &again).unwrap();
                assert_eq!(read.encode().unwrap(), again);
            }
        }
    }
    // A length far above what the bytes hold asks for no memory.
    for tag in 0..=u8::MAX {
        let huge = [tag, 0xff, 0xff, 0xff, 0xff, 0x7f, 0, 0];
        assert!(Chosen::decode("slot", &huge).is_err(), "{tag}");
    }
}
