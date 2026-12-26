//! The kind check of `ComponentTypes`: each declared type accepts the values that fit it.

use atlas_reflect::Value;

use crate::ComponentTypes;

#[derive(Default)]
struct Mixed {
    real: f32,
    signed: i32,
    unsigned: u8,
    flag: bool,
    label: String,
    other: Vec<u8>,
}

atlas_reflect::reflect!(Mixed {
    real: f32,
    signed: i32,
    unsigned: u8,
    flag: bool,
    label: String,
    other: Vec<u8>
});

fn fits(field: &str, value: &Value) -> bool {
    let mut types = ComponentTypes::default();
    types.register::<Mixed>();
    types.check(&["Mixed", field], value).is_ok()
}

#[test]
fn each_declared_type_accepts_what_fits_and_refuses_what_does_not() {
    let text = Value::Str("x".into());
    let all = [
        Value::Float(1.5),
        Value::Int(-3),
        Value::UInt(3),
        Value::Bool(true),
        text.clone(),
        Value::List(vec![]),
    ];
    // (field, indexes into `all` that fit)
    let table: [(&str, &[usize]); 6] = [
        ("real", &[0, 1, 2]),
        ("signed", &[1, 2]),
        ("unsigned", &[2]),
        ("flag", &[3]),
        ("label", &[4]),
        ("other", &[0, 1, 2, 3, 4, 5]),
    ];
    for (field, good) in table {
        for (at, value) in all.iter().enumerate() {
            assert_eq!(
                fits(field, value),
                good.contains(&at),
                "{field} with {value:?}"
            );
        }
    }
    assert!(
        fits("unsigned", &Value::Int(7)),
        "a non-negative integer fits an unsigned field"
    );
    assert!(!fits("unsigned", &Value::Int(-1)));
}

#[test]
fn a_whole_component_is_checked_field_by_field() {
    let mut types = ComponentTypes::default();
    types.register::<Mixed>();
    let good = Value::Struct(vec![("flag".into(), Value::Bool(false))]);
    assert!(types.check(&["Mixed"], &good).is_ok());
    let wrong = Value::Struct(vec![("flag".into(), Value::Int(1))]);
    assert!(types.check(&["Mixed"], &wrong).is_err());
    let unknown = Value::Struct(vec![("nope".into(), Value::Int(1))]);
    assert!(types.check(&["Mixed"], &unknown).is_err());
    assert!(
        types.check(&["Mixed"], &Value::Int(1)).is_err(),
        "a component is a struct"
    );
    assert!(
        types.check(&["Elsewhere", "x"], &Value::Int(1)).is_ok(),
        "unknown names are accepted"
    );
    assert!(types
        .check(&["Mixed", "other", "deeper"], &Value::Int(1))
        .is_ok());
    assert!(types
        .check(&["Mixed", "missing", "deeper"], &Value::Int(1))
        .is_err());
}

#[derive(Default)]
struct Other {
    x: f64,
}
atlas_reflect::reflect!(Other { x: f64 });

#[test]
fn the_registered_types_are_listed_by_name_with_their_fields() {
    let mut types = ComponentTypes::default();
    assert_eq!(types.names().count(), 0);
    types.register::<Other>().register::<Mixed>();
    assert_eq!(types.names().collect::<Vec<_>>(), vec!["Mixed", "Other"]);
    let info = types.info("Other").expect("registered");
    assert_eq!(info.fields.len(), 1);
    assert_eq!(info.fields[0].type_name, "f64");
    assert!(types.info("Missing").is_none());
}
