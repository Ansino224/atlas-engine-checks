//! The selection rules: replace, toggle, range from the anchor, and what a delete leaves.

use crate::selection::{Pick, Selection};

const ROWS: [&str; 5] = ["a", "b", "c", "d", "e"];

fn ids(s: &Selection) -> Vec<&str> {
    s.ids().iter().map(String::as_str).collect()
}

#[test]
fn a_click_replaces_and_sets_the_primary() {
    let mut s = Selection::default();
    s.click("b", Pick::Replace, &ROWS);
    s.click("d", Pick::Replace, &ROWS);
    assert_eq!(ids(&s), ["d"]);
    assert_eq!(s.primary(), Some("d"));
}

#[test]
fn shift_selects_the_rows_between_the_anchor_and_the_click_both_ways() {
    let mut s = Selection::default();
    s.click("b", Pick::Replace, &ROWS);
    s.click("d", Pick::Range, &ROWS);
    assert_eq!(ids(&s), ["b", "c", "d"]);
    assert_eq!(s.primary(), Some("d"));
    // The anchor stays: a second range from it goes the other way.
    s.click("a", Pick::Range, &ROWS);
    assert_eq!(ids(&s), ["a", "b"]);
    // A range onto the anchor itself is one row.
    s.click("b", Pick::Range, &ROWS);
    assert_eq!(ids(&s), ["b"]);
    // The whole list, first to last.
    s.click("a", Pick::Replace, &ROWS);
    s.click("e", Pick::Range, &ROWS);
    assert_eq!(ids(&s), ROWS);
}

#[test]
fn a_range_with_no_anchor_or_an_anchor_out_of_view_is_a_plain_click() {
    let mut s = Selection::default();
    s.click("c", Pick::Range, &ROWS);
    assert_eq!(ids(&s), ["c"]);
    s.click("c", Pick::Replace, &ROWS);
    s.click("e", Pick::Range, &["d", "e"]);
    assert_eq!(ids(&s), ["e"]);
}

#[test]
fn ctrl_toggles_one_row_and_moves_the_anchor() {
    let mut s = Selection::default();
    s.click("a", Pick::Replace, &ROWS);
    s.click("c", Pick::Toggle, &ROWS);
    assert_eq!(ids(&s), ["a", "c"]);
    assert_eq!(s.primary(), Some("c"));
    s.click("c", Pick::Toggle, &ROWS);
    assert_eq!(ids(&s), ["a"]);
    assert_eq!(s.primary(), Some("a"));
    // The anchor is the toggled row: a range starts there.
    s.click("e", Pick::Range, &ROWS);
    assert_eq!(ids(&s), ["c", "d", "e"]);
    s.click("a", Pick::Toggle, &ROWS);
    assert_eq!(ids(&s), ["c", "d", "e", "a"]);
    s.click("a", Pick::Toggle, &ROWS);
    assert!(!s.contains("a"));
    assert_eq!(s.primary(), Some("e"));
}

#[test]
fn removing_entities_drops_them_and_moves_the_primary() {
    let mut s = Selection::default();
    s.click("a", Pick::Replace, &ROWS);
    s.click("c", Pick::Range, &ROWS);
    assert!(s.retain(|id| id != "c"));
    assert_eq!(ids(&s), ["a", "b"]);
    assert_eq!(s.primary(), Some("b"));
    assert!(!s.retain(|_| true));
    assert!(s.retain(|_| false));
    assert_eq!(s.primary(), None);
    assert!(s.ids().is_empty());
    // The anchor followed: a range now is a plain click.
    s.click("d", Pick::Range, &ROWS);
    assert_eq!(ids(&s), ["d"]);
}
