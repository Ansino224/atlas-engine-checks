//! Fuzz-lite: damaged packets never panic, and what still decodes is canonical.

use atlas_core::fuzz::mutations;
use atlas_reflect::Value;

use crate::{decode, encode};

fn sample() -> Value {
    Value::Struct(vec![
        ("name".into(), Value::Str("arena".into())),
        ("hp".into(), Value::Int(-42)),
        ("id".into(), Value::UInt(u64::MAX)),
        (
            "pos".into(),
            Value::List(vec![Value::Float(1.5), Value::Null]),
        ),
        ("alive".into(), Value::Bool(true)),
    ])
}

#[test]
fn damaged_packets_never_panic_and_what_decodes_is_canonical() {
    let valid = encode(&sample()).unwrap();
    let mut decoded = 0_u32;
    for bytes in mutations(&valid, 50_000) {
        if let Ok(value) = decode(&bytes) {
            decoded += 1;
            assert_eq!(encode(&value).unwrap(), bytes, "not canonical: {bytes:?}");
        }
    }
    assert!(decoded > 50, "only {decoded} damaged packets still decode");
}
