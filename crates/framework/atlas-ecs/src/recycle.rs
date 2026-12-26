//! A list kept for another use, when what it holds borrows something that will be gone by then.

/// Empties `list` and gives its room to a list of other items of the same size: the same type with
/// another lifetime. So a list of borrows can be kept between two uses, as one of `'static` items.
///
/// The standard library gives the same block back today, and does not promise it. If it stops, the
/// list asks for a new block and nothing else changes; `a_recycled_list_keeps_its_block` fails then.
#[must_use]
pub fn recycle<T, U>(mut list: Vec<T>) -> Vec<U> {
    const { assert!(size_of::<T>() == size_of::<U>() && align_of::<T>() == align_of::<U>()) }
    list.clear();
    list.into_iter().filter_map(|_| None).collect()
}

#[cfg(test)]
#[path = "recycle_tests.rs"]
mod tests;
