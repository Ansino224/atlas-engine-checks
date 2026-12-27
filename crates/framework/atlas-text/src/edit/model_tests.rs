//! Every operation of the edit model on plain text, combining marks, joined emoji and mixed
//! direction text, the undo groups, the composition and the limits.

use super::test_support::{Ed, E_ACUTE, FAMILY, HEBREW};
use super::{Change, EditOp, Motion, DEFAULT_COALESCE_MS};
use crate::layout::Affinity;

const NONE: Change = Change {
    text: false,
    selection: false,
    preedit: false,
    truncated: false,
}; // fixed: the report of an operation that did nothing

fn text_and_selection() -> Change {
    Change {
        text: true,
        selection: true,
        ..NONE
    }
}

fn selection_only() -> Change {
    Change {
        selection: true,
        ..NONE
    }
}

fn ins(s: &str) -> EditOp {
    EditOp::Insert(s.to_owned())
}

#[test]
fn a_new_edit_has_the_caret_at_the_end_and_nothing_selected() {
    let e = Ed::new("abc");
    assert_eq!((e.text(), e.at(), e.edit.anchor()), ("abc", 3, 3));
    assert_eq!(e.edit.selection(), 3..3);
    assert_eq!(e.edit.selected_text(), "");
    assert!(!e.edit.has_undo() && !e.edit.has_redo());
    assert!(e.edit.preedit().is_none());
}

#[test]
fn insert_puts_text_at_the_caret_and_replaces_the_selection() {
    let mut e = Ed::new("abcd");
    e.caret_at(2);
    assert_eq!(e.op(ins("X")), text_and_selection());
    assert_eq!((e.text(), e.at()), ("abXcd", 3));
    e.select(1, 4);
    assert_eq!(e.edit.selected_text(), "bXc");
    assert_eq!(e.op(ins("yz")), text_and_selection());
    assert_eq!((e.text(), e.at(), e.edit.selection()), ("ayzd", 3, 3..3));
    assert_eq!(e.op(ins("")), NONE);
    // A selection made backwards is replaced the same way.
    e.select(3, 1);
    e.op(ins("-"));
    assert_eq!((e.text(), e.at()), ("a-d", 2));
}

#[test]
fn backspace_and_delete_remove_one_grapheme_cluster() {
    let mut e = Ed::new(&format!("a{E_ACUTE}"));
    assert_eq!(e.op(EditOp::DeleteBackward), text_and_selection());
    assert_eq!(e.text(), "a");
    let mut e = Ed::new(&format!("a{FAMILY}"));
    e.op(EditOp::DeleteBackward);
    assert_eq!((e.text(), e.at()), ("a", 1));
    e.op(EditOp::DeleteBackward);
    assert_eq!(e.op(EditOp::DeleteBackward), NONE);
    let mut e = Ed::new(&format!("{FAMILY}b{E_ACUTE}"));
    e.caret_at(0);
    let c = e.op(EditOp::DeleteForward);
    assert_eq!(
        (c.text, c.selection),
        (true, false),
        "the caret does not move"
    );
    assert_eq!(e.text(), format!("b{E_ACUTE}"));
    e.op(EditOp::DeleteForward);
    assert_eq!(e.text(), E_ACUTE);
    e.op(EditOp::DeleteForward);
    assert_eq!(e.op(EditOp::DeleteForward), NONE);
    // With a selection both remove the selection only.
    let mut e = Ed::new("abcd");
    e.select(1, 3);
    e.op(EditOp::DeleteBackward);
    assert_eq!((e.text(), e.at()), ("ad", 1));
    let mut e = Ed::new("abcd");
    e.select(3, 1);
    e.op(EditOp::DeleteForward);
    assert_eq!((e.text(), e.at()), ("ad", 1));
}

#[test]
fn word_deletion_goes_to_the_start_of_a_word() {
    let mut e = Ed::new("one two, three");
    e.op(EditOp::DeleteWordBackward);
    assert_eq!((e.text(), e.at()), ("one two, ", 9));
    e.op(EditOp::DeleteWordBackward);
    assert_eq!(e.text(), "one two");
    e.caret_at(0);
    e.op(EditOp::DeleteWordForward);
    assert_eq!((e.text(), e.at()), ("two", 0));
    e.op(EditOp::DeleteWordForward);
    assert_eq!(e.op(EditOp::DeleteWordForward), NONE);
    assert_eq!(e.op(EditOp::DeleteWordBackward), NONE);
}

#[test]
fn arrows_move_by_cluster_and_collapse_a_selection_to_its_side() {
    let mut e = Ed::new(&format!("a{E_ACUTE}{FAMILY}b"));
    e.caret_at(0);
    let mut seen = Vec::new();
    for _ in 0..5 {
        e.go(Motion::Right, false);
        seen.push(e.at());
    }
    assert_eq!(seen, vec![1, 4, 22, 23, 23]);
    assert_eq!(e.go(Motion::Right, false), NONE);
    assert_eq!(e.go(Motion::Left, false), selection_only());
    assert_eq!(e.at(), 22);
    let mut e = Ed::new("abcd");
    e.select(1, 3);
    e.go(Motion::Left, false);
    assert_eq!((e.at(), e.edit.selection()), (1, 1..1));
    e.select(3, 1);
    e.go(Motion::Right, false);
    assert_eq!((e.at(), e.edit.selection()), (3, 3..3));
}

#[test]
fn shift_extends_from_the_anchor_in_both_directions() {
    let mut e = Ed::new("abcd");
    e.caret_at(2);
    assert_eq!(e.go(Motion::Left, true), selection_only());
    assert_eq!((e.edit.anchor(), e.at(), e.edit.selection()), (2, 1, 1..2));
    assert_eq!(e.edit.selected_text(), "b");
    e.go(Motion::Right, true);
    assert_eq!(e.edit.selection(), 2..2);
    e.go(Motion::Right, true);
    assert_eq!((e.edit.anchor(), e.at(), e.edit.selection()), (2, 3, 2..3));
    e.go(Motion::LineStart, true);
    assert_eq!((e.at(), e.edit.selection()), (0, 0..2));
    e.go(Motion::LineEnd, true);
    assert_eq!((e.at(), e.edit.selection()), (4, 2..4));
    e.go(Motion::LineStart, false);
    assert_eq!((e.at(), e.edit.selection()), (0, 0..0));
    assert_eq!(e.go(Motion::LineStart, false), NONE);
    e.go(Motion::LineEnd, false);
    assert_eq!(e.at(), 4);
}

#[test]
fn word_movement_stops_at_word_starts() {
    let mut e = Ed::new("one two, three");
    e.caret_at(0);
    let mut seen = Vec::new();
    for _ in 0..5 {
        e.go(Motion::WordRight, false);
        seen.push(e.at());
    }
    assert_eq!(seen, vec![4, 7, 9, 14, 14]);
    seen.clear();
    for _ in 0..5 {
        e.go(Motion::WordLeft, false);
        seen.push(e.at());
    }
    assert_eq!(seen, vec![9, 7, 4, 0, 0]);
    e.caret_at(5);
    e.go(Motion::WordRight, true);
    assert_eq!(e.edit.selection(), 5..7);
    e.go(Motion::WordLeft, true);
    e.go(Motion::WordLeft, true);
    assert_eq!((e.edit.anchor(), e.edit.selection()), (5, 4..5));
}

#[test]
fn select_all_select_word_and_a_caret_set_to_any_index() {
    let mut e = Ed::new("one two, three");
    assert_eq!(e.op(EditOp::SelectAll), selection_only());
    assert_eq!((e.edit.anchor(), e.at()), (0, 14));
    assert_eq!(e.op(EditOp::SelectAll), NONE);
    assert_eq!(e.op(EditOp::SelectWord(5)), selection_only());
    assert_eq!(
        (e.edit.anchor(), e.at(), e.edit.selected_text()),
        (4, 7, "two")
    );
    e.op(EditOp::SelectWord(999));
    assert_eq!(e.edit.selected_text(), "three");
    let mut e = Ed::new(&format!("a{FAMILY}b"));
    e.caret_at(5);
    assert_eq!(e.at(), 1, "an index inside a cluster snaps to its start");
    e.caret_at(usize::MAX);
    assert_eq!(e.at(), 20);
    e.op(EditOp::SetCaret {
        index: 7,
        affinity: Affinity::Upstream,
        extend: true,
    });
    assert_eq!(
        (e.edit.anchor(), e.at(), e.edit.selection()),
        (20, 1, 1..20)
    );
    assert_eq!(e.edit.caret().affinity, Affinity::Upstream);
}

#[test]
fn cut_copy_and_paste_are_data() {
    let mut e = Ed::new("one two, three");
    assert_eq!(e.edit.selected_text(), "", "nothing to copy");
    assert_eq!(e.op(EditOp::Cut), NONE);
    e.select(4, 7);
    let copied = e.edit.selected_text().to_owned();
    assert_eq!(copied, "two");
    assert_eq!(e.op(EditOp::Cut), text_and_selection());
    assert_eq!((e.text(), e.at()), ("one , three", 4));
    e.caret_at(0);
    assert_eq!(e.op(EditOp::Paste(copied)), text_and_selection());
    assert_eq!((e.text(), e.at()), ("twoone , three", 3));
    e.op(EditOp::Undo);
    e.op(EditOp::Undo);
    assert_eq!(e.text(), "one two, three");
    assert_eq!(e.edit.selection(), 4..7, "undo puts the selection back");
}

#[test]
fn typed_characters_are_one_undo_step() {
    let mut e = Ed::new("");
    e.type_text("abc");
    assert!(e.edit.has_undo());
    assert_eq!(e.op(EditOp::Undo), text_and_selection());
    assert_eq!((e.text(), e.at()), ("", 0));
    assert!(!e.edit.has_undo() && e.edit.has_redo());
    assert_eq!(e.op(EditOp::Undo), NONE);
    assert_eq!(e.op(EditOp::Redo), text_and_selection());
    assert_eq!((e.text(), e.at()), ("abc", 3));
    assert_eq!(e.op(EditOp::Redo), NONE);
}

#[test]
fn a_pause_longer_than_the_window_starts_a_new_step() {
    let mut e = Ed::new("");
    e.op(ins("a"));
    e.wait(DEFAULT_COALESCE_MS);
    e.op(ins("b"));
    e.wait(DEFAULT_COALESCE_MS + 1);
    e.op(ins("c"));
    assert_eq!(e.text(), "abc");
    e.op(EditOp::Undo);
    assert_eq!(e.text(), "ab", "a pause of exactly the window still joins");
    e.op(EditOp::Undo);
    assert_eq!(e.text(), "");
    // The window is a setting.
    let mut e = Ed::new("");
    e.edit.set_coalesce_ms(5);
    e.type_text("ab");
    e.op(EditOp::Undo);
    assert_eq!(e.text(), "a");
}

#[test]
fn a_caret_move_a_paste_and_another_kind_of_edit_each_close_the_step() {
    let mut e = Ed::new("");
    e.type_text("ab");
    e.go(Motion::Left, false);
    e.go(Motion::Right, false);
    e.type_text("c");
    e.op(EditOp::Undo);
    assert_eq!(e.text(), "ab", "the move closed the first step");
    e.op(EditOp::Redo);
    e.op(EditOp::Paste("XY".to_owned()));
    e.type_text("d");
    assert_eq!(e.text(), "abcXYd");
    let mut seen = Vec::new();
    while e.edit.has_undo() {
        e.op(EditOp::Undo);
        seen.push(e.text().to_owned());
    }
    assert_eq!(seen, vec!["abcXY", "abc", "ab", ""]);
    // Backspaces join each other but not the typing before them.
    let mut e = Ed::new("");
    e.type_text("abcd");
    e.op(EditOp::DeleteBackward);
    e.op(EditOp::DeleteBackward);
    e.op(EditOp::Undo);
    assert_eq!((e.text(), e.at()), ("abcd", 4));
    e.op(EditOp::Undo);
    assert_eq!(e.text(), "");
    // Forward deletes join too; a word delete is alone.
    let mut e = Ed::new("abc def");
    e.caret_at(0);
    e.op(EditOp::DeleteForward);
    e.op(EditOp::DeleteForward);
    e.op(EditOp::DeleteWordForward);
    assert_eq!(e.text(), "def");
    e.op(EditOp::Undo);
    assert_eq!(e.text(), "c def");
    e.op(EditOp::Undo);
    assert_eq!((e.text(), e.at()), ("abc def", 0));
}

#[test]
fn a_new_edit_after_an_undo_drops_the_redo() {
    let mut e = Ed::new("");
    e.type_text("ab");
    e.op(EditOp::Undo);
    assert!(e.edit.has_redo());
    e.type_text("z");
    assert!(!e.edit.has_redo());
    assert_eq!(e.op(EditOp::Redo), NONE);
    assert_eq!(e.text(), "z");
    let c = e.edit.set_text("new", &mut e.sys.seg());
    assert!(c.text && c.selection);
    assert_eq!((e.text(), e.at()), ("new", 3));
    assert!(!e.edit.has_undo(), "a value set by the host has no history");
}

#[test]
fn a_composition_is_outside_the_text_and_the_history_until_it_is_committed() {
    let mut e = Ed::new("ab");
    let c = e.op(EditOp::Preedit {
        text: "ka".to_owned(),
        cursor: Some([2, 2]),
    });
    assert_eq!(
        c,
        Change {
            preedit: true,
            ..NONE
        }
    );
    assert_eq!(e.text(), "ab");
    assert_eq!(e.edit.preedit(), Some(("ka", Some([2, 2]))));
    assert!(!e.edit.has_undo());
    let c = e.op(EditOp::Commit("\u{304b}".to_owned()));
    assert!(c.text && c.selection && c.preedit);
    assert_eq!((e.text(), e.at()), ("ab\u{304b}", 5));
    assert!(e.edit.preedit().is_none());
    e.op(EditOp::Undo);
    assert_eq!(e.text(), "ab");
    assert!(!e.edit.has_undo());
    // Cancel leaves no trace.
    e.op(EditOp::Preedit {
        text: "x".to_owned(),
        cursor: None,
    });
    let c = e.op(EditOp::CancelPreedit);
    assert_eq!(
        c,
        Change {
            preedit: true,
            ..NONE
        }
    );
    assert_eq!(e.text(), "ab");
    assert!(e.edit.preedit().is_none() && !e.edit.has_undo());
    assert_eq!(e.op(EditOp::CancelPreedit), NONE);
    // A commit replaces the selection; an empty preedit ends the composition.
    e.op(EditOp::SelectAll);
    e.op(EditOp::Preedit {
        text: "q".to_owned(),
        cursor: None,
    });
    assert_eq!(
        e.edit.selection(),
        0..2,
        "the selection waits for the commit"
    );
    e.op(EditOp::Commit("Q".to_owned()));
    assert_eq!(e.text(), "Q");
    e.op(EditOp::Preedit {
        text: "w".to_owned(),
        cursor: None,
    });
    e.op(EditOp::Preedit {
        text: String::new(),
        cursor: None,
    });
    assert!(e.edit.preedit().is_none());
    // Any other edit ends a composition without committing it.
    e.op(EditOp::Preedit {
        text: "w".to_owned(),
        cursor: None,
    });
    let c = e.op(ins("!"));
    assert!(c.preedit && e.edit.preedit().is_none());
    assert_eq!(e.text(), "Q!");
}

#[test]
fn the_maximum_length_truncates_on_a_cluster_boundary() {
    let mut e = Ed::new("abc");
    e.edit.set_max_chars(Some(5));
    let c = e.op(EditOp::Paste("defgh".to_owned()));
    assert!(c.text && c.truncated);
    assert_eq!((e.text(), e.at()), ("abcde", 5));
    let c = e.op(ins("x"));
    assert_eq!(
        c,
        Change {
            truncated: true,
            ..NONE
        }
    );
    assert_eq!(e.text(), "abcde");
    // Replacing a selection frees its characters.
    e.select(0, 2);
    let c = e.op(ins("xyz"));
    assert!(c.text && c.truncated);
    assert_eq!(e.text(), "xycde");
    // A cluster that does not fit whole is left out whole.
    let mut e = Ed::new("abc");
    e.edit.set_max_chars(Some(4));
    let c = e.op(EditOp::Paste(format!("{E_ACUTE}z")));
    assert!(!c.text && c.truncated);
    assert_eq!(e.text(), "abc");
    e.edit.set_max_chars(Some(5));
    e.op(EditOp::Paste(format!("{E_ACUTE}z")));
    assert_eq!(e.text(), format!("abc{E_ACUTE}"));
    e.edit.set_max_chars(None);
    e.op(ins("more"));
    assert_eq!(e.text(), format!("abc{E_ACUTE}more"));
}

#[test]
fn the_filter_and_the_control_characters() {
    let mut e = Ed::new("");
    e.edit.set_filter(Some(|c: char| c.is_ascii_digit()));
    e.op(ins("a1b2"));
    assert_eq!(e.text(), "12");
    assert_eq!(e.op(ins("xyz")), NONE);
    e.op(EditOp::Paste("3 4\n5".to_owned()));
    assert_eq!(e.text(), "12345");
    e.op(EditOp::Commit("6x".to_owned()));
    assert_eq!(e.text(), "123456");
    e.edit.set_filter(None);
    e.op(EditOp::Paste("a\nb\tc\u{7f}\r".to_owned()));
    assert_eq!(e.text(), "123456abc", "control characters never enter");
}

#[test]
fn the_left_arrow_moves_left_on_screen_in_mixed_text() {
    let mut e = Ed::new(&format!("ab {HEBREW} cd"));
    let n = e.edit.segments().count();
    // The caret starts at the end of the text, which is the far right here.
    let mut x = e.caret_x();
    for step in 0..n {
        assert_eq!(e.go(Motion::Left, false), selection_only(), "step {step}");
        let now = e.caret_x();
        assert!(now < x, "step {step}: {now} is left of {x}");
        x = now;
    }
    assert_eq!(e.go(Motion::Left, false), NONE);
    assert_eq!(e.at(), 0);
    // Inside the Hebrew word the left arrow goes forward in the text.
    // "ab " is 0..3, then aleph 3..5, bet 5..7, gimel 7..9 drawn right to left.
    e.caret_at(5);
    e.go(Motion::Left, false);
    assert_eq!(e.at(), 7, "left of bet is the end of bet");
    e.caret_at(5);
    e.go(Motion::Right, false);
    assert_eq!(e.at(), 3, "right of aleph is its start");
    // In a right-to-left paragraph the start of the text is on the right.
    let mut e = Ed::new(HEBREW);
    e.go(Motion::LineStart, false);
    let right = e.caret_x();
    e.go(Motion::Left, false);
    assert!(e.caret_x() < right);
    assert_eq!(e.at(), 2);
    e.go(Motion::Left, true);
    assert_eq!(e.edit.selection(), 2..4);
    // Word movement follows the paragraph: left is forward here.
    e.go(Motion::LineStart, false);
    e.go(Motion::WordLeft, false);
    assert_eq!(e.at(), 6);
}
