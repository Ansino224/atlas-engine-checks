//! Tests of the list that changes the lifetime of its items and keeps its block.

use std::cell::Cell;

use super::recycle;

#[test]
fn a_recycled_list_keeps_its_block() {
    let mut kept: Vec<&'static u64> = Vec::with_capacity(100);
    let block = (kept.as_ptr() as usize, kept.capacity());
    for round in 0..3 {
        let values = [round; 90];
        let mut list: Vec<&u64> = recycle(kept);
        assert!(list.is_empty());
        list.extend(&values);
        assert_eq!(list.iter().copied().sum::<u64>(), 90 * round);
        kept = recycle(list);
        assert!(kept.is_empty(), "nothing of a round is in the next");
        assert_eq!((kept.as_ptr() as usize, kept.capacity()), block);
    }
}

#[test]
fn a_recycled_list_drops_what_was_in_it_once() {
    struct Counted<'a>(&'a Cell<u32>);
    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    let drops = Cell::new(0);
    let list: Vec<Counted<'_>> = recycle(vec![Counted(&drops), Counted(&drops)]);
    assert_eq!((list.len(), drops.get()), (0, 2));
}
