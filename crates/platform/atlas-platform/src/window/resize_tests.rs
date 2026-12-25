//! What a window does with each new size while its edge is dragged ([`LiveResize`]): the decision
//! to draw at once, the size drawn, the repaint that follows and the counts. No window is made.

use std::time::Duration;

use super::{LiveResize, ResizeCount, STALL};

const FAST: Duration = Duration::from_millis(16);
const START: (u32, u32) = (800, 600);

/// A shown window whose last frame was `START` and took `took`.
fn window(took: Duration) -> LiveResize {
    let mut resize = LiveResize::default();
    resize.ran(START, took);
    resize
}

fn count(sizes: u64, late: u64) -> ResizeCount {
    ResizeCount { sizes, late }
}

#[test]
fn every_new_size_of_a_drag_is_drawn_before_its_event_ends() {
    let mut resize = window(FAST);
    for step in 1..=100 {
        let size = (START.0 + step, START.1 - step);
        assert!(resize.sized(true, size), "step {step}");
        resize.ran(size, FAST);
        resize.settled(size);
    }
    assert_eq!(resize.count(), count(100, 0));
}

#[test]
fn a_size_that_is_not_new_or_not_seen_is_not_drawn_at_once() {
    let mut first = LiveResize::default();
    assert!(!first.sized(true, START), "the loop draws the first frame");
    let mut resize = window(FAST);
    assert!(!resize.sized(true, START), "it is on the screen already");
    assert!(!resize.sized(false, (900, 700)), "a hidden window");
    for size in [(0, 0), (900, 0), (0, 700)] {
        assert!(!resize.sized(true, size), "minimised: {size:?}");
    }
    assert_eq!(resize.count(), count(0, 0));
    // Restored: the last frame had no size, so the old one is new again.
    resize.ran((0, 0), FAST);
    assert!(resize.sized(true, START));
}

/// A game whose frame takes long never holds the drag once per size: the repaint that comes when
/// the queue is empty draws the last one, and a fast frame ends it.
#[test]
fn a_slow_app_draws_at_the_repaint_and_not_at_every_size() {
    let mut resize = window(STALL + Duration::from_millis(1));
    for step in 1..=5 {
        assert!(!resize.sized(true, (START.0 + step, START.1)));
    }
    assert_eq!(resize.count(), count(5, 5), "each is told as late");
    assert!(resize.repaints(true));
    resize.ran((START.0 + 5, START.1), STALL);
    assert!(resize.sized(true, (900, 600)), "at the limit it is drawn");
}

#[test]
fn a_frame_smaller_than_the_window_is_late() {
    let mut resize = window(FAST);
    assert!(resize.sized(true, (900, 600)));
    resize.ran((900, 600), FAST);
    // The window grew while the frame was drawn.
    resize.settled((901, 600));
    assert_eq!(resize.count(), count(1, 1));
}

/// The system repaints after every size. That size is on the screen already: a second frame of it
/// would hold the next size for one more refresh.
#[test]
fn the_repaint_after_a_drawn_size_draws_only_what_is_due() {
    let drawn = || {
        let mut resize = window(FAST);
        assert!(resize.sized(true, (900, 600)));
        resize.ran((900, 600), FAST);
        resize.settled((900, 600));
        resize
    };
    let mut resize = drawn();
    assert!(!resize.repaints(false), "nothing new to draw");
    assert!(resize.repaints(false), "only the first repaint is spared");
    let mut resize = drawn();
    assert!(resize.repaints(true), "a game goes on");
    assert!(resize.repaints(false), "and the spared one is spent");
}

#[test]
fn the_counts_are_shared_with_the_window() {
    let mut resize = window(FAST);
    let counts = resize.shared();
    assert!(resize.sized(true, (900, 600)));
    assert_eq!(counts.get(), count(1, 0));
}
