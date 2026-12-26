//! Tests of `items`.

use super::Items;

#[test]
fn a_list_reads_as_the_values_it_was_given() {
    assert_eq!(*Items::new([7]), [7]);
    assert_eq!(*Items::new([1, 2, 3]), [1, 2, 3]);
    assert_eq!(*Items::new([1, 2, 3, 4, 5, 6]), [1, 2, 3, 4, 5, 6]);
    assert_eq!(*Items::new([1, 2, 3]).map(|i| i * 2), [2, 4, 6]);
}

#[test]
fn a_value_that_gives_nothing_gives_no_list() {
    let items = Items::new([1, 2, 3]);
    let but = |none: i32| items.try_map(|i| (i != none).then_some(i * 10));
    assert_eq!(but(9).as_deref(), Some([10, 20, 30].as_slice()));
    for none in [1, 2, 3] {
        assert!(but(none).is_none(), "{none}");
    }
}
