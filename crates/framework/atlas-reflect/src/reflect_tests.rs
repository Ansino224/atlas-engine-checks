//! Tests of `reflect`.

use atlas_core::AtlasError;

use super::{Describe, Reflect};
use crate::Value;

#[derive(Debug, Default, PartialEq)]
struct Inner {
    x: f64,
    label: String,
}
reflect!(Inner {
    x: f64,
    label: String
});

#[derive(Debug, Default, PartialEq)]
struct Tower {
    height: f64,
    floors: u8,
    activa: bool,
    inner: Inner,
    tags: Vec<u32>,
    dueno: Option<String>,
}
reflect!(Tower {
    height: f64,
    floors: u8,
    activa: bool,
    inner: Inner,
    tags: Vec<u32>,
    dueno: Option<String>
});

#[test]
fn primitives_round_trip_through_values() {
    let mut n = 5_u8;
    assert_eq!(n.to_value(), Value::UInt(5));
    n.apply(&Value::UInt(200)).unwrap();
    assert_eq!(n, 200);
    let mut f = 1.5_f32;
    f.apply(&Value::Float(2.25)).unwrap();
    assert!((f - 2.25).abs() < f32::EPSILON);
    let mut s = String::from("a");
    s.apply(&Value::Str("b".into())).unwrap();
    assert_eq!(s, "b");
}

#[test]
fn integers_are_range_checked_and_floats_accept_integers() {
    let mut n = 1_u8;
    assert!(matches!(
        n.apply(&Value::Int(300)),
        Err(AtlasError::InvalidArgument(_))
    ));
    assert!(matches!(
        n.apply(&Value::Int(-1)),
        Err(AtlasError::InvalidArgument(_))
    ));
    assert_eq!(n, 1, "failed apply leaves the value untouched");
    let mut f = 0.0_f64;
    f.apply(&Value::Int(3)).unwrap();
    assert!((f - 3.0).abs() < f64::EPSILON);
    let mut i = 0_i32;
    assert!(i.apply(&Value::Float(1.0)).is_err());
    assert!(i.apply(&Value::Str("x".into())).is_err());
}

#[test]
fn struct_to_value_keeps_declaration_order() {
    let t = Tower {
        height: 2.0,
        floors: 3,
        ..Tower::default()
    };
    let Value::Struct(fields) = t.to_value() else {
        panic!("not a struct")
    };
    let names: Vec<_> = fields.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        ["height", "floors", "activa", "inner", "tags", "dueno"]
    );
    assert_eq!(fields[0].1, Value::Float(2.0));
}

#[test]
fn apply_updates_only_the_named_fields() {
    let mut t = Tower {
        height: 2.0,
        floors: 3,
        ..Tower::default()
    };
    t.apply(&Value::Struct(vec![("height".into(), Value::Float(9.0))]))
        .unwrap();
    assert!((t.height - 9.0).abs() < f64::EPSILON);
    assert_eq!(t.floors, 3);
}

#[test]
fn apply_rejects_unknown_fields_without_partial_changes() {
    let mut t = Tower::default();
    let bad = Value::Struct(vec![
        ("height".into(), Value::Float(9.0)),
        ("alturaa".into(), Value::Float(1.0)),
    ]);
    assert!(matches!(t.apply(&bad), Err(AtlasError::NotFound(_))));
    assert!(t.height.abs() < f64::EPSILON, "no field changed");
}

#[test]
fn nested_lists_and_options_round_trip() {
    let mut t = Tower::default();
    let v = Value::Struct(vec![
        (
            "tags".into(),
            Value::List(vec![Value::UInt(1), Value::UInt(2)]),
        ),
        ("dueno".into(), Value::Str("ana".into())),
        (
            "inner".into(),
            Value::Struct(vec![("x".into(), Value::Float(4.0))]),
        ),
    ]);
    t.apply(&v).unwrap();
    assert_eq!(t.tags, vec![1, 2]);
    assert_eq!(t.dueno.as_deref(), Some("ana"));
    assert!((t.inner.x - 4.0).abs() < f64::EPSILON);
    t.apply(&Value::Struct(vec![("dueno".into(), Value::Null)]))
        .unwrap();
    assert_eq!(t.dueno, None);
}

#[test]
fn type_info_lists_fields_with_their_type_names() {
    let info = Tower::type_info();
    assert_eq!(info.name, "Tower");
    assert_eq!(info.fields.len(), 6);
    assert_eq!(info.fields[0].name, "height");
    assert_eq!(info.fields[0].type_name, "f64");
    assert_eq!(info.fields[5].type_name, "Option<String>");
}

#[test]
fn field_accessors_reach_children() {
    let mut t = Tower::default();
    t.field_mut("inner")
        .and_then(|i| i.field_mut("x"))
        .unwrap()
        .apply(&Value::Float(7.0))
        .unwrap();
    assert!((t.inner.x - 7.0).abs() < f64::EPSILON);
    t.tags = vec![5, 6];
    assert_eq!(
        t.field("tags")
            .and_then(|v| v.index(1))
            .map(Reflect::to_value),
        Some(Value::UInt(6))
    );
    assert!(t.field("nope").is_none());
}
