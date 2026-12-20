//! The Studio icon set: every icon reads, stays on its grid, and the reader is exact on the
//! shapes it flattens.

use crate::stroke_icons::{strokes, StudioIcon, ICON_GRID};
use crate::theme::ColorRole;

/// The 24 icons of the approved canvas (System.dc.html), by name.
const CANVAS: [&str; 24] = [
    "select",
    "move",
    "rotate",
    "scale",
    "snap",
    "grid",
    "search",
    "visible",
    "lock",
    "copy",
    "delete",
    "layout",
    "entity",
    "environment",
    "light",
    "camera",
    "rigid_body",
    "script",
    "interface",
    "animation",
    "audio",
    "folder",
    "warning",
    "error",
];

#[test]
fn the_set_holds_the_24_canvas_icons_with_unique_names() {
    for name in CANVAS {
        assert!(StudioIcon::from_name(name).is_some(), "`{name}` is missing");
    }
    let mut names: Vec<&str> = StudioIcon::ALL.iter().map(|i| i.name()).collect();
    for icon in StudioIcon::ALL {
        assert_eq!(StudioIcon::from_name(icon.name()), Some(icon));
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), StudioIcon::ALL.len());
    assert_eq!(StudioIcon::from_name("Select"), None);
}

#[test]
fn every_icon_reads_into_strokes_inside_its_grid() {
    for icon in StudioIcon::ALL {
        let lines = strokes(icon.path()).unwrap_or_else(|| panic!("{} does not read", icon.name()));
        assert!(!lines.is_empty(), "{} has no stroke", icon.name());
        for p in lines.iter().flatten() {
            assert!(
                (0.0..=ICON_GRID).contains(&p[0]) && (0.0..=ICON_GRID).contains(&p[1]),
                "{} leaves the grid at {p:?}",
                icon.name()
            );
        }
    }
}

#[test]
fn a_circle_of_two_arcs_stays_on_its_radius() {
    let lines = strokes("M11 4a7 7 0 1 0 0 14a7 7 0 1 0 0-14").unwrap_or_default();
    let points: Vec<[f32; 2]> = lines.into_iter().flatten().collect();
    assert!(
        points.len() >= 32,
        "a circle needs its segments: {}",
        points.len()
    );
    for p in points {
        let (dx, dy) = (p[0] - 11.0, p[1] - 11.0);
        let r = (dx * dx + dy * dy).sqrt();
        assert!((r - 7.0).abs() < 0.01, "{p:?} is {r} from the centre");
    }
}

#[test]
fn a_quarter_arc_turns_the_way_its_sweep_flag_says() {
    // From (10, 0) to (0, 10) round (0, 0): sweep 1 passes (7.07, 7.07), sweep 0 the far side.
    let mid = |d: &str| {
        let lines = strokes(d).unwrap_or_default();
        let pts: Vec<[f32; 2]> = lines.into_iter().flatten().collect();
        pts[pts.len() / 2]
    };
    let short = mid("M10 0A10 10 0 0 1 0 10");
    assert!(short[0] > 5.0 && short[1] > 5.0, "{short:?}");
    let long = mid("M10 0A10 10 0 1 0 0 10");
    assert!(long[0] < 0.0 && long[1] < 0.0, "{long:?}");
}

#[test]
fn lines_close_and_relative_moves_follow_the_pen() {
    let lines = strokes("M4 20h7v-7H4zM14 4h6").unwrap_or_default();
    assert_eq!(
        lines,
        vec![
            vec![
                [4.0, 20.0],
                [11.0, 20.0],
                [11.0, 13.0],
                [4.0, 13.0],
                [4.0, 20.0]
            ],
            vec![[14.0, 4.0], [20.0, 4.0]],
        ]
    );
    // Pairs after a move are lines; a dot is a stroke of two points.
    let dots = strokes("M5 3l14 8-6 2M12 18h.01").unwrap_or_default();
    assert_eq!(dots[0], vec![[5.0, 3.0], [19.0, 11.0], [13.0, 13.0]]);
    assert_eq!(dots[1].len(), 2);
}

#[test]
fn a_smooth_curve_mirrors_the_last_control_point() {
    let lines = strokes("M0 0C0 10 10 10 10 0S20 -10 20 0").unwrap_or_default();
    let pts = &lines[0];
    assert_eq!(pts.len(), 17);
    assert!((pts[8][0] - 10.0).abs() < 1e-4 && pts[8][1].abs() < 1e-4);
    // The second half is the first one turned upside down and moved right.
    let (a, b) = (pts[4], pts[12]);
    assert!((b[0] - a[0] - 10.0).abs() < 1e-4 && (a[1] + b[1]).abs() < 1e-4);
}

#[test]
fn data_the_reader_does_not_know_is_refused() {
    assert_eq!(strokes("M0 0Q1 1 2 2"), None);
    assert_eq!(strokes("M0 0L1"), None);
    assert_eq!(strokes(""), None);
}

#[test]
fn only_type_and_state_icons_carry_a_colour() {
    let tinted: Vec<(&str, ColorRole)> = StudioIcon::ALL
        .iter()
        .filter_map(|i| i.tint().map(|t| (i.name(), t)))
        .collect();
    assert_eq!(
        tinted,
        vec![
            ("environment", ColorRole::FocusRing),
            ("light", ColorRole::Warning),
            ("script", ColorRole::Success),
            ("warning", ColorRole::Warning),
            ("error", ColorRole::Danger),
            ("info", ColorRole::FocusRing),
        ]
    );
}
