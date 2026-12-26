//! Tests of the migration registry.

use atlas_core::{AtlasError, Result};
use atlas_reflect::Value;

use crate::{Document, Migrations};

fn s(name: &str, value: Value) -> (String, Value) {
    (name.to_owned(), value)
}

fn fields(value: &mut Value) -> Result<&mut Vec<(String, Value)>> {
    match value {
        Value::Struct(fields) => Ok(fields),
        _ => Err(AtlasError::InvalidArgument("a struct".into())),
    }
}

/// Version 1 called the field `hp`; version 2 calls it `health`.
fn rename_hp(value: &mut Value) -> Result<()> {
    for (name, _) in fields(value)? {
        if name == "hp" {
            "health".clone_into(name);
        }
    }
    Ok(())
}

/// Version 3 adds `armor` with a default.
fn add_armor(value: &mut Value) -> Result<()> {
    fields(value)?.push(s("armor", Value::UInt(0)));
    Ok(())
}

fn registry() -> Migrations {
    let mut migrations = Migrations::new();
    migrations
        .add("unit", 1, rename_hp)
        .unwrap()
        .add("unit", 2, add_armor)
        .unwrap();
    migrations
}

fn unit(version: u32) -> Document {
    Document::new(
        "unit",
        version,
        Value::Struct(vec![s("hp", Value::UInt(9))]),
    )
}

fn error(result: Result<()>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn a_document_is_carried_through_every_step_up_to_the_target() {
    let mut document = unit(1);
    registry().migrate(&mut document, "u.atl", 3).unwrap();
    assert_eq!(document.header.version, 3);
    assert_eq!(
        document.value,
        Value::Struct(vec![
            s("health", Value::UInt(9)),
            s("armor", Value::UInt(0))
        ])
    );
    let mut halfway = unit(1);
    registry().migrate(&mut halfway, "u.atl", 2).unwrap();
    assert_eq!(halfway.header.version, 2);
    assert_eq!(halfway.value.field("armor"), None, "stops at the target");
}

#[test]
fn a_document_at_the_target_is_left_alone_and_a_newer_one_is_refused() {
    let mut current = unit(3);
    let before = current.clone();
    registry().migrate(&mut current, "u.atl", 3).unwrap();
    assert_eq!(current, before);
    let mut newer = unit(4);
    let message = error(registry().migrate(&mut newer, "u.atl", 3));
    assert!(message.contains("ATL-FORMAT-0007"), "{message}");
}

#[test]
fn a_missing_step_names_the_version_and_changes_nothing() {
    let mut migrations = Migrations::new();
    migrations.add("unit", 1, rename_hp).unwrap();
    // No step from version 2.
    let mut document = unit(1);
    let before = document.clone();
    let message = error(migrations.migrate(&mut document, "u.atl", 3));
    assert!(
        message.contains("ATL-FORMAT-0015")
            && message.contains("version 2")
            && message.contains("`unit`"),
        "{message}"
    );
    assert_eq!(document, before, "all or nothing");
}

#[test]
fn a_step_that_fails_leaves_the_document_as_it_was() {
    let mut migrations = registry();
    migrations
        .add("thing", 1, |_| {
            Err(AtlasError::InvalidArgument("broken step".into()))
        })
        .unwrap();
    let mut document = Document::new("thing", 1, Value::Struct(vec![]));
    let before = document.clone();
    let message = error(migrations.migrate(&mut document, "t.atl", 2));
    assert!(message.contains("broken step"), "{message}");
    assert_eq!(document, before);
}

#[test]
fn registering_a_step_twice_is_an_error_and_types_are_independent() {
    let mut migrations = registry();
    let message = migrations
        .add("unit", 1, add_armor)
        .err()
        .unwrap()
        .to_string();
    assert!(message.contains("ATL-FORMAT-0016"), "{message}");
    migrations.add("other", 1, add_armor).unwrap();
    let mut document = Document::new("other", 1, Value::Struct(vec![]));
    migrations.migrate(&mut document, "o.atl", 2).unwrap();
    assert_eq!(document.value.field("armor"), Some(&Value::UInt(0)));
}

#[test]
fn the_schema_hash_of_the_old_version_is_dropped() {
    let mut document = unit(1);
    document.header.schema = Some(0xabcd);
    registry().migrate(&mut document, "u.atl", 3).unwrap();
    assert_eq!(
        document.header.schema, None,
        "the old hash describes the old shape"
    );
    let mut untouched = unit(3);
    untouched.header.schema = Some(0xabcd);
    registry().migrate(&mut untouched, "u.atl", 3).unwrap();
    assert_eq!(
        untouched.header.schema,
        Some(0xabcd),
        "nothing migrated, nothing dropped"
    );
}

#[test]
fn a_registry_can_be_checked_for_a_complete_chain() {
    registry().check_chain("unit", 3).unwrap();
    let message = error(registry().check_chain("unit", 4));
    assert!(
        message.contains("ATL-FORMAT-0015") && message.contains("version 3"),
        "{message}"
    );
    registry().check_chain("unit", 1).unwrap();
    let message = error(registry().check_chain("nobody", 2));
    assert!(message.contains("version 1"), "{message}");
}
