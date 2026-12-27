//! The dense columns of a batch: one for each number a script asks for, filled from the world and
//! stored back by safe code (languages-for-game-logic 3.2 and 3.7). A module only ever sees these
//! copies.

use atlas_math::{one_nan_bits, one_nan_bits_f32};
use atlas_reflect::{ColumnMut, ColumnRef};

use crate::sheet::LeafType;

/// Where a column starts in memory, in bytes: a line of the cache.
pub const ALIGN: usize = 64; // fixed: the alignment the interface promises

/// Numbers whose first one is at a multiple of [`ALIGN`].
#[derive(Debug)]
pub struct Aligned<T> {
    /// Longer than the numbers by a line of the cache, and never moved.
    room: Box<[T]>,
    start: usize,
    len: usize,
}

impl<T: Copy + Default> Aligned<T> {
    fn new(len: usize) -> Self {
        let spare = ALIGN / size_of::<T>();
        let room = vec![T::default(); len + spare].into_boxed_slice();
        // Past the spare room only where a pointer cannot say its address; then it is as it comes.
        let start = Some(room.as_ptr().align_offset(ALIGN)).filter(|start| *start <= spare);
        let start = start.unwrap_or_default();
        Self { room, start, len }
    }

    fn get(&self) -> &[T] {
        self.room
            .get(self.start..self.start + self.len)
            .unwrap_or_default()
    }

    fn get_mut(&mut self) -> &mut [T] {
        self.room
            .get_mut(self.start..self.start + self.len)
            .unwrap_or_default()
    }
}

/// The numbers of one leaf, a row of the batch each.
#[derive(Debug)]
#[expect(
    missing_docs,
    reason = "each is the type its name says; `U8` is a yes or no"
)]
pub enum Column {
    F64(Aligned<f64>),
    F32(Aligned<f32>),
    I32(Aligned<i32>),
    U32(Aligned<u32>),
    I64(Aligned<i64>),
    U64(Aligned<u64>),
    U8(Aligned<u8>),
}

/// `$body` with the numbers of `$column`, whatever their type.
macro_rules! numbers {
    ($column:expr, $numbers:ident => $body:expr) => {
        match $column {
            Column::F64($numbers) => $body,
            Column::F32($numbers) => $body,
            Column::I32($numbers) => $body,
            Column::U32($numbers) => $body,
            Column::I64($numbers) => $body,
            Column::U64($numbers) => $body,
            Column::U8($numbers) => $body,
        }
    };
}

impl Column {
    /// A column of `rows` numbers of the type `of`, all zero.
    #[must_use]
    pub fn new(of: LeafType, rows: usize) -> Self {
        match of {
            LeafType::F64 => Self::F64(Aligned::new(rows)),
            LeafType::F32 => Self::F32(Aligned::new(rows)),
            LeafType::I32 => Self::I32(Aligned::new(rows)),
            LeafType::U32 => Self::U32(Aligned::new(rows)),
            LeafType::I64 => Self::I64(Aligned::new(rows)),
            LeafType::U64 => Self::U64(Aligned::new(rows)),
            LeafType::Bool => Self::U8(Aligned::new(rows)),
        }
    }

    /// How many rows it holds.
    #[must_use]
    pub fn rows(&self) -> usize {
        numbers!(self, numbers => numbers.len)
    }

    /// The bytes of its memory.
    #[must_use]
    pub fn bytes(&self) -> usize {
        numbers!(self, numbers => size_of_val(&*numbers.room))
    }

    /// The numbers.
    #[must_use]
    pub fn get(&self) -> ColumnRef<'_> {
        match self {
            Self::F64(numbers) => ColumnRef::F64(numbers.get()),
            Self::F32(numbers) => ColumnRef::F32(numbers.get()),
            Self::I32(numbers) => ColumnRef::I32(numbers.get()),
            Self::U32(numbers) => ColumnRef::U32(numbers.get()),
            Self::I64(numbers) => ColumnRef::I64(numbers.get()),
            Self::U64(numbers) => ColumnRef::U64(numbers.get()),
            Self::U8(numbers) => ColumnRef::U8(numbers.get()),
        }
    }

    /// The numbers, to write to.
    pub fn get_mut(&mut self) -> ColumnMut<'_> {
        let rows = self.rows();
        self.first(rows)
    }

    /// The first `rows` numbers, to write to; all of them when it has fewer.
    pub fn first(&mut self, rows: usize) -> ColumnMut<'_> {
        fn cut<T>(numbers: &mut [T], rows: usize) -> &mut [T] {
            let rows = rows.min(numbers.len());
            &mut numbers[..rows]
        }
        match self {
            Self::F64(numbers) => ColumnMut::F64(cut(numbers.get_mut(), rows)),
            Self::F32(numbers) => ColumnMut::F32(cut(numbers.get_mut(), rows)),
            Self::I32(numbers) => ColumnMut::I32(cut(numbers.get_mut(), rows)),
            Self::U32(numbers) => ColumnMut::U32(cut(numbers.get_mut(), rows)),
            Self::I64(numbers) => ColumnMut::I64(cut(numbers.get_mut(), rows)),
            Self::U64(numbers) => ColumnMut::U64(cut(numbers.get_mut(), rows)),
            Self::U8(numbers) => ColumnMut::U8(cut(numbers.get_mut(), rows)),
        }
    }

    /// Gives every `NaN` of the first `rows` the one form scripts have: which one a calculation
    /// leaves is not the same on every machine.
    pub fn settle(&mut self, rows: usize) {
        match self.first(rows) {
            ColumnMut::F64(numbers) => {
                for x in numbers {
                    *x = f64::from_bits(one_nan_bits(*x));
                }
            }
            ColumnMut::F32(numbers) => {
                for x in numbers {
                    *x = f32::from_bits(one_nan_bits_f32(*x));
                }
            }
            _ => {}
        }
    }
}

/// The columns of a batch while a module holds them: what it has written so far.
pub trait Columns {
    /// The numbers of the column `at`; `None` past the last.
    fn column(&self, at: usize) -> Option<ColumnRef<'_>>;
}

impl Columns for [Column] {
    fn column(&self, at: usize) -> Option<ColumnRef<'_>> {
        self.get(at).map(Column::get)
    }
}

impl<T: Columns + ?Sized> Columns for &T {
    fn column(&self, at: usize) -> Option<ColumnRef<'_>> {
        (**self).column(at)
    }
}

/// The part `rows` of `column`; an empty one past its end.
#[must_use]
pub fn part(column: ColumnRef<'_>, rows: std::ops::Range<usize>) -> ColumnRef<'_> {
    match column {
        ColumnRef::F64(numbers) => ColumnRef::F64(numbers.get(rows).unwrap_or_default()),
        ColumnRef::F32(numbers) => ColumnRef::F32(numbers.get(rows).unwrap_or_default()),
        ColumnRef::I32(numbers) => ColumnRef::I32(numbers.get(rows).unwrap_or_default()),
        ColumnRef::U32(numbers) => ColumnRef::U32(numbers.get(rows).unwrap_or_default()),
        ColumnRef::I64(numbers) => ColumnRef::I64(numbers.get(rows).unwrap_or_default()),
        ColumnRef::U64(numbers) => ColumnRef::U64(numbers.get(rows).unwrap_or_default()),
        ColumnRef::U8(numbers) => ColumnRef::U8(numbers.get(rows).unwrap_or_default()),
    }
}

/// A copy of `column` with the one form of a `NaN` ([`Column::settle`]); `None` when it holds
/// none, which is to be stored as it is.
#[must_use]
pub fn settled(column: ColumnRef<'_>) -> Option<Settled> {
    match column {
        ColumnRef::F64(numbers) if numbers.iter().any(|x| x.is_nan()) => {
            let one = |x: &f64| f64::from_bits(one_nan_bits(*x));
            Some(Settled::F64(numbers.iter().map(one).collect()))
        }
        ColumnRef::F32(numbers) if numbers.iter().any(|x| x.is_nan()) => {
            let one = |x: &f32| f32::from_bits(one_nan_bits_f32(*x));
            Some(Settled::F32(numbers.iter().map(one).collect()))
        }
        _ => None,
    }
}

/// What [`settled`] gives.
#[derive(Clone, Debug)]
pub enum Settled {
    F64(Vec<f64>),
    F32(Vec<f32>),
}

impl Settled {
    /// The numbers.
    #[must_use]
    pub fn get(&self) -> ColumnRef<'_> {
        match self {
            Self::F64(numbers) => ColumnRef::F64(numbers),
            Self::F32(numbers) => ColumnRef::F32(numbers),
        }
    }
}

#[cfg(test)]
mod tests {
    use atlas_reflect::{ColumnMut, ColumnRef};

    use super::{part, settled, Column, Columns, ALIGN};
    use crate::sheet::LeafType;

    #[test]
    fn every_column_starts_on_a_line_of_the_cache_and_holds_its_rows() {
        for (name, of) in LeafType::ALL {
            for rows in [0, 1, 7, 256] {
                let mut column = Column::new(of, rows);
                let address = match column.get_mut() {
                    ColumnMut::F64(v) => v.as_ptr() as usize,
                    ColumnMut::F32(v) => v.as_ptr() as usize,
                    ColumnMut::I32(v) => v.as_ptr() as usize,
                    ColumnMut::U32(v) => v.as_ptr() as usize,
                    ColumnMut::I64(v) => v.as_ptr() as usize,
                    ColumnMut::U64(v) => v.as_ptr() as usize,
                    ColumnMut::U8(v) => v.as_ptr() as usize,
                };
                assert_eq!(address % ALIGN, 0, "{name} {rows}");
                assert_eq!((column.rows(), column.get().len()), (rows, rows), "{name}");
                assert!(column.bytes() >= rows);
            }
        }
    }

    #[test]
    fn a_nan_has_one_form_and_the_other_numbers_stay() {
        let odd = f64::from_bits(0xfff8_0000_0000_0077);
        let mut column = Column::new(LeafType::F64, 4);
        if let ColumnMut::F64(numbers) = column.get_mut() {
            numbers.copy_from_slice(&[odd, -0.0, odd, 2.0]);
        }
        let bits = |column: ColumnRef<'_>| match column {
            ColumnRef::F64(numbers) => numbers.iter().map(|x| x.to_bits()).collect(),
            _ => Vec::new(),
        };
        let one = atlas_math::one_nan_bits(f64::NAN);
        let all = [one, (-0.0_f64).to_bits(), one, 2.0_f64.to_bits()];
        assert_eq!(bits(settled(column.get()).unwrap().get()), all);
        assert!(settled(part(column.get(), 1..2)).is_none());
        column.settle(2);
        assert_eq!(bits(column.get())[2], odd.to_bits(), "past the rows");
        column.settle(4);
        assert_eq!(bits(column.get()), all);

        let mut small = Column::new(LeafType::F32, 1);
        if let ColumnMut::F32(numbers) = small.get_mut() {
            numbers[0] = f32::from_bits(0xffc0_0007);
        }
        assert!(settled(small.get()).is_some());
        small.settle(1);
        let ColumnRef::F32(numbers) = small.get() else {
            panic!("another type")
        };
        let one = atlas_math::one_nan_bits_f32(f32::NAN);
        assert_eq!(numbers[0].to_bits(), one);
        let columns = [column, small];
        assert_eq!(columns[..].column(1).unwrap().len(), 1);
        assert!(columns[..].column(2).is_none());
        assert_eq!(part(columns[0].get(), 3..9).len(), 0);
    }
}
