//! Laws of the edit model over seeded random sequences of operations.

use super::test_support::{Ed, E_ACUTE, FAMILY};
use super::{EditOp, Motion};
use crate::layout::Affinity;
use crate::test_support::Rng;

const PIECES: [&str; 10] = [
    "a", "b", " ", ",", "1", E_ACUTE, FAMILY, "\u{5d0}", "\u{5d1}", "\u{f1}",
]; // fixed: the alphabet of the random texts: plain, combining, joined, right to left, two bytes
const SEEDS: u64 = 40; // fixed: sequences per law
const OPS: usize = 60; // fixed: operations per sequence

fn piece(rng: &mut Rng) -> String {
    let n = 1 + rng.below(3);
    (0..n).map(|_| PIECES[rng.below(PIECES.len())]).collect()
}

fn random_op(rng: &mut Rng, len: usize) -> EditOp {
    let motions = [
        Motion::Left,
        Motion::Right,
        Motion::WordLeft,
        Motion::WordRight,
        Motion::LineStart,
        Motion::LineEnd,
    ];
    // Any byte index, also inside a character and past the end.
    let index = rng.below(len + 6);
    match rng.below(20) {
        0..=4 => EditOp::Insert(piece(rng)),
        5 => EditOp::Paste(piece(rng)),
        6 => EditOp::DeleteBackward,
        7 => EditOp::DeleteForward,
        8 => EditOp::DeleteWordBackward,
        9 => EditOp::DeleteWordForward,
        10 => EditOp::Cut,
        11 | 12 => EditOp::Move {
            motion: motions[rng.below(motions.len())],
            extend: rng.below(2) == 0,
        },
        13 => EditOp::SetCaret {
            index,
            affinity: if rng.below(2) == 0 {
                Affinity::Upstream
            } else {
                Affinity::Downstream
            },
            extend: rng.below(2) == 0,
        },
        14 => EditOp::SelectAll,
        15 => EditOp::SelectWord(index),
        16 => EditOp::Undo,
        17 => EditOp::Redo,
        18 => EditOp::Preedit {
            text: piece(rng),
            cursor: Some([index, index + 1]),
        },
        _ => {
            if rng.below(2) == 0 {
                EditOp::Commit(piece(rng))
            } else {
                EditOp::CancelPreedit
            }
        }
    }
}

fn check(e: &Ed, what: &str) {
    let ed = &e.edit;
    let (text, segs) = (ed.text(), ed.segments());
    assert_eq!(
        segs.len(),
        text.len(),
        "{what}: the boundaries are of this text"
    );
    let (caret, anchor) = (ed.caret().index, ed.anchor());
    assert!(segs.is_boundary(caret), "{what}: caret {caret} in {text:?}");
    assert!(
        segs.is_boundary(anchor),
        "{what}: anchor {anchor} in {text:?}"
    );
    let sel = ed.selection();
    assert!(sel.start <= sel.end && sel.end <= text.len(), "{what}");
    assert_eq!(
        (sel.start, sel.end),
        (caret.min(anchor), caret.max(anchor)),
        "{what}"
    );
    assert_eq!(ed.selected_text(), &text[sel], "{what}");
}

/// Runs one seeded sequence and returns the trace of states.
fn run(seed: u64, limits: bool) -> (Ed, Vec<(String, usize, usize)>) {
    let mut rng = Rng(seed * 7919 + 1);
    let start = if rng.below(4) == 0 {
        String::new()
    } else {
        piece(&mut rng)
    };
    let mut e = Ed::new(&start);
    if limits {
        e.edit.set_max_chars(Some(4 + rng.below(8)));
        e.edit.set_filter(Some(|c: char| c != 'b'));
    }
    check(&e, "start");
    let mut trace = Vec::new();
    for n in 0..OPS {
        e.wait(rng.below(4) as u64 * 400);
        let op = random_op(&mut rng, e.text().len());
        let before = (e.text().to_owned(), e.edit.caret(), e.edit.anchor());
        let change = e.op(op.clone());
        let what = format!("seed {seed} op {n} {op:?}");
        check(&e, &what);
        assert_eq!(change.text, before.0 != e.text(), "{what}: text report");
        assert_eq!(
            change.selection,
            (before.1.index, before.2) != (e.at(), e.edit.anchor())
                || (change.selection && before.1 != e.edit.caret()),
            "{what}: selection report"
        );
        trace.push((e.text().to_owned(), e.at(), e.edit.anchor()));
    }
    (e, trace)
}

#[test]
fn the_caret_and_the_anchor_stay_on_cluster_boundaries_and_the_reports_are_true() {
    for seed in 0..SEEDS {
        run(seed, false);
        run(seed, true);
    }
}

#[test]
fn undoing_everything_gives_the_first_text_and_redoing_gives_the_last() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed * 7919 + 1);
        let first = if rng.below(4) == 0 {
            String::new()
        } else {
            piece(&mut rng)
        };
        let (mut e, _) = run(seed, seed % 2 == 0);
        // Redo what the sequence itself had undone, so the last text is the newest state.
        while e.edit.has_redo() {
            assert!(e.op(EditOp::Redo).text, "seed {seed}");
        }
        let last = e.text().to_owned();
        let mut steps = 0;
        while e.edit.has_undo() {
            e.op(EditOp::Undo);
            check(&e, "undo");
            steps += 1;
        }
        assert_eq!(e.text(), first, "seed {seed}: {steps} steps back");
        while e.edit.has_redo() {
            e.op(EditOp::Redo);
            check(&e, "redo");
            steps -= 1;
        }
        assert_eq!((e.text(), steps), (last.as_str(), 0), "seed {seed}");
    }
}

#[test]
fn the_same_operations_give_the_same_states() {
    for seed in 0..SEEDS / 4 {
        let (a, ta) = run(seed, true);
        let (b, tb) = run(seed, true);
        assert_eq!(ta, tb, "seed {seed}");
        assert_eq!(a.edit.caret(), b.edit.caret());
        assert_eq!(a.edit.has_undo(), b.edit.has_undo());
    }
}

#[test]
fn the_limit_is_never_passed_and_the_filter_is_never_bypassed() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed * 7919 + 1);
        let start = if rng.below(4) == 0 {
            String::new()
        } else {
            piece(&mut rng)
        };
        let max = 4 + rng.below(8);
        let (e, trace) = run(seed, true);
        let base_b = start.matches('b').count();
        let base_len = start.chars().count();
        for (text, _, _) in &trace {
            assert!(text.matches('b').count() <= base_b, "seed {seed}: {text:?}");
            assert!(
                text.chars().count() <= max.max(base_len),
                "seed {seed}: {text:?} is over {max}"
            );
        }
        drop(e);
    }
}
