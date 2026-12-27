//! Tests of `columns`: a whole leaf in and out of a column is, bit for bit, `bits` and
//! `write_bits` of each of its rows.

use atlas_math::{Color, Real, Vec3};
use proptest::prelude::*;

use super::{ColumnMut, ColumnRef, Leaf, LeafError, LeafKind, RowSet};
use crate::{reflect, ComponentRows, TypeRegistry};

#[derive(Clone, Debug, Default, PartialEq)]
struct Inner {
    tint: Color,
    on: bool,
    at: Vec3,
}
reflect!(Inner {
    tint: Color,
    on: bool,
    at: Vec3
});

/// What a column behind the trait does, of the rows themselves.
trait Dense {
    fn fill_leaf(
        &self,
        leaf: &Leaf,
        rows: &RowSet<'_>,
        out: ColumnMut<'_>,
    ) -> Result<(), LeafError>;
    fn store_leaf(
        &mut self,
        leaf: &Leaf,
        rows: &RowSet<'_>,
        values: ColumnRef<'_>,
        left_out: &[usize],
    ) -> Result<bool, LeafError>;
}

impl<T: crate::Reflect> Dense for Vec<T> {
    fn fill_leaf(
        &self,
        leaf: &Leaf,
        rows: &RowSet<'_>,
        out: ColumnMut<'_>,
    ) -> Result<(), LeafError> {
        let column: &dyn ComponentRows = self;
        column.fill_leaf(leaf, rows, out)
    }

    fn store_leaf(
        &mut self,
        leaf: &Leaf,
        rows: &RowSet<'_>,
        values: ColumnRef<'_>,
        left_out: &[usize],
    ) -> Result<bool, LeafError> {
        let column: &mut dyn ComponentRows = self;
        column.store_leaf(leaf, rows, values, left_out)
    }
}

/// A component with a leaf of every kind, at one, two and three steps.
#[derive(Clone, Debug, Default, PartialEq)]
struct Every {
    a: f64,
    b: f32,
    c: i8,
    d: i16,
    e: i32,
    f: i64,
    g: u8,
    h: u16,
    i: u32,
    j: u64,
    k: isize,
    l: usize,
    m: bool,
    name: String,
    inner: Inner,
}
reflect!(Every {
    a: f64,
    b: f32,
    c: i8,
    d: i16,
    e: i32,
    f: i64,
    g: u8,
    h: u16,
    i: u32,
    j: u64,
    k: isize,
    l: usize,
    m: bool,
    name: String,
    inner: Inner
});

/// Five steps deep, past the depths that have a loop of their own.
#[derive(Clone, Debug, Default)]
struct Four {
    v: Inner,
}
reflect!(Four { v: Inner });
#[derive(Clone, Debug, Default)]
struct Five {
    v: Four,
}
reflect!(Five { v: Four });
#[derive(Clone, Debug, Default)]
struct Six {
    v: Five,
}
reflect!(Six { v: Five });

const LEAVES: [(&str, LeafKind); 19] = [
    ("a", LeafKind::F64),
    ("b", LeafKind::F32),
    ("c", LeafKind::I8),
    ("d", LeafKind::I16),
    ("e", LeafKind::I32),
    ("f", LeafKind::I64),
    ("g", LeafKind::U8),
    ("h", LeafKind::U16),
    ("i", LeafKind::U32),
    ("j", LeafKind::U64),
    ("k", LeafKind::I64),
    ("l", LeafKind::U64),
    ("m", LeafKind::Bool),
    ("inner.tint.r", LeafKind::F32),
    ("inner.tint.a", LeafKind::F32),
    ("inner.on", LeafKind::Bool),
    ("inner.at.x", REAL),
    ("inner.at.y", REAL),
    ("inner.at.z", REAL),
];

/// What `Real` is in this build.
const REAL: LeafKind = if size_of::<Real>() == 8 {
    LeafKind::F64
} else {
    LeafKind::F32
};

fn leaf_of<T: crate::Describe + Default>(path: &str) -> Leaf {
    let mut types = TypeRegistry::new();
    types.register_component::<T>().unwrap();
    let steps: Vec<&str> = path.split('.').collect();
    let registration = types.get(T::type_info().name).unwrap();
    registration.leaf(&steps).unwrap()
}

fn leaf(path: &str) -> Leaf {
    leaf_of::<Every>(path)
}

/// A column that owns its numbers, of the type a leaf has.
#[derive(Clone, Debug)]
enum Owned {
    F64(Vec<f64>),
    F32(Vec<f32>),
    I64(Vec<i64>),
    U64(Vec<u64>),
    U8(Vec<u8>),
}

impl Owned {
    fn new(kind: LeafKind, len: usize) -> Self {
        match kind {
            LeafKind::F64 => Self::F64(vec![0.0; len]),
            LeafKind::F32 => Self::F32(vec![0.0; len]),
            LeafKind::Bool => Self::U8(vec![0; len]),
            LeafKind::I8 | LeafKind::I16 | LeafKind::I32 | LeafKind::I64 => Self::I64(vec![0; len]),
            _ => Self::U64(vec![0; len]),
        }
    }

    fn get_mut(&mut self) -> ColumnMut<'_> {
        match self {
            Self::F64(v) => ColumnMut::F64(v),
            Self::F32(v) => ColumnMut::F32(v),
            Self::I64(v) => ColumnMut::I64(v),
            Self::U64(v) => ColumnMut::U64(v),
            Self::U8(v) => ColumnMut::U8(v),
        }
    }

    fn get(&self) -> ColumnRef<'_> {
        match self {
            Self::F64(v) => ColumnRef::F64(v),
            Self::F32(v) => ColumnRef::F32(v),
            Self::I64(v) => ColumnRef::I64(v),
            Self::U64(v) => ColumnRef::U64(v),
            Self::U8(v) => ColumnRef::U8(v),
        }
    }

    /// The value at `at` as `Reflect::bits` of a leaf of `kind` would give it.
    fn bits(&self, kind: LeafKind, at: usize) -> u64 {
        match self {
            Self::F64(v) => v[at].to_bits(),
            Self::F32(v) => u64::from(v[at].to_bits()),
            Self::I64(v) => match kind {
                LeafKind::I8 => u64::from(i8::try_from(v[at]).unwrap().cast_unsigned()),
                LeafKind::I16 => u64::from(i16::try_from(v[at]).unwrap().cast_unsigned()),
                LeafKind::I32 => u64::from(i32::try_from(v[at]).unwrap().cast_unsigned()),
                _ => v[at].cast_unsigned(),
            },
            Self::U64(v) => v[at],
            Self::U8(v) => u64::from(v[at]),
        }
    }
}

/// Rows whose every leaf has bits of its own, made from `seed`.
fn rows_of(count: usize, mut seed: u64) -> Vec<Every> {
    let paths: Vec<Leaf> = LEAVES.iter().map(|(path, _)| leaf(path)).collect();
    let mut rows = vec![Every::default(); count];
    for row in &mut rows {
        for leaf in &paths {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            // The high bits are the random ones; the low ones reach the narrow types.
            assert!(crate::Reflect::set_bits(
                row,
                leaf.path(),
                seed ^ (seed >> 33)
            ));
        }
    }
    rows
}

fn bits_of(rows: &[Every], leaf: &Leaf) -> Vec<u64> {
    let one = |row| crate::Reflect::bits(row, leaf.path()).unwrap();
    rows.iter().map(one).collect()
}

#[test]
fn a_leaf_says_its_kind_and_a_text_is_none() {
    for (path, kind) in LEAVES {
        assert_eq!(leaf(path).kind(), kind, "{path}");
    }
    let mut types = TypeRegistry::new();
    types.register_component::<Every>().unwrap();
    let every = types.get("Every").unwrap();
    assert!(every.leaf(&["name"]).is_none());
    assert!(every.leaf(&["inner"]).is_none());
    assert!(every.leaf(&["nothing"]).is_none());
    assert!(every.leaf(&[""; 0]).is_none());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn a_filled_leaf_has_the_bits_of_each_row(
        count in 0_usize..700, from in 0_usize..9, seed in any::<u64>(),
    ) {
        let rows = rows_of(count + from, seed);
        for (path, kind) in LEAVES {
            let leaf = leaf(path);
            let mut out = Owned::new(kind, count);
            rows.fill_leaf(&leaf, &RowSet::Range(from..from + count), out.get_mut()).unwrap();
            for (at, bits) in bits_of(&rows[from..], &leaf).into_iter().enumerate() {
                prop_assert_eq!(out.bits(kind, at), bits, "{} row {}", path, at);
            }
        }
    }

    #[test]
    fn a_stored_leaf_equals_write_bits(
        count in 0_usize..700, from in 0_usize..9, seed in any::<u64>(), other in any::<u64>(),
    ) {
        let source = rows_of(count, other);
        for (path, kind) in LEAVES {
            let leaf = leaf(path);
            let mut values = Owned::new(kind, count);
            let whole = RowSet::Range(0..count);
            source.fill_leaf(&leaf, &whole, values.get_mut()).unwrap();
            let mut stored = rows_of(count + from, seed);
            let mut expected = stored.clone();
            let place = RowSet::Range(from..from + count);
            let changed = stored.store_leaf(&leaf, &place, values.get(), &[]).unwrap();
            let mut any = false;
            for (at, bits) in bits_of(&source, &leaf).into_iter().enumerate() {
                any |= expected.write_bits(from + at, leaf.path(), bits).unwrap();
            }
            prop_assert_eq!(changed, any);
            let all = |rows: &[Every]| LEAVES.map(|(p, _)| bits_of(rows, &self::leaf(p)));
            prop_assert_eq!(all(&stored), all(&expected), "{}", path);
        }
    }

    #[test]
    fn a_list_of_rows_equals_a_range(
        list in proptest::collection::vec(0_usize..500, 0..600), seed in any::<u64>(),
    ) {
        let rows = rows_of(500, seed);
        for (path, kind) in LEAVES {
            let leaf = leaf(path);
            let mut whole = Owned::new(kind, 500);
            rows.fill_leaf(&leaf, &RowSet::Range(0..500), whole.get_mut()).unwrap();
            let mut some = Owned::new(kind, list.len());
            rows.fill_leaf(&leaf, &RowSet::List(&list), some.get_mut()).unwrap();
            for (at, row) in list.iter().enumerate() {
                prop_assert_eq!(some.bits(kind, at), whole.bits(kind, *row));
            }
        }
        // Stored through a list of every row, in another order, it is what a range stores.
        let mut order: Vec<usize> = (0..500).collect();
        order.sort_by_key(|row| (row * 7) % 501);
        let leaf = leaf("inner.at.y");
        let mut values = vec![0.0_f64; 500];
        rows.fill_leaf(&leaf, &RowSet::List(&order), ColumnMut::F64(&mut values)).unwrap();
        let mut back = rows_of(500, !seed);
        back.store_leaf(&leaf, &RowSet::List(&order), ColumnRef::F64(&values), &[]).unwrap();
        for (a, b) in back.iter().zip(&rows) {
            // The one `NaN` when the build has the other real type.
            let same = a.inner.at.y.to_bits() == b.inner.at.y.to_bits();
            prop_assert!(same || (REAL == LeafKind::F32 && b.inner.at.y.is_nan()));
        }
    }

    #[test]
    fn rows_left_out_keep_what_they_had(
        out in proptest::collection::btree_set(0_usize..520, 0..40), by_list in any::<bool>(),
    ) {
        let leaf = leaf("a");
        let mut rows = rows_of(520, 7);
        let before = bits_of(&rows, &leaf);
        let values = vec![0.25_f64; 520];
        let left_out: Vec<usize> = out.iter().copied().collect();
        // Place `p` of the list is row `519 - p`.
        let list: Vec<usize> = (0..520).rev().collect();
        let set = if by_list { RowSet::List(&list) } else { RowSet::Range(0..520) };
        rows.store_leaf(&leaf, &set, ColumnRef::F64(&values), &left_out).unwrap();
        for (row, was) in before.into_iter().enumerate() {
            let place = if by_list { 519 - row } else { row };
            let expected = if out.contains(&place) { was } else { 0.25_f64.to_bits() };
            prop_assert_eq!(rows[row].a.to_bits(), expected);
        }
    }
}

#[test]
fn an_equal_store_says_nothing_changed() {
    let mut rows = rows_of(300, 3);
    let whole = RowSet::Range(0..300);
    for (path, kind) in LEAVES {
        let leaf = leaf(path);
        let mut values = Owned::new(kind, 300);
        rows.fill_leaf(&leaf, &whole, values.get_mut()).unwrap();
        let before = bits_of(&rows, &leaf);
        assert_eq!(
            rows.store_leaf(&leaf, &whole, values.get(), &[]),
            Ok(false),
            "{path}"
        );
        assert_eq!(bits_of(&rows, &leaf), before);
    }
    // One other value in the last row is a change.
    let leaf = leaf("a");
    rows[299].a = 1.0;
    let mut values = vec![0.0; 300];
    rows.fill_leaf(&leaf, &whole, ColumnMut::F64(&mut values))
        .unwrap();
    values[299] = 2.0;
    let changed = rows.store_leaf(&leaf, &whole, ColumnRef::F64(&values), &[]);
    assert_eq!(
        (changed, rows[299].a.to_bits()),
        (Ok(true), 2.0_f64.to_bits())
    );
    let changed = rows.store_leaf(&leaf, &whole, ColumnRef::F64(&vec![9.0; 300]), &[]);
    assert_eq!(changed, Ok(true));
}

/// The real number a column of the other size cannot say is not written back as another one.
#[test]
fn a_number_of_the_other_size_is_converted_and_an_untouched_one_stays() {
    let numbers = [0.1, -0.0, f64::INFINITY, 1.0e-300, f64::from(f32::MAX), 3.5];
    let mut rows: Vec<Every> = numbers
        .map(|a| Every {
            a,
            ..Every::default()
        })
        .to_vec();
    for (row, number) in rows
        .iter_mut()
        .zip([0.1_f32, -0.0, f32::NEG_INFINITY, 1e-45, 2.0, -7.5])
    {
        row.b = number;
    }
    let whole = RowSet::Range(0..6);
    let (wide, narrow) = (leaf("a"), leaf("b"));
    let mut small = [0.0_f32; 6];
    rows.fill_leaf(&wide, &whole, ColumnMut::F32(&mut small))
        .unwrap();
    assert_eq!(
        small.map(f32::to_bits),
        numbers.map(|n| (n as f32).to_bits())
    );
    let stored = rows.store_leaf(&wide, &whole, ColumnRef::F32(&small), &[]);
    assert_eq!(stored, Ok(false), "nothing was touched");
    assert_eq!(rows[0].a.to_bits(), 0.1_f64.to_bits());
    small[0] = 0.2;
    assert_eq!(
        rows.store_leaf(&wide, &whole, ColumnRef::F32(&small), &[]),
        Ok(true)
    );
    assert_eq!(rows[0].a.to_bits(), f64::from(0.2_f32).to_bits());
    assert_eq!(rows[3].a.to_bits(), 1.0e-300_f64.to_bits());

    let mut big = [0.0_f64; 6];
    rows.fill_leaf(&narrow, &whole, ColumnMut::F64(&mut big))
        .unwrap();
    assert_eq!(big[0].to_bits(), f64::from(0.1_f32).to_bits());
    assert_eq!(
        rows.store_leaf(&narrow, &whole, ColumnRef::F64(&big), &[]),
        Ok(false)
    );
    // The nearest `f32` is the one it has: no change.
    big[4] = 2.0 + 1.0e-12;
    assert_eq!(
        rows.store_leaf(&narrow, &whole, ColumnRef::F64(&big), &[]),
        Ok(false)
    );
}

#[test]
fn minus_zero_and_not_a_number_are_other_bits() {
    let odd = f64::from_bits(0x7ff8_0000_0000_1234);
    let mut rows = vec![Every::default(); 3];
    let leaf = leaf("a");
    let whole = RowSet::Range(0..3);
    let mut store = |values: [f64; 3]| {
        let changed = rows.store_leaf(&leaf, &whole, ColumnRef::F64(&values), &[]);
        (changed, bits_of(&rows, &leaf))
    };
    let of = |values: [f64; 3]| values.map(f64::to_bits).to_vec();
    assert_eq!(store([0.0; 3]), (Ok(false), of([0.0; 3])));
    assert_eq!(store([0.0, -0.0, 0.0]), (Ok(true), of([0.0, -0.0, 0.0])));
    assert_eq!(store([0.0, -0.0, odd]), (Ok(true), of([0.0, -0.0, odd])));
    assert_eq!(store([0.0, -0.0, odd]), (Ok(false), of([0.0, -0.0, odd])));

    // A number that is none has one form when its size changes, and is not a change either.
    let mut rows = vec![Every::default(); 1];
    rows[0].a = odd;
    rows[0].b = f32::from_bits(0xffc0_0077);
    let one = RowSet::Range(0..1);
    let (mut small, mut big) = ([0.0_f32], [0.0_f64]);
    rows.fill_leaf(&leaf, &one, ColumnMut::F32(&mut small))
        .unwrap();
    assert_eq!(small[0].to_bits(), atlas_math::one_nan_bits_f32(f32::NAN));
    assert_eq!(
        rows.store_leaf(&leaf, &one, ColumnRef::F32(&small), &[]),
        Ok(false)
    );
    let narrow = self::leaf("b");
    rows.fill_leaf(&narrow, &one, ColumnMut::F64(&mut big))
        .unwrap();
    assert_eq!(big[0].to_bits(), atlas_math::one_nan_bits(f64::NAN));
    assert_eq!(
        rows.store_leaf(&narrow, &one, ColumnRef::F64(&big), &[]),
        Ok(false)
    );
    assert_eq!(rows[0].b.to_bits(), 0xffc0_0077);
    assert_eq!(rows[0].a.to_bits(), odd.to_bits());
}

/// Stores `values` in rows of zeros and gives what it said and whether a row changed.
fn refused(
    path: &str,
    values: ColumnRef<'_>,
    left_out: &[usize],
) -> (Result<bool, LeafError>, bool) {
    let leaf = leaf(path);
    let mut rows = vec![Every::default(); values.len()];
    let whole = RowSet::Range(0..values.len());
    let said = rows.store_leaf(&leaf, &whole, values, left_out);
    (said, rows.iter().any(|row| *row != Every::default()))
}

#[test]
fn a_value_out_of_range_names_its_row() {
    // Past the first block, so that a store block by block would have changed something.
    let mut values = vec![1_i64; 400];
    values[333] = 128;
    let at = |place| Err(LeafError::DoesNotFit { place });
    assert_eq!(refused("c", ColumnRef::I64(&values), &[]), (at(333), false));
    values[333] = -129;
    assert_eq!(refused("c", ColumnRef::I64(&values), &[]), (at(333), false));
    // The row left out is not looked at, and the others are stored.
    let (said, changed) = refused("c", ColumnRef::I64(&values), &[333]);
    assert_eq!((said, changed), (Ok(true), true));

    // Every edge of every kind of whole number.
    let edges: [(&str, i128, i128); 10] = [
        ("c", i8::MIN.into(), i8::MAX.into()),
        ("d", i16::MIN.into(), i16::MAX.into()),
        ("e", i32::MIN.into(), i32::MAX.into()),
        ("f", i64::MIN.into(), i64::MAX.into()),
        ("g", 0, u8::MAX.into()),
        ("h", 0, u16::MAX.into()),
        ("i", 0, u32::MAX.into()),
        ("j", 0, u64::MAX.into()),
        ("k", i64::MIN.into(), i64::MAX.into()),
        ("l", 0, u64::MAX.into()),
    ];
    for (path, low, high) in edges {
        for value in [low - 1, low, high, high + 1] {
            let fits = (low..=high).contains(&value);
            let mut said = Vec::new();
            if let Ok(v) = i64::try_from(value) {
                said.push(refused(path, ColumnRef::I64(&[v]), &[]));
            }
            if let Ok(v) = u64::try_from(value) {
                said.push(refused(path, ColumnRef::U64(&[v]), &[]));
            }
            if let Ok(v) = i32::try_from(value) {
                said.push(refused(path, ColumnRef::I32(&[v]), &[]));
            }
            if let Ok(v) = u32::try_from(value) {
                said.push(refused(path, ColumnRef::U32(&[v]), &[]));
            }
            if let Ok(v) = u8::try_from(value) {
                said.push(refused(path, ColumnRef::U8(&[v]), &[]));
            }
            for (said, changed) in said {
                let expected = if fits { Ok(value != 0) } else { at(0) };
                assert_eq!(
                    (said, changed),
                    (expected, fits && value != 0),
                    "{path} {value}"
                );
            }
        }
    }

    // A yes or no is 0 or 1.
    assert_eq!(
        refused("m", ColumnRef::U8(&[0, 1, 1]), &[]),
        (Ok(true), true)
    );
    assert_eq!(refused("m", ColumnRef::U8(&[0, 1, 7]), &[]), (at(2), false));
    // A number too large for the smaller real, and an infinite one that is what it says.
    assert_eq!(
        refused("b", ColumnRef::F64(&[1.0, 1.0e39]), &[]),
        (at(1), false)
    );
    assert_eq!(
        refused("b", ColumnRef::F64(&[f64::INFINITY]), &[]),
        (Ok(true), true)
    );
}

#[test]
fn a_leaf_that_a_column_cannot_say_names_its_row() {
    let mut rows = vec![Every::default(); 5];
    rows[3].f = i64::from(i32::MAX) + 1;
    rows[2].a = 1.0e39;
    rows[4].d = -1;
    let whole = RowSet::Range(0..5);
    let at = |place| Err(LeafError::DoesNotFit { place });
    let mut ints = [0_i32; 5];
    assert_eq!(
        rows.fill_leaf(&leaf("f"), &whole, ColumnMut::I32(&mut ints)),
        at(3)
    );
    let mut small = [0.0_f32; 5];
    assert_eq!(
        rows.fill_leaf(&leaf("a"), &whole, ColumnMut::F32(&mut small)),
        at(2)
    );
    let mut bytes = [0_u8; 5];
    assert_eq!(
        rows.fill_leaf(&leaf("d"), &whole, ColumnMut::U8(&mut bytes)),
        at(4)
    );
    let list = [4, 0];
    let mut two = [0_u32; 2];
    let some = RowSet::List(&list);
    assert_eq!(
        rows.fill_leaf(&leaf("d"), &some, ColumnMut::U32(&mut two)),
        at(0)
    );
}

#[test]
fn a_column_of_another_kind_length_or_row_is_refused() {
    let mut rows = vec![Every::default(); 4];
    let kinds = [
        ("a", LeafKind::F64),
        ("m", LeafKind::Bool),
        ("e", LeafKind::I32),
    ];
    for (path, kind) in kinds {
        let leaf = leaf(path);
        let wrong = Err(LeafError::OtherKind { leaf: kind });
        let whole = RowSet::Range(0..4);
        let mut ints = [0_i64; 4];
        let mut reals = [0.0_f64; 4];
        let mut smalls = [0.0_f32; 4];
        if kind != LeafKind::I32 {
            assert_eq!(
                rows.fill_leaf(&leaf, &whole, ColumnMut::I64(&mut ints)),
                wrong
            );
            let stored = rows.store_leaf(&leaf, &whole, ColumnRef::I64(&ints), &[]);
            assert_eq!(stored.map(|_| ()), wrong);
        }
        if kind != LeafKind::F64 {
            assert_eq!(
                rows.fill_leaf(&leaf, &whole, ColumnMut::F64(&mut reals)),
                wrong
            );
            assert_eq!(
                rows.fill_leaf(&leaf, &whole, ColumnMut::F32(&mut smalls)),
                wrong
            );
        }
    }
    let leaf = leaf("a");
    let mut three = [1.0; 3];
    let length = LeafError::Length { rows: 4, values: 3 };
    let whole = RowSet::Range(0..4);
    assert_eq!(
        rows.fill_leaf(&leaf, &whole, ColumnMut::F64(&mut three)),
        Err(length)
    );
    assert_eq!(
        rows.store_leaf(&leaf, &whole, ColumnRef::F64(&three), &[]),
        Err(length)
    );

    // Past the end of the rows: nothing is stored, not even in the rows that are there.
    let past = [
        (RowSet::Range(2..5), 2),
        (RowSet::Range(usize::MAX - 3..usize::MAX), 0),
        (RowSet::List(&[0, 4, 1]), 1),
    ];
    for (set, place) in past {
        let missing = LeafError::NoRow { place };
        assert_eq!(
            rows.fill_leaf(&leaf, &set, ColumnMut::F64(&mut three)),
            Err(missing)
        );
        assert_eq!(
            rows.store_leaf(&leaf, &set, ColumnRef::F64(&[5.0; 3]), &[]),
            Err(missing)
        );
    }
    assert!(rows.iter().all(|row| *row == Every::default()));
    // The places left out come in order, inside the column or not.
    let store = |rows: &mut Vec<Every>, out: &[usize]| {
        rows.store_leaf(&leaf, &RowSet::Range(0..4), ColumnRef::F64(&[5.0; 4]), out)
    };
    assert_eq!(store(&mut rows, &[2, 1]), Err(LeafError::LeftOutOrder));
    assert!(rows.iter().all(|row| *row == Every::default()));
    assert_eq!(store(&mut rows, &[1, 1, 9]), Ok(true));
    assert_eq!(
        rows.iter().map(|r| r.a).collect::<Vec<_>>(),
        [5.0, 0.0, 5.0, 5.0]
    );

    // A leaf of another type, whose path leads to nothing here.
    let foreign = leaf_of::<Six>("v.v.v.at.x");
    let one = RowSet::Range(0..1);
    let mut value = [0.0];
    let missing = LeafError::NoRow { place: 0 };
    assert_eq!(
        rows.fill_leaf(&foreign, &one, ColumnMut::F64(&mut value)),
        Err(missing)
    );
    assert_eq!(
        rows.store_leaf(&foreign, &one, ColumnRef::F64(&value), &[]),
        Err(missing)
    );
}

#[test]
fn a_leaf_deeper_than_the_loops_is_the_same() {
    let leaf = leaf_of::<Six>("v.v.v.at.x");
    let mut rows = vec![Six::default(); 3];
    let whole = RowSet::Range(0..3);
    let values = [1.5, 2.5, 3.5];
    assert_eq!(
        rows.store_leaf(&leaf, &whole, ColumnRef::F64(&values), &[]),
        Ok(true)
    );
    let mut back = [0.0; 3];
    rows.fill_leaf(&leaf, &whole, ColumnMut::F64(&mut back))
        .unwrap();
    assert_eq!((back, rows[2].v.v.v.at.x as f64), (values, 3.5));
}

#[test]
fn a_refusal_says_what_is_wrong() {
    let error: atlas_core::AtlasError = LeafError::DoesNotFit { place: 12 }.into();
    assert!(matches!(&error, atlas_core::AtlasError::InvalidArgument(text) if text.contains("12")));
    let said = LeafError::OtherKind {
        leaf: LeafKind::Bool,
    }
    .to_string();
    assert!(said.contains("bool"), "{said}");
}

/// Rows that say only what a trait object must: what a column gets from the trait itself.
struct Plain(Vec<Every>);

impl ComponentRows for Plain {
    fn count(&self) -> usize {
        self.0.len()
    }

    fn bits(&self, row: usize, path: &[usize]) -> Option<u64> {
        self.0.bits(row, path)
    }

    fn write_bits(&mut self, row: usize, path: &[usize], bits: u64) -> Option<bool> {
        self.0.write_bits(row, path, bits)
    }

    fn row(&self, row: usize) -> Option<&dyn crate::Reflect> {
        self.0.row(row)
    }

    fn row_mut(&mut self, row: usize) -> Option<&mut dyn crate::Reflect> {
        self.0.row_mut(row)
    }
}

#[test]
fn rows_of_another_kind_fill_and_store_as_a_column_does() {
    let leaf = leaf("inner.tint.g");
    let list = [5, 0, 299, 7];
    for set in [RowSet::Range(3..280), RowSet::List(&list)] {
        let (column, other) = (rows_of(300, 1), rows_of(300, 2));
        let mut values = vec![0.0_f32; set.len()];
        other
            .fill_leaf(&leaf, &set, ColumnMut::F32(&mut values))
            .unwrap();
        let mut plain = Plain(column.clone());
        let mut same = vec![0.0_f32; set.len()];
        let rows: &mut dyn ComponentRows = &mut plain;
        let mut column = column;
        for _ in 0..2 {
            let expected = column.store_leaf(&leaf, &set, ColumnRef::F32(&values), &[1]);
            assert_eq!(
                rows.store_leaf(&leaf, &set, ColumnRef::F32(&values), &[1]),
                expected
            );
        }
        rows.fill_leaf(&leaf, &set, ColumnMut::F32(&mut same))
            .unwrap();
        values.clear();
        values.resize(set.len(), 0.0);
        column
            .fill_leaf(&leaf, &set, ColumnMut::F32(&mut values))
            .unwrap();
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&same), bits(&values));
        assert_eq!(
            rows.row(2).map(crate::Reflect::to_value),
            Some(crate::Reflect::to_value(&column[2]))
        );
        let past = rows.store_leaf(
            &leaf,
            &RowSet::Range(299..301),
            ColumnRef::F32(&[0.0; 2]),
            &[],
        );
        assert_eq!(past, Err(LeafError::NoRow { place: 1 }));
    }
    // The loop of each leaf is the one that asks every row for its bits.
    let source = rows_of(300, 9);
    for (path, _) in LEAVES {
        let leaf = self::leaf(path);
        for set in [RowSet::Range(3..280), RowSet::List(&list)] {
            let (mut fast, mut slow) = (rows_of(300, 4), Plain(rows_of(300, 4)));
            let (mut a, mut b) = (vec![0; set.len()], vec![0; set.len()]);
            assert!(source.fill_bits(&set, leaf.path(), &mut a));
            assert!(Plain(source.clone()).fill_bits(&set, leaf.path(), &mut b));
            assert_eq!(a, b, "{path}");
            for changed in [None, Some(false)] {
                let said = fast.store_bits(&set, leaf.path(), &a);
                assert_eq!(slow.store_bits(&set, leaf.path(), &a), said, "{path}");
                assert!(
                    said.is_some() && (changed.is_none() || said == changed),
                    "{path}"
                );
            }
            assert_eq!(bits_of(&fast, &leaf), bits_of(&slow.0, &leaf), "{path}");
        }
    }
    let mut out = [0; 2];
    let path = [0, 0];
    let mut plain = Plain(rows_of(1, 3));
    assert!(!plain.fill_bits(&RowSet::Range(0..2), &path, &mut out));
    assert_eq!(
        plain.store_bits(&RowSet::List(&[0, 9]), leaf.path(), &[1, 1]),
        None
    );
}

/// Rows of which some have no number at all.
struct Holes(Vec<Option<u64>>);

impl ComponentRows for Holes {
    fn count(&self) -> usize {
        self.0.len()
    }

    fn bits(&self, row: usize, _: &[usize]) -> Option<u64> {
        *self.0.get(row)?
    }

    fn write_bits(&mut self, row: usize, _: &[usize], bits: u64) -> Option<bool> {
        let held = self.0.get_mut(row)?.as_mut()?;
        Some(std::mem::replace(held, bits) != bits)
    }

    fn row(&self, _: usize) -> Option<&dyn crate::Reflect> {
        None
    }

    fn row_mut(&mut self, _: usize) -> Option<&mut dyn crate::Reflect> {
        None
    }
}

#[test]
fn a_row_without_the_number_is_named_past_the_first_block() {
    let leaf = leaf("a");
    let mut holes = Holes(vec![Some(0); 600]);
    holes.0[303] = None;
    holes.0[500] = None;
    let rows: &mut dyn ComponentRows = &mut holes;
    let missing = LeafError::NoRow { place: 300 };
    let set = RowSet::Range(3..600);
    let mut out = vec![0.0; 597];
    assert_eq!(
        rows.fill_leaf(&leaf, &set, ColumnMut::F64(&mut out)),
        Err(missing)
    );
    let stored = rows.store_leaf(&leaf, &set, ColumnRef::F64(&out), &[]);
    assert_eq!(stored, Err(missing));
    let small = vec![0.0; 597];
    let other = rows.store_leaf(&leaf, &set, ColumnRef::F32(&small), &[]);
    assert_eq!(other, Err(missing));
}

#[test]
fn a_leaf_says_what_it_takes_without_a_column() {
    let leaf = leaf("c");
    assert_eq!(leaf.takes(ColumnRef::I32(&[1, -128, 127]), &[]), Ok(()));
    let wrong = Err(LeafError::DoesNotFit { place: 2 });
    assert_eq!(leaf.takes(ColumnRef::I32(&[1, 300, 128]), &[1]), wrong);
    assert_eq!(leaf.takes(ColumnRef::I32(&[1, 300, 128]), &[1, 2]), Ok(()));
    let other = Err(LeafError::OtherKind { leaf: LeafKind::I8 });
    assert_eq!(leaf.takes(ColumnRef::F32(&[1.0]), &[]), other);
    assert_eq!(
        leaf.takes(ColumnRef::U8(&[1]), &[3, 2]),
        Err(LeafError::LeftOutOrder)
    );
    assert!(ColumnRef::U8(&[]).is_empty() && !ColumnRef::I64(&[1]).is_empty());
    assert!(ColumnMut::U8(&mut []).is_empty() && !ColumnMut::U64(&mut [1]).is_empty());
    assert!(RowSet::Range(4..4).is_empty() && !RowSet::List(&[0]).is_empty());
}
