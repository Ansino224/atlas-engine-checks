//! Studio responsiveness (studio-responsiveness section 3, "Redrawing"): what is queued for the
//! interface shows on the next frame, not with the next input, and the window is asked for that
//! frame at once instead of resting.

use atlas_platform::PlatformEvent;
use atlas_reflect::Value;
use atlas_ui_style::theme::Accent;

use crate::commands::ACCENT;
use crate::panel::CONTENT;
use crate::panels::{hierarchy, inspector};
use crate::project::obj;
use crate::studio_support::{declared_parts, Rig, FRAME};

/// Idle frames until the shell asks for nothing (at most a few: a change settles in two).
fn rest(r: &mut Rig) {
    for _ in 0..6 {
        if !r.studio().unsettled() {
            return;
        }
        r.s.frame(&[], FRAME);
    }
    assert!(!r.studio().unsettled(), "the Studio never settles");
}

/// The pointer at the centre of the hierarchy row of `id`.
fn over_row(r: &Rig, id: &str) -> Vec<PlatformEvent> {
    let (x, y) = r.centre(r.row(id));
    vec![PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }]
}

#[test]
fn hovering_a_row_repaints_only_what_changed() {
    let mut r = Rig::new("hover-damage");
    let first = over_row(&r, "ent_alpha");
    r.s.frame(&first, FRAME);
    rest(&mut r);
    // From one row to the next: the hover's frame and the ones that settle it.
    let next = over_row(&r, "ent_bravo");
    let mut rects = Vec::new();
    rects.extend(r.s.frame(&next, FRAME).damage);
    for _ in 0..6 {
        if !r.studio().unsettled() {
            break;
        }
        rects.extend(r.s.frame(&[], FRAME).damage);
    }
    let area: f64 = rects.iter().map(|d| f64::from(d.w) * f64::from(d.h)).sum();
    let window = 1280.0 * 720.0;
    // Two rows and what they show (an eye, a highlight) are a few percent of the window.
    assert!(
        area < 0.1 * window,
        "a row hover repainted {:.0} percent of the window: {rects:?}",
        100.0 * area / window
    );
}

#[test]
fn hover_declares_only_the_hovered_panel() {
    let mut r = Rig::new("hover-roots");
    let first = over_row(&r, "ent_alpha");
    r.s.frame(&first, FRAME);
    rest(&mut r);
    // From row to row, a frame each: the hierarchy, and the view, which names what is hovered.
    for id in ["ent_bravo", "ent_gamma", "ent_alpha"] {
        let next = over_row(&r, id);
        let report = r.s.frame(&next, FRAME);
        let parts = declared_parts(&r, &report);
        assert!(
            parts.contains(&(hierarchy::ID, CONTENT)),
            "{id}: {parts:?}"
        );
        let view = (crate::viewport::panel::ID, CONTENT);
        for part in &parts {
            assert!(
                *part == (hierarchy::ID, CONTENT) || *part == view,
                "{part:?} was declared too: {parts:?}"
            );
        }
    }
    rest(&mut r);
    // Nothing of the hierarchy is under a pointer over the inspector.
    let inside = r.centre(r.panel(inspector::ID).unwrap());
    let to = |dx: f32| PlatformEvent::MouseMove {
        x: f64::from(inside.0 + dx),
        y: f64::from(inside.1),
    };
    r.s.frame(&[to(0.0)], FRAME);
    rest(&mut r);
    let report = r.s.frame(&[to(2.0)], FRAME);
    for part in declared_parts(&r, &report) {
        assert_eq!(part, (inspector::ID, CONTENT));
    }
}

#[test]
fn queued_studio_command_runs_on_the_next_frame_without_input() {
    let mut r = Rig::new("queued-intent");
    rest(&mut r);
    let teal = obj(&[("accent", Value::Str("teal".into()))]);
    r.s.app_mut().shared_mut().run(ACCENT, teal).unwrap();
    // The window asks for the next frame at once (`unsettled`, set by `shared_mut`), not after
    // its rest.
    assert!(
        r.studio().unsettled(),
        "a queued Studio command leaves the window resting"
    );
    // One frame with no input runs it.
    r.s.frame(&[], FRAME);
    assert_eq!(r.studio().prefs().accent, Accent::Teal);
    assert!(r.studio().fault().is_none(), "{:?}", r.studio().fault());
}
