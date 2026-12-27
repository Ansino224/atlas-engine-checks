//! The kind check of `ComponentTypes`: each declared type accepts the values that fit it.

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_reflect::{FieldSchema, Value};

use crate::{ComponentTypes, ScriptComponent};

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

/// The component of a script with one whole number `lives` and one text `tag`.
fn script() -> ScriptComponent {
    let fields = vec![
        FieldSchema::new("lives", "i64"),
        FieldSchema::new("tag", "String"),
    ];
    let known = fields.clone();
    let refuse = move |stored: &[(String, Value)]| {
        let bad = |(name, value): &(String, Value)| match known.iter().find(|f| f.name == *name) {
            None => Some((name.clone(), "no field".to_owned())),
            Some(field) if !field.takes(value) => Some((name.clone(), "no fit".to_owned())),
            Some(_) => None,
        };
        stored.iter().filter_map(bad).collect()
    };
    ScriptComponent::new("scripts/Mover.lua", fields, Arc::new(refuse))
}

fn with_script() -> ComponentTypes {
    let mut types = ComponentTypes::default();
    types.register::<Mixed>();
    types.set_scripts(BTreeMap::from([("Mover".to_owned(), script())]));
    types
}

#[test]
fn one_field_of_a_script_takes_what_the_script_takes() {
    let types = with_script();
    let check = |path: &[&str], value: Value| types.check(path, &value);
    assert_eq!(check(&["Mover", "lives"], Value::Int(3)), Ok(()));
    assert_eq!(check(&["Mover", "tag"], Value::Str("x".into())), Ok(()));
    let wrong = check(&["Mover", "lives"], Value::Str("x".into())).unwrap_err();
    assert_eq!(wrong, "`Mover.lives`: no fit");
    let unknown = check(&["Mover", "speed"], Value::Int(3)).unwrap_err();
    assert_eq!(unknown, "`Mover.speed`: no field");
    assert!(check(&["Mover", "tag", "deeper"], Value::Int(3)).is_err());
}

/// A file may hold values that no field takes any more: a copy of the whole keeps them.
#[test]
fn a_whole_script_component_keeps_the_values_no_field_takes() {
    let types = with_script();
    let old = Value::Struct(vec![("gone".into(), Value::Int(1))]);
    assert_eq!(types.check(&["Mover"], &old), Ok(()));
    let number = types.check(&["Mover"], &Value::Int(1)).unwrap_err();
    assert_eq!(number, "Mover is a script, which takes a struct of values");
}

#[test]
fn scripts_are_known_beside_the_registered_types() {
    let mut types = with_script();
    assert!(types.known("Mover").is_ok());
    assert!(types.known("Mixed").is_ok());
    let unknown = types.known("Nothing").unwrap_err().to_string();
    assert!(unknown.contains("Mixed, Mover"), "{unknown}");
    assert_eq!(types.names().collect::<Vec<_>>(), ["Mixed"]);
    assert_eq!(types.script_names().collect::<Vec<_>>(), ["Mover"]);
    let script = types.script("Mover").expect("known");
    assert_eq!(script.file(), "scripts/Mover.lua");
    assert_eq!(script.fields().len(), 2);
    let shown = format!("{script:?}");
    assert!(shown.contains("scripts/Mover.lua") && shown.contains("lives"));
    assert!(types.has_scripts() && !ComponentTypes::default().has_scripts());
    types.set_scripts(BTreeMap::new());
    assert!(types.known("Mover").is_err(), "the list is replaced whole");
}

/// A script that no longer loads says why and keeps the fields it had; one that never loaded has
/// none, and nothing offers it.
#[test]
fn a_script_that_does_not_load_keeps_its_last_fields() {
    let error = || atlas_core::err!(crate::errors::NOT_OPEN).to_diagnostic();
    let failed = || ScriptComponent::failed("scripts/Mover.lua", error());
    let mut types = ComponentTypes::default();
    types.set_scripts(BTreeMap::from([("Mover".to_owned(), failed())]));
    assert_eq!(types.script_names().count(), 0);
    assert!(types.script("Mover").is_some_and(|s| s.error().is_some()));
    types.set_scripts(BTreeMap::from([("Mover".to_owned(), script())]));
    types.set_scripts(BTreeMap::from([("Mover".to_owned(), failed())]));
    let kept = types.script("Mover").expect("known");
    assert_eq!((kept.fields().len(), kept.error()), (2, Some(&error())));
    assert_eq!(types.script_names().collect::<Vec<_>>(), ["Mover"]);
    let speed = [("speed".to_owned(), Value::Int(1))];
    assert_eq!(kept.refused(&speed).len(), 1, "and what they take");
}
