//! Whole leaves of a column of components in and out of a dense slice (SRT-21): the numbers of
//! one field (`translation.x`) of many rows, one after another, as a compiled script or the C
//! interface works on them.
//!
//! The bits are those [`ComponentRows::bits`] gives and [`ComponentRows::write_bits`] stores, row
//! by row. The path to the field is walked once for a block and not once for each row: `reflect!`
//! makes a loop for each leaf (`Reflect::at_leaf`). The loops move blocks of bits, so a leaf has
//! the same two whatever the slices are; what the bits are, and what fits, is decided on the
//! block.

use std::any::TypeId;
use std::fmt;
use std::ops::Range;

use atlas_core::AtlasError;
use atlas_math::{one_nan_bits, one_nan_bits_f32};

use crate::reflect::LeafLoop;
use crate::registry::ComponentRows;
use crate::{Reflect, TypeRegistration};

/// Rows moved at once: their bits wait on the stack.
const BLOCK: usize = 256; // fixed: 2 KB, a small part of the fastest cache

/// The type of the number or `bool` a [`Leaf`] is. An `isize` or `usize` is the one of 64 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LeafKind {
    /// `f64`.
    F64,
    /// `f32`.
    F32,
    /// `i8`.
    I8,
    /// `i16`.
    I16,
    /// `i32`.
    I32,
    /// `i64`.
    I64,
    /// `u8`.
    U8,
    /// `u16`.
    U16,
    /// `u32`.
    U32,
    /// `u64`.
    U64,
    /// `bool`.
    Bool,
}

impl LeafKind {
    /// The kind of the Rust type `of`; `None` for one that is not a leaf.
    fn of(of: TypeId) -> Option<Self> {
        let kinds = [
            (TypeId::of::<f64>(), Self::F64),
            (TypeId::of::<f32>(), Self::F32),
            (TypeId::of::<i8>(), Self::I8),
            (TypeId::of::<i16>(), Self::I16),
            (TypeId::of::<i32>(), Self::I32),
            (TypeId::of::<i64>(), Self::I64),
            (TypeId::of::<isize>(), Self::I64),
            (TypeId::of::<u8>(), Self::U8),
            (TypeId::of::<u16>(), Self::U16),
            (TypeId::of::<u32>(), Self::U32),
            (TypeId::of::<u64>(), Self::U64),
            (TypeId::of::<usize>(), Self::U64),
            (TypeId::of::<bool>(), Self::Bool),
        ];
        kinds
            .iter()
            .find(|(id, _)| *id == of)
            .map(|(_, kind)| *kind)
    }

    /// Its name in Rust.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::F64 => "f64",
            Self::F32 => "f32",
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::Bool => "bool",
        }
    }
}

/// `$body` with the slice that `$column`, a `$of`, is.
macro_rules! numbers {
    ($of:ident, $column:expr, $numbers:ident => $body:expr) => {
        match $column {
            $of::F64($numbers) => $body,
            $of::F32($numbers) => $body,
            $of::I32($numbers) => $body,
            $of::U32($numbers) => $body,
            $of::I64($numbers) => $body,
            $of::U64($numbers) => $body,
            $of::U8($numbers) => $body,
        }
    };
}

/// A number or `bool` of a component, found once by the names that lead to it
/// ([`TypeRegistration::leaf`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leaf {
    path: Vec<usize>,
    kind: LeafKind,
}

impl Leaf {
    /// Its path, as [`Reflect::bits`] takes it.
    #[must_use]
    pub fn path(&self) -> &[usize] {
        &self.path
    }

    /// Its type.
    #[must_use]
    pub const fn kind(&self) -> LeafKind {
        self.kind
    }

    /// Whether it can hold every one of `values` but for the places `left_out` (in order): what
    /// a store asks first, for who has several leaves to store or none.
    ///
    /// # Errors
    /// The first value that does not fit, a slice of another kind, and `left_out` out of order.
    pub fn takes(&self, values: ColumnRef<'_>, left_out: &[usize]) -> Result<(), LeafError> {
        numbers!(ColumnRef, values, values => takes(self, values, left_out))
    }
}

impl TypeRegistration {
    /// The leaf the field names `steps` lead to; `None` where
    /// [`bits_path`](Self::bits_path) finds none.
    #[must_use]
    pub fn leaf(&self, steps: &[impl AsRef<str>]) -> Option<Leaf> {
        let (path, of) = self.bits_path(steps)?;
        let kind = LeafKind::of(of)?;
        Some(Leaf { path, kind })
    }
}

/// The rows of a column that a dense slice stands for, in its order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowSet<'a> {
    /// Rows that follow each other.
    Range(Range<usize>),
    /// These rows, in any order.
    List(&'a [usize]),
}

impl RowSet<'_> {
    /// How many rows it has.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Range(rows) => rows.len(),
            Self::List(rows) => rows.len(),
        }
    }

    /// Whether it has no row.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Its rows, in order.
    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        let (range, list) = match self {
            Self::Range(rows) => (rows.clone(), &[][..]),
            Self::List(rows) => (0..0, *rows),
        };
        range.chain(list.iter().copied())
    }

    /// The rows at the places `places`, which are inside it.
    fn part(&self, places: Range<usize>) -> RowSet<'_> {
        match self {
            Self::Range(rows) => RowSet::Range(rows.start + places.start..rows.start + places.end),
            Self::List(rows) => RowSet::List(rows.get(places).unwrap_or_default()),
        }
    }

    /// The first place whose row a column of `rows` rows does not have.
    fn past(&self, rows: usize) -> Option<usize> {
        match self {
            Self::Range(range) if range.is_empty() || range.end <= rows => None,
            Self::Range(range) => Some(rows.saturating_sub(range.start)),
            Self::List(list) => list.iter().position(|row| *row >= rows),
        }
    }
}

/// Where `fill_leaf` puts the numbers. A real number goes into either real, a
/// whole one into any whole one it fits in, a `bool` into bytes as 0 or 1.
#[derive(Debug)]
#[expect(missing_docs, reason = "each is the slice its name says")]
pub enum ColumnMut<'a> {
    F64(&'a mut [f64]),
    F32(&'a mut [f32]),
    I32(&'a mut [i32]),
    U32(&'a mut [u32]),
    I64(&'a mut [i64]),
    U64(&'a mut [u64]),
    U8(&'a mut [u8]),
}

/// The numbers `store_leaf` stores, converted as a [`ColumnMut`] is.
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "each is the slice its name says")]
pub enum ColumnRef<'a> {
    F64(&'a [f64]),
    F32(&'a [f32]),
    I32(&'a [i32]),
    U32(&'a [u32]),
    I64(&'a [i64]),
    U64(&'a [u64]),
    U8(&'a [u8]),
}

impl ColumnMut<'_> {
    /// How many numbers it has.
    #[must_use]
    pub const fn len(&self) -> usize {
        numbers!(ColumnMut, self, values => values.len())
    }

    /// Whether it has no number.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl ColumnRef<'_> {
    /// How many numbers it has.
    #[must_use]
    pub const fn len(&self) -> usize {
        numbers!(ColumnRef, self, values => values.len())
    }

    /// Whether it has no number.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Why a leaf did not go into a dense slice, or back. A `place` is one of the slice, from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafError {
    /// The value at this place does not fit in the type it was going to.
    DoesNotFit {
        /// Its place.
        place: usize,
    },
    /// The column has no such row, or its component no such leaf.
    NoRow {
        /// The place of the first of them.
        place: usize,
    },
    /// The slice is of another kind of value: whole numbers for a real one, or a `bool`.
    OtherKind {
        /// What the leaf is.
        leaf: LeafKind,
    },
    /// The slice has not one value for each row.
    Length {
        /// The rows asked for.
        rows: usize,
        /// The values of the slice.
        values: usize,
    },
    /// The places to leave out do not come in order.
    LeftOutOrder,
}

impl fmt::Display for LeafError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DoesNotFit { place } => {
                write!(f, "the value at {place} does not fit in the other type")
            }
            Self::NoRow { place } => write!(f, "there is no such value for the row at {place}"),
            Self::OtherKind { leaf } => {
                write!(f, "a `{}` does not go with these values", leaf.name())
            }
            Self::Length { rows, values } => write!(f, "{values} values for {rows} rows"),
            Self::LeftOutOrder => f.write_str("the places to leave out are not in order"),
        }
    }
}

impl std::error::Error for LeafError {}

impl From<LeafError> for AtlasError {
    fn from(error: LeafError) -> Self {
        Self::InvalidArgument(error.to_string())
    }
}

/// The loop of [`fill_bits`].
struct Fill<'a, T> {
    column: &'a [T],
    rows: &'a RowSet<'a>,
    out: &'a mut [u64],
}

impl<T> LeafLoop<T> for Fill<'_, T> {
    type Out = bool;

    #[inline]
    fn run(
        self,
        read: impl Fn(&T) -> Option<u64>,
        _: impl Fn(&mut T, u64) -> Option<bool>,
    ) -> bool {
        let mut all = true;
        let mut put = |slot: &mut u64, bits: Option<u64>| {
            all &= bits.is_some();
            *slot = bits.unwrap_or_default();
        };
        match self.rows {
            RowSet::Range(range) => {
                let Some(rows) = self.column.get(range.clone()) else {
                    return false;
                };
                for (slot, row) in self.out.iter_mut().zip(rows) {
                    put(slot, read(row));
                }
            }
            RowSet::List(list) => {
                for (slot, row) in self.out.iter_mut().zip(*list) {
                    put(slot, self.column.get(*row).and_then(&read));
                }
            }
        }
        all
    }
}

/// [`ComponentRows::fill_bits`] of a column of `T`.
pub(crate) fn fill_bits<T: Reflect>(
    column: &[T],
    rows: &RowSet<'_>,
    path: &[usize],
    out: &mut [u64],
) -> bool {
    T::at_leaf(path, |row: &T| row, |row| row, Fill { column, rows, out })
}

/// The loop of [`store_bits`].
struct Store<'a, T> {
    column: &'a mut [T],
    rows: &'a RowSet<'a>,
    bits: &'a [u64],
}

impl<T> LeafLoop<T> for Store<'_, T> {
    type Out = Option<bool>;

    #[inline]
    fn run(
        self,
        _: impl Fn(&T) -> Option<u64>,
        write: impl Fn(&mut T, u64) -> Option<bool>,
    ) -> Option<bool> {
        let (mut all, mut changed) = (true, false);
        let mut said = |said: Option<bool>| {
            all &= said.is_some();
            changed |= said == Some(true);
        };
        match self.rows {
            RowSet::Range(range) => {
                let rows = self.column.get_mut(range.clone())?;
                for (row, bits) in rows.iter_mut().zip(self.bits) {
                    said(write(row, *bits));
                }
            }
            RowSet::List(list) => {
                for (row, bits) in list.iter().zip(self.bits) {
                    let row = self.column.get_mut(*row);
                    said(row.and_then(|row| write(row, *bits)));
                }
            }
        }
        all.then_some(changed)
    }
}

/// [`ComponentRows::store_bits`] of a column of `T`.
pub(crate) fn store_bits<T: Reflect>(
    column: &mut [T],
    rows: &RowSet<'_>,
    path: &[usize],
    bits: &[u64],
) -> Option<bool> {
    T::at_leaf(path, |row: &T| row, |row| row, Store { column, rows, bits })
}

/// The type of a dense slice: how a value of a component becomes one of it, and back. `None`
/// where it does not fit.
trait Cell: Copy + Default {
    /// Whether it is a real number.
    const REAL: bool;
    fn of_real(value: f64) -> Option<Self>;
    fn of_small(value: f32) -> Option<Self>;
    fn of_int(value: i64) -> Option<Self>;
    fn of_uint(value: u64) -> Option<Self>;
    fn real(self) -> Option<f64>;
    fn small(self) -> Option<f32>;
    fn int(self) -> Option<i64>;
    fn uint(self) -> Option<u64>;
}

/// A number as the smaller real, unless that makes an infinite one of it. A `NaN` becomes the
/// one of the type: what a conversion leaves of its bits is not the same on every machine.
#[inline]
fn narrowed(value: f64) -> Option<f32> {
    let small = value as f32;
    (small.is_finite() || !value.is_finite()).then(|| f32::from_bits(one_nan_bits_f32(small)))
}

/// A number as the larger real, with the one `NaN` as in [`narrowed`].
#[inline]
fn widened(value: f32) -> f64 {
    f64::from_bits(one_nan_bits(f64::from(value)))
}

macro_rules! real_cell {
    ($t:ty, $of_real:expr, $of_small:expr, $real:expr, $small:expr) => {
        impl Cell for $t {
            const REAL: bool = true; // fixed: what the type is
            #[inline]
            fn of_real(value: f64) -> Option<Self> {
                $of_real(value)
            }
            #[inline]
            fn of_small(value: f32) -> Option<Self> {
                $of_small(value)
            }
            #[inline]
            fn of_int(_: i64) -> Option<Self> {
                None
            }
            #[inline]
            fn of_uint(_: u64) -> Option<Self> {
                None
            }
            #[inline]
            fn real(self) -> Option<f64> {
                $real(self)
            }
            #[inline]
            fn small(self) -> Option<f32> {
                $small(self)
            }
            #[inline]
            fn int(self) -> Option<i64> {
                None
            }
            #[inline]
            fn uint(self) -> Option<u64> {
                None
            }
        }
    };
}
real_cell!(f64, Some, |v| Some(widened(v)), Some, narrowed);
real_cell!(f32, narrowed, Some, |v| Some(widened(v)), Some);

macro_rules! whole_cells {
    ($($t:ty),+) => {$(
        impl Cell for $t {
            const REAL: bool = false; // fixed: what the type is
            #[inline]
            fn of_real(_: f64) -> Option<Self> {
                None
            }
            #[inline]
            fn of_small(_: f32) -> Option<Self> {
                None
            }
            #[inline]
            fn of_int(value: i64) -> Option<Self> {
                Self::try_from(value).ok()
            }
            #[inline]
            fn of_uint(value: u64) -> Option<Self> {
                Self::try_from(value).ok()
            }
            #[inline]
            fn real(self) -> Option<f64> {
                None
            }
            #[inline]
            fn small(self) -> Option<f32> {
                None
            }
            #[inline]
            fn int(self) -> Option<i64> {
                i64::try_from(self).ok()
            }
            #[inline]
            fn uint(self) -> Option<u64> {
                u64::try_from(self).ok()
            }
        }
    )+};
}
whole_cells!(i32, u32, i64, u64, u8);

/// What the bits of a leaf become in a slice of `S`, and back: a pair of functions for each kind
/// of leaf, so the loops know both.
macro_rules! by_kind {
    ($kind:expr, $s:ty, |$load:ident, $keep:ident| $body:expr) => {{
        macro_rules! whole {
            (signed $t:ty) => {{
                let $load = |bits: u64| <$s>::of_int(i64::from(bits.cast_signed() as $t));
                let $keep = |value: $s| {
                    let kept = <$t>::try_from(value.int()?).ok()?;
                    Some(u64::from(kept.cast_unsigned()))
                };
                $body
            }};
            ($t:ty) => {{
                let $load = |bits: u64| <$s>::of_uint(bits);
                let $keep = |value: $s| Some(u64::from(<$t>::try_from(value.uint()?).ok()?));
                $body
            }};
        }
        match $kind {
            LeafKind::F64 => {
                let $load = |bits: u64| <$s>::of_real(f64::from_bits(bits));
                let $keep = |value: $s| value.real().map(f64::to_bits);
                $body
            }
            LeafKind::F32 => {
                let $load = |bits: u64| <$s>::of_small(f32::from_bits(bits as u32));
                let $keep = |value: $s| value.small().map(|v| u64::from(v.to_bits()));
                $body
            }
            LeafKind::I8 => whole!(signed i8),
            LeafKind::I16 => whole!(signed i16),
            LeafKind::I32 => whole!(signed i32),
            LeafKind::I64 => whole!(signed i64),
            LeafKind::U8 => whole!(u8),
            LeafKind::U16 => whole!(u16),
            LeafKind::U32 => whole!(u32),
            LeafKind::U64 => whole!(u64),
            LeafKind::Bool => {
                let $load = |bits: u64| <$s>::of_uint(bits);
                let $keep = |value: $s| value.uint().filter(|v| *v <= 1);
                $body
            }
        }
    }};
}

/// Whether a leaf of `kind` goes with a slice of `S`: a `bool` with bytes alone.
fn goes_with<S: Cell>(kind: LeafKind) -> bool {
    match kind {
        LeafKind::F64 | LeafKind::F32 => S::REAL,
        LeafKind::Bool => size_of::<S>() == 1,
        _ => !S::REAL,
    }
}

/// Every value of `from` in its place of `into`, or the first place whose value does not fit.
#[inline]
fn turned<A: Copy, B>(
    from: &[A],
    into: &mut [B],
    turn: impl Fn(A) -> Option<B>,
) -> Result<(), usize> {
    let mut wrong = None;
    for (place, (slot, value)) in into.iter_mut().zip(from).enumerate() {
        match turn(*value) {
            Some(value) => *slot = value,
            None => {
                wrong.get_or_insert(place);
            }
        }
    }
    wrong.map_or(Ok(()), Err)
}

/// The blocks of `places`.
fn blocks(places: Range<usize>) -> impl Iterator<Item = Range<usize>> {
    let end = places.end;
    let block = move |start: usize| start..(start + BLOCK).min(end);
    places.step_by(BLOCK).map(block)
}

/// What both ways check before they touch a row.
fn check<S: Cell>(
    column: &dyn ComponentRows,
    leaf: &Leaf,
    rows: &RowSet<'_>,
    values: usize,
) -> Result<(), LeafError> {
    if !goes_with::<S>(leaf.kind) {
        return Err(LeafError::OtherKind { leaf: leaf.kind });
    }
    if rows.len() != values {
        let rows = rows.len();
        return Err(LeafError::Length { rows, values });
    }
    match rows.past(column.count()) {
        Some(place) => Err(LeafError::NoRow { place }),
        None => Ok(()),
    }
}

/// The place, in the whole slice, of the first row of `block` without the leaf at `path`.
#[cold]
fn missing(
    column: &dyn ComponentRows,
    rows: &RowSet<'_>,
    path: &[usize],
    block: Range<usize>,
) -> LeafError {
    let first = block.start;
    let has = |place: &usize| {
        let mut one = [0];
        column.fill_bits(&rows.part(*place..*place + 1), path, &mut one)
    };
    let place = block.clone().find(|place| !has(place)).unwrap_or(first);
    LeafError::NoRow { place }
}

fn fill<S: Cell>(
    column: &dyn ComponentRows,
    leaf: &Leaf,
    rows: &RowSet<'_>,
    out: &mut [S],
) -> Result<(), LeafError> {
    check::<S>(column, leaf, rows, out.len())?;
    let mut bits = [0; BLOCK];
    for (places, out) in blocks(0..out.len()).zip(out.chunks_mut(BLOCK)) {
        let bits = &mut bits[..out.len()];
        if !column.fill_bits(&rows.part(places.clone()), &leaf.path, bits) {
            return Err(missing(column, rows, &leaf.path, places));
        }
        by_kind!(leaf.kind, S, |load, _keep| turned(bits, out, load)).map_err(|place| {
            LeafError::DoesNotFit {
                place: places.start + place,
            }
        })?;
    }
    Ok(())
}

/// The places of `values` that are not in `left_out`, as ranges.
fn runs(values: usize, left_out: &[usize]) -> impl Iterator<Item = Range<usize>> + '_ {
    let ends = left_out.iter().map(move |out| (*out).min(values));
    let mut start = 0;
    ends.chain([values]).filter_map(move |end| {
        let run = start..end;
        start = end + 1;
        (!run.is_empty()).then_some(run)
    })
}

/// Whether the leaf can hold every value that is not left out.
fn takes<S: Cell>(leaf: &Leaf, values: &[S], left_out: &[usize]) -> Result<(), LeafError> {
    if !goes_with::<S>(leaf.kind) {
        return Err(LeafError::OtherKind { leaf: leaf.kind });
    }
    if !left_out.is_sorted() {
        return Err(LeafError::LeftOutOrder);
    }
    for run in runs(values.len(), left_out) {
        let of_run = &values[run.clone()];
        let wrong = by_kind!(leaf.kind, S, |_load, keep| {
            of_run.iter().position(|value| keep(*value).is_none())
        });
        if let Some(place) = wrong {
            let place = run.start + place;
            return Err(LeafError::DoesNotFit { place });
        }
    }
    Ok(())
}

fn store<S: Cell>(
    column: &mut dyn ComponentRows,
    leaf: &Leaf,
    rows: &RowSet<'_>,
    values: &[S],
    left_out: &[usize],
) -> Result<bool, LeafError> {
    check::<S>(column, leaf, rows, values.len())?;
    // All of them, before the first is stored.
    takes(leaf, values, left_out)?;
    // A real of the other size: the row whose value was not touched keeps the one it has, which
    // the slice may not be able to say.
    let converts = S::REAL && size_of::<S>() != if leaf.kind == LeafKind::F64 { 8 } else { 4 };
    let mut changed = false;
    let (mut bits, mut had) = ([0; BLOCK], [0; BLOCK]);
    for places in runs(values.len(), left_out).flat_map(blocks) {
        let values = &values[places.clone()];
        let part = rows.part(places.clone());
        let bits = &mut bits[..values.len()];
        // What does not fit was found above.
        let _ = by_kind!(leaf.kind, S, |_load, keep| turned(values, bits, keep));
        if converts {
            let had = &mut had[..values.len()];
            if !column.fill_bits(&part, &leaf.path, had) {
                return Err(missing(column, rows, &leaf.path, places));
            }
            by_kind!(leaf.kind, S, |load, _keep| {
                for ((bits, had), value) in bits.iter_mut().zip(had).zip(values) {
                    let as_filled = load(*had).and_then(S::real).map(f64::to_bits);
                    if as_filled == value.real().map(f64::to_bits) {
                        *bits = *had;
                    }
                }
            });
        }
        match column.store_bits(&part, &leaf.path, bits) {
            Some(now) => changed |= now,
            None => return Err(missing(column, rows, &leaf.path, places)),
        }
    }
    Ok(changed)
}

impl dyn ComponentRows + '_ {
    /// Puts the numbers of the leaf in `rows` into `out`, one after another. What `out` holds
    /// after a refusal means nothing.
    ///
    /// # Errors
    /// A slice of another kind of value or length, a row the column does not have, and a value
    /// that the type of the slice cannot hold.
    pub fn fill_leaf(
        &self,
        leaf: &Leaf,
        rows: &RowSet<'_>,
        out: ColumnMut<'_>,
    ) -> Result<(), LeafError> {
        numbers!(ColumnMut, out, out => fill(self, leaf, rows, out))
    }

    /// Stores `values` in the leaf in `rows`, but for the places `left_out` (in order), and says
    /// whether a row holds other bits now. A value that equals what [`fill_leaf`](Self::fill_leaf)
    /// would give leaves its row as it is.
    ///
    /// # Errors
    /// As [`fill_leaf`](Self::fill_leaf), for a value the leaf cannot hold; nothing is stored
    /// then.
    pub fn store_leaf(
        &mut self,
        leaf: &Leaf,
        rows: &RowSet<'_>,
        values: ColumnRef<'_>,
        left_out: &[usize],
    ) -> Result<bool, LeafError> {
        numbers!(ColumnRef, values, values => store(self, leaf, rows, values, left_out))
    }
}

#[cfg(test)]
#[path = "columns_tests.rs"]
mod tests;
