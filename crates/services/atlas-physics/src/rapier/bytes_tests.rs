//! The own encoder: every kind of value comes back as it was written, bit for bit but for the one
//! `NaN`, and damaged
//! bytes are refused with a reason.

use std::collections::BTreeMap;

use super::{from_bytes, to_bytes, Error, MAX_DEPTH};

type Mixed = (
    bool,
    (i8, i16, i32, i64, i128),
    (u8, u16, u32, u64, u128),
    (f32, f64, char),
    (String, Option<u32>, Option<u32>),
    Vec<(u16, bool)>,
    BTreeMap<u32, Vec<f64>>,
    (Result<u8, String>, Result<u8, String>, ()),
);

fn mixed() -> Mixed {
    let mut map = BTreeMap::new();
    map.insert(3, vec![1.5, -0.0]);
    map.insert(9, Vec::new());
    (
        true,
        (-8, -1600, -320_000, i64::MIN, i128::MIN + 7),
        (200, 60_000, u32::MAX - 1, u64::MAX, u128::MAX - 3),
        (
            f32::from_bits(0x3fc0_1234),
            f64::from_bits(0x3ff8_0000_dead_beef),
            '\u{e9}',
        ),
        ("pile".to_owned(), None, Some(42)),
        vec![(1, false), (2, true)],
        map,
        (Ok(5), Err("no".to_owned()), ()),
    )
}

#[test]
fn every_kind_of_value_comes_back_bit_for_bit() {
    let value = mixed();
    let bytes = to_bytes(&value).unwrap();
    let back: Mixed = from_bytes(&bytes).unwrap();
    assert_eq!(back.0, value.0);
    assert_eq!(back.1, value.1);
    assert_eq!(back.2, value.2);
    assert_eq!(back.3 .0.to_bits(), 0x3fc0_1234);
    assert_eq!(back.3 .1.to_bits(), 0x3ff8_0000_dead_beef);
    assert_eq!(back.3 .2, value.3 .2);
    assert_eq!(back.4, value.4);
    assert_eq!(back.5, value.5);
    assert_eq!(back.6.len(), 2);
    assert_eq!(back.6[&3][1].to_bits(), (-0.0_f64).to_bits());
    assert_eq!(back.7, value.7);
    // Writing the copy gives the same bytes.
    assert_eq!(to_bytes(&back).unwrap(), bytes);
}

#[test]
fn every_nan_is_written_alike_and_no_other_number_changes() {
    for bits in [
        0xfff8_0000_0000_0000,
        0x7ff8_0000_dead_beef,
        0x7ff0_0000_0000_0001,
    ] {
        let bytes = to_bytes(&f64::from_bits(bits)).unwrap();
        assert_eq!(bytes, 0x7ff8_0000_0000_0000_u64.to_le_bytes(), "{bits:x}");
    }
    for bits in [0xffc0_0000, 0x7fc0_1234, 0xff80_0001] {
        let bytes = to_bytes(&f32::from_bits(bits)).unwrap();
        assert_eq!(bytes, 0x7fc0_0000_u32.to_le_bytes(), "{bits:x}");
    }
    for x in [-0.0, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, -5.0e-324] {
        assert_eq!(to_bytes(&x).unwrap(), x.to_bits().to_le_bytes(), "{x}");
    }
    for x in [-0.0, f32::INFINITY, f32::NEG_INFINITY, f32::MAX] {
        assert_eq!(to_bytes(&x).unwrap(), x.to_bits().to_le_bytes(), "{x}");
    }
}

#[test]
fn the_layout_is_the_values_only() {
    assert_eq!(to_bytes(&(1_u16, true)).unwrap(), vec![1, 0, 1]);
    assert_eq!(to_bytes(&Some(7_u8)).unwrap(), vec![1, 7]);
    assert_eq!(to_bytes(&None::<u8>).unwrap(), vec![0]);
    assert_eq!(
        to_bytes(&vec![9_u8, 8]).unwrap(),
        vec![2, 0, 0, 0, 0, 0, 0, 0, 9, 8]
    );
    assert_eq!(
        to_bytes(&Err::<u8, u8>(4)).unwrap(),
        vec![1, 0, 0, 0, 4],
        "variant index, then the value"
    );
    assert_eq!(to_bytes(&1.0_f64).unwrap(), 1.0_f64.to_bits().to_le_bytes());
    // Not human readable, on both sides: an address is its four bytes, not its text.
    let address = std::net::Ipv4Addr::new(10, 0, 0, 7);
    assert_eq!(to_bytes(&address).unwrap(), vec![10, 0, 0, 7]);
    assert_eq!(
        from_bytes::<std::net::Ipv4Addr>(&[10, 0, 0, 7]).unwrap(),
        address
    );
}

fn refused<T: for<'de> serde::Deserialize<'de> + std::fmt::Debug>(bytes: &[u8]) -> String {
    from_bytes::<T>(bytes).unwrap_err().0
}

#[test]
fn damaged_bytes_are_refused_with_a_reason() {
    assert_eq!(refused::<u32>(&[1, 2]), "the state ends early");
    assert_eq!(Error("why".to_owned()).to_string(), "why");
    assert_eq!(refused::<u8>(&[1, 2]), "bytes follow the state");
    assert_eq!(refused::<bool>(&[2]), "a truth value is neither 0 nor 1");
    assert_eq!(
        refused::<Option<u8>>(&[2, 0]),
        "an optional value has a bad tag"
    );
    assert_eq!(
        refused::<char>(&0xd800_u32.to_le_bytes()),
        "a character is not a Unicode scalar"
    );
    let mut text = 2_u64.to_le_bytes().to_vec();
    text.extend_from_slice(&[0xff, 0xfe]);
    assert_eq!(refused::<String>(&text), "a text is not UTF-8");
    // A count larger than the bytes left, before anything is made.
    let mut list = 3_u64.to_le_bytes().to_vec();
    list.extend_from_slice(&[1, 2]);
    assert_eq!(
        refused::<Vec<u8>>(&list),
        "a count is larger than the state"
    );
    assert_eq!(
        refused::<Vec<u8>>(&u64::MAX.to_le_bytes()),
        "a count is larger than the state"
    );
    // A variant that does not exist.
    assert!(from_bytes::<Result<u8, u8>>(&[2, 0, 0, 0, 1]).is_err());
}

/// A list of lists `depth` deep, empty at the bottom.
fn nested(depth: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    for _ in 0..depth {
        bytes.extend_from_slice(&1_u64.to_le_bytes());
    }
    bytes.extend_from_slice(&0_u64.to_le_bytes());
    bytes
}

/// A list of itself, to nest as deep as the bytes say.
#[derive(Debug)]
struct Nest;

impl<'de> serde::Deserialize<'de> for Nest {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let _inner: Vec<Nest> = serde::Deserialize::deserialize(d)?;
        Ok(Nest)
    }
}

#[test]
fn nesting_stops_at_the_limit() {
    assert!(from_bytes::<Nest>(&nested(MAX_DEPTH - 1)).is_ok());
    assert_eq!(
        from_bytes::<Nest>(&nested(MAX_DEPTH)).unwrap_err(),
        Error("the state nests too deep".to_owned())
    );
}

/// An option, a map and both variants of an enum.
type Shapes = (Option<u8>, BTreeMap<u8, u8>, Result<u8, u8>, Result<u8, u8>);

#[test]
fn the_depth_comes_back_after_each_value() {
    // Far more values side by side than the nesting limit: each one leaves as deep as it came.
    let mut map = BTreeMap::new();
    map.insert(1_u8, 2_u8);
    let one = (Some(3_u8), map, Ok::<u8, u8>(4), Err::<u8, u8>(5));
    let many = vec![one; 3 * MAX_DEPTH];
    let back: Vec<Shapes> = from_bytes(&to_bytes(&many).unwrap()).unwrap();
    assert_eq!(back, many);
}

/// A value of each variant shape a derive writes: a tuple variant and a struct variant.
struct Variants;

impl serde::Serialize for Variants {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeTuple;
        let mut both = s.serialize_tuple(2)?;
        both.serialize_element(&TupleVariant)?;
        both.serialize_element(&StructVariant)?;
        both.end()
    }
}

struct TupleVariant;

impl serde::Serialize for TupleVariant {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeTupleVariant;
        let mut v = s.serialize_tuple_variant("Shape", 2, "Pair", 2)?;
        v.serialize_field(&7_u8)?;
        v.serialize_field(&8_u8)?;
        v.end()
    }
}

struct StructVariant;

impl serde::Serialize for StructVariant {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStructVariant;
        let mut v = s.serialize_struct_variant("Shape", 3, "Named", 1)?;
        v.serialize_field("size", &9_u8)?;
        v.end()
    }
}

#[test]
fn variants_write_their_index_then_their_fields() {
    assert_eq!(
        to_bytes(&Variants).unwrap(),
        vec![2, 0, 0, 0, 7, 8, 3, 0, 0, 0, 9]
    );
}
