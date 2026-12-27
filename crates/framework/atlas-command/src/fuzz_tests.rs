//! Fuzz-lite: arguments built from damaged bytes never panic the dispatcher.

use atlas_core::fuzz::mutations;
use atlas_reflect::Value;

use crate::test_support::{ana, dispatcher, Doc};
use crate::{Grants, Request};

/// Builds a value from bytes: a deterministic, lossy decoder that yields odd shapes.
fn value_from(bytes: &[u8], depth: usize) -> Value {
    match bytes.first().copied().unwrap_or(0) % 8 {
        0 => Value::Null,
        1 => Value::Bool(bytes.len().is_multiple_of(2)),
        2 => Value::Int(i64::from(bytes.first().copied().unwrap_or(0)) - 5),
        3 => Value::Float(f64::from(bytes.get(1).copied().unwrap_or(0)) / 0.0),
        4 => Value::Str(String::from_utf8_lossy(bytes).into_owned()),
        5 if depth < 40 => Value::List(
            bytes
                .chunks(2)
                .skip(1)
                .map(|c| value_from(c, depth + 1))
                .collect(),
        ),
        6 if depth < 40 => Value::Struct(
            bytes
                .chunks(3)
                .skip(1)
                .map(|c| {
                    (
                        String::from_utf8_lossy(&c[..1]).into_owned(),
                        value_from(&c[1..], depth + 1),
                    )
                })
                .collect(),
        ),
        _ => Value::UInt(u64::MAX),
    }
}

#[test]
fn damaged_arguments_never_reach_an_edit_command_without_the_grant() {
    let mut d = dispatcher(Grants::read_only());
    let mut doc = Doc::default();
    let seed = b"\x06name\x04object value with several parts";
    for damaged in mutations(seed, 3_000) {
        let args = value_from(&damaged, 0);
        assert!(d
            .run(&mut doc, &ana(), &Request::new("doc.add", args))
            .is_err());
    }
    assert!(doc.items.is_empty());
}

#[test]
fn damaged_arguments_are_accepted_only_when_they_fit_the_schema() {
    let mut d = dispatcher(Grants::all());
    let mut doc = Doc::default();
    let seed = b"\x06n\x04hello world";
    let mut accepted = 0;
    for damaged in mutations(seed, 3_000) {
        let args = value_from(&damaged, 0);
        let fits = matches!(&args, Value::Struct(f)
            if f.len() == 1 && f[0].0 == "name" && matches!(f[0].1, Value::Str(_)));
        let ok = d
            .run(&mut doc, &ana(), &Request::new("doc.add", args.clone()))
            .is_ok();
        // Accepted implies the shape fits; the converse can fail only for the name `boom`.
        assert!(!ok || fits, "{args:?}");
        accepted += usize::from(ok);
    }
    assert_eq!(doc.items.len(), accepted);
}
