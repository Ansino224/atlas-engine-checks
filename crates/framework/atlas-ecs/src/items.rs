//! A short list with no memory of its own, for what a query asks of each of its components.

use std::ops::Deref;

/// The most components a query names (the largest tuple with a [`Query`](crate::Query)).
const MOST: usize = 6; // fixed: the tuples of `impl_query!`

/// One value for each component of a query, in its order. It reads as a slice.
#[derive(Clone, Copy, Debug)]
pub struct Items<T> {
    /// The places from `len` on repeat a value of the list.
    all: [T; MOST],
    len: usize,
}

impl<T: Copy> Items<T> {
    /// The list of these values, 1 to 6 (another number does not compile).
    #[must_use]
    pub fn new<const N: usize>(values: [T; N]) -> Self {
        const { assert!(N >= 1 && N <= MOST) }
        Self {
            all: std::array::from_fn(|i| values[i.min(N - 1)]),
            len: N,
        }
    }

    /// The list of what `f` gives for each value.
    pub(crate) fn map<U: Copy>(&self, f: impl Fn(T) -> U) -> Items<U> {
        Items {
            all: self.all.map(f),
            len: self.len,
        }
    }

    /// The list of what `f` gives for each value, or `None` when it gives none for one.
    pub(crate) fn try_map<U: Copy>(&self, f: impl Fn(T) -> Option<U>) -> Option<Items<U>> {
        let mut all = [f(self.all[0])?; MOST];
        for (out, value) in all.iter_mut().zip(self.iter()).skip(1) {
            *out = f(*value)?;
        }
        Some(Items { all, len: self.len })
    }
}

impl<T> Deref for Items<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.all[..self.len]
    }
}

#[cfg(test)]
#[path = "items_tests.rs"]
mod tests;
