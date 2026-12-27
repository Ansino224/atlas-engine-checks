//! Tests for the canonical binary codec.

use atlas_reflect::Value;
use proptest::prelude::*;

use crate::{decode, decode_prefix, decode_with, dequantize, encode, quantize, Limits};

fn code<T: std::fmt::Debug>(r: atlas_core::Result<T>) -> String {
    r.unwrap_err().to_string()
}

fn sample() -> Value {
    Value::Struct(vec![
        ("name".into(), Value::Str("Ñandú ✓".into())), // lang-ignore
        ("hp".into(), Value::Int(-42)),
        ("id".into(), Value::UInt(u64::MAX)),
        (
            "pos".into(),
            Value::List(vec![Value::Float(1.5), Value::Float(-0.0), Value::Null]),
        ),
        ("alive".into(), Value::Bool(true)),
        ("dead".into(), Value::Bool(false)),
    ])
}

#[test]
fn every_variant_round_trips() {
    let v = sample();
    let bytes = encode(&v).unwrap();
    assert_eq!(decode(&bytes).unwrap(), v);
    for edge in [
        Value::Int(i64::MIN),
        Value::Int(i64::MAX),
        Value::UInt(0),
        Value::UInt(127),
        Value::UInt(128),
        Value::Float(f64::INFINITY),
        Value::Float(f64::NEG_INFINITY),
        Value::Float(f64::MIN_POSITIVE / 4.0),
        Value::Str(String::new()),
        Value::List(Vec::new()),
        Value::Struct(Vec::new()),
    ] {
        assert_eq!(decode(&encode(&edge).unwrap()).unwrap(), edge, "{edge:?}");
    }
    // Negative zero keeps its sign.
    match decode(&encode(&Value::Float(-0.0)).unwrap()).unwrap() {
        Value::Float(f) => assert!(f == 0.0 && f.is_sign_negative()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn nan_is_written_in_one_canonical_form() {
    let a = encode(&Value::Float(f64::NAN)).unwrap();
    let b = encode(&Value::Float(f64::from_bits(0x7ff8_dead_beef_0001))).unwrap();
    assert_eq!(a, b, "all NaN payloads collapse to one byte pattern");
    assert!(matches!(decode(&a).unwrap(), Value::Float(f) if f.is_nan()));
    // A NaN with another payload received from outside is not canonical.
    let mut raw = vec![5];
    raw.extend_from_slice(&0x7ff8_dead_beef_0001_u64.to_le_bytes());
    assert!(code(decode(&raw)).contains("ATL-WIRE-0003"));
}

#[test]
fn integers_use_the_shortest_form_and_longer_ones_are_refused() {
    assert_eq!(encode(&Value::UInt(0)).unwrap(), [4, 0]);
    assert_eq!(encode(&Value::UInt(127)).unwrap(), [4, 127]);
    assert_eq!(encode(&Value::UInt(128)).unwrap(), [4, 0x80, 0x01]);
    assert_eq!(encode(&Value::Int(-1)).unwrap(), [3, 1], "zigzag");
    // Zero written with two bytes, and a varint of more than 10 bytes.
    assert!(code(decode(&[4, 0x80, 0x00])).contains("ATL-WIRE-0003"));
    assert!(code(decode(&[
        4, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01
    ]))
    .contains("ATL-WIRE-"));
    // u64 overflow.
    assert!(code(decode(&[
        4, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f
    ]))
    .contains("ATL-WIRE-0003"));
}

#[test]
fn damaged_input_is_reported_not_trusted() {
    assert!(code(decode(&[])).contains("ATL-WIRE-0001"));
    assert!(code(decode(&[99])).contains("ATL-WIRE-0002"));
    assert!(
        code(decode(&[2, 2])).contains("ATL-WIRE-0004"),
        "trailing byte"
    );
    assert!(
        code(decode(&[6, 2, 0xff, 0xfe])).contains("ATL-WIRE-0006"),
        "invalid utf-8"
    );
    let (value, used) = decode_prefix(&[2, 7, 7]).unwrap();
    assert_eq!((value, used), (Value::Bool(true), 1));
}

#[test]
fn a_cut_at_any_byte_is_an_error_and_never_a_panic() {
    let bytes = encode(&sample()).unwrap();
    for cut in 0..bytes.len() {
        assert!(decode(&bytes[..cut]).is_err(), "cut at {cut}");
    }
}

#[test]
fn limits_stop_hostile_sizes_before_any_allocation() {
    // A list that declares 2^40 elements with 3 bytes of data.
    let mut huge = vec![7];
    huge.extend_from_slice(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x20]);
    huge.extend_from_slice(&[0, 0, 0]);
    assert!(code(decode(&huge)).contains("ATL-WIRE-"));
    // A string that declares more bytes than there are.
    assert!(code(decode(&[6, 100, b'a'])).contains("ATL-WIRE-0001"));
    // Depth.
    let mut deep = Value::Null;
    for _ in 0..100 {
        deep = Value::List(vec![deep]);
    }
    assert!(code(encode(&deep)).contains("ATL-WIRE-0005"));
    let mut nested = [7_u8, 1].repeat(100);
    nested.push(0);
    assert!(code(decode(&nested)).contains("ATL-WIRE-0005"));
    let tight = Limits {
        max_depth: 2,
        ..Limits::default()
    };
    assert!(decode_with(&[7, 1, 7, 1, 7, 1, 0], &tight).is_err());
    assert!(decode_with(&[7, 1, 7, 1, 0], &tight).is_ok());
    // Total elements.
    let few = Limits {
        max_items: 3,
        ..Limits::default()
    };
    assert!(decode_with(&[7, 4, 0, 0, 0, 0], &few).is_err());
    // Message size.
    let small = Limits {
        max_bytes: 4,
        ..Limits::default()
    };
    assert!(
        code(decode_with(&[6, 5, b'h', b'e', b'l', b'l', b'o'], &small)).contains("ATL-WIRE-0005")
    );
}

#[test]
fn quantization_keeps_the_error_inside_half_a_step() {
    let (min, max, bits) = (-1000.0, 1000.0, 16);
    let step = (max - min) / f64::from((1_u32 << bits) - 1);
    for x in [-1000.0, -999.9, -0.001, 0.0, 0.5, 123.456, 999.99, 1000.0] {
        let q = quantize(x, min, max, bits).unwrap();
        let back = dequantize(q, min, max, bits).unwrap();
        assert!((back - x).abs() <= step / 2.0 + 1e-12, "{x} -> {back}");
    }
    assert_eq!(quantize(-5000.0, min, max, bits).unwrap(), 0, "clamped");
    assert_eq!(quantize(5000.0, min, max, bits).unwrap(), (1 << bits) - 1);
    for bad in [
        quantize(f64::NAN, min, max, bits),
        quantize(f64::INFINITY, min, max, bits),
        quantize(0.0, 1.0, 1.0, bits),
        quantize(0.0, min, max, 0),
        quantize(0.0, min, max, 33),
        // Two finite ends too far apart for their distance to be a number.
        quantize(0.0, f64::MIN, f64::MAX, bits),
    ] {
        assert!(code(bad).contains("ATL-WIRE-0007"));
    }
    assert!(
        dequantize(1 << 16, min, max, 16).is_err(),
        "out of range index"
    );
    assert!(dequantize(1, f64::MIN, f64::MAX, bits).is_err());
    assert_eq!(quantize(1.0, 0.0, 1.0, 32).unwrap(), u32::MAX);
}

fn any_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        any::<u64>().prop_map(Value::UInt),
        any::<f64>()
            .prop_filter("not NaN", |f| !f.is_nan())
            .prop_map(Value::Float),
        ".{0,12}".prop_map(Value::Str),
    ];
    leaf.prop_recursive(4, 40, 5, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..5).prop_map(Value::List),
            proptest::collection::vec(("[a-z]{0,6}", inner), 0..5).prop_map(Value::Struct),
        ]
    })
}

proptest! {
    #[test]
    fn values_round_trip(v in any_value()) {
        let bytes = encode(&v).unwrap();
        prop_assert_eq!(decode(&bytes).unwrap(), v);
    }

    #[test]
    fn whatever_decodes_re_encodes_to_the_same_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..80)) {
        if let Ok(v) = decode(&bytes) {
            prop_assert_eq!(encode(&v).unwrap(), bytes);
        }
    }

    #[test]
    fn random_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let _ = decode(&bytes);
        let _ = decode_prefix(&bytes);
    }

    #[test]
    fn quantization_error_is_bounded(x in -1.0e6..1.0e6_f64, bits in 1_u32..=32) {
        let (min, max) = (-1.0e6, 1.0e6);
        let q = quantize(x, min, max, bits).unwrap();
        let back = dequantize(q, min, max, bits).unwrap();
        let step = (max - min) / ((1_u64 << bits) - 1) as f64;
        prop_assert!((back - x).abs() <= step / 2.0 + 1e-9);
    }
}
