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
fn the_set_holds_the_24_canvas_icons() {
    for name in CANVAS {
        assert!(StudioIcon::from_name(name).is_some(), "`{name}` is missing");
    }
    assert_eq!(StudioIcon::from_name("Select"), None);
}

/// The icons of actions and window that ICN-1 adds or redraws (icons-and-logo section 4).
const ICN_1: [&str; 18] = [
    "hidden",
    "unlock",
    "close",
    "undo",
    "redo",
    "save",
    "filter",
    "edit",
    "reset",
    "link",
    "export",
    "import",
    "external",
    "help",
    "settings",
    "terminal",
    "window_max",
    "window_restore",
];

#[test]
fn every_icon_path_reads() {
    for icon in StudioIcon::ALL {
        let lines = strokes(icon.path()).unwrap_or_else(|| panic!("{} does not read", icon.name()));
        assert!(!lines.is_empty(), "{} has no stroke", icon.name());
        assert!(
            lines.iter().all(|l| l.len() >= 2),
            "{} has a stroke of one point",
            icon.name()
        );
    }
}

/// How far a flattened point may sit past an edge of the live area (float rounding only).
const EDGE: f32 = 1e-3;

#[test]
fn every_icon_stays_in_the_live_area() {
    // Visual language 9.5: the live area is 2 to 22 of the 24 grid; no stroke centre outside.
    let (low, high) = (2.0 - EDGE, ICON_GRID - 2.0 + EDGE);
    for icon in StudioIcon::ALL {
        for p in icon.strokes().iter().flatten() {
            assert!(
                (low..=high).contains(&p[0]) && (low..=high).contains(&p[1]),
                "{} leaves the live area at {p:?}",
                icon.name()
            );
        }
    }
}

#[test]
fn icon_names_are_unique_and_round_trip() {
    for name in ICN_1 {
        assert!(StudioIcon::from_name(name).is_some(), "`{name}` is missing");
    }
    let mut names: Vec<&str> = StudioIcon::ALL.iter().map(|i| i.name()).collect();
    for icon in StudioIcon::ALL {
        assert_eq!(StudioIcon::from_name(icon.name()), Some(icon));
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), StudioIcon::ALL.len(), "a name is used twice");
}

#[test]
fn settings_is_a_gear_not_a_sun() {
    // The old drawing was a ring with eight two-point rays: the sun the `sun` icon needs.
    let lines = StudioIcon::Settings.strokes();
    assert_eq!(lines.len(), 2, "a toothed outline and a hub");
    let outline = &lines[0];
    assert_eq!(outline.first(), outline.last(), "the outline is closed");
    assert!(outline.len() > 20, "teeth: {} points", outline.len());
    assert!(lines.iter().all(|l| l.len() > 2), "no ray of two points");
    // The hub is a circle of radius 3 at the centre.
    for p in &lines[1] {
        let (dx, dy) = (p[0] - 12.0, p[1] - 12.0);
        assert!(((dx * dx + dy * dy).sqrt() - 3.0).abs() < 0.01, "{p:?}");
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
            ("sun", ColorRole::Warning),
            ("spot", ColorRole::Warning),
            ("script_as", ColorRole::Success),
            ("script_lua", ColorRole::Success),
            ("script_rust", ColorRole::Success),
            ("success", ColorRole::Success),
            ("record", ColorRole::Danger),
        ]
    );
}

/// The run, Hub, animation, debug and level icons that ICN-3 adds (icons-and-logo section 4).
const ICN_3: [&str; 31] = [
    "restart",
    "step_forward",
    "step_back",
    "skip_start",
    "skip_end",
    "loop",
    "record",
    "list",
    "cards",
    "download",
    "upgrade",
    "book",
    "clock",
    "keyframe",
    "curve",
    "bone",
    "onion_skin",
    "gauge",
    "chart",
    "layers",
    "audit",
    "brush",
    "spline",
    "grid_kit",
    "scatter",
    "vertex",
    "edge",
    "face",
    "union",
    "subtract",
    "intersect",
];

#[test]
fn the_set_holds_the_run_hub_animation_debug_and_level_icons() {
    for name in ICN_3 {
        assert!(StudioIcon::from_name(name).is_some(), "`{name}` is missing");
    }
    // The whole set of icons-and-logo section 4.
    assert_eq!(StudioIcon::ALL.len(), 109);
}

/// The strokes of `name` mirrored left to right on the 24 grid.
fn mirrored(name: &str) -> Vec<Vec<[f32; 2]>> {
    let icon = StudioIcon::from_name(name).unwrap_or_else(|| panic!("`{name}` is missing"));
    icon.strokes()
        .into_iter()
        .map(|l| l.into_iter().map(|p| [ICON_GRID - p[0], p[1]]).collect())
        .collect()
}

/// Whether two polylines are the same points, in either direction.
fn same_line(a: &[[f32; 2]], b: &[[f32; 2]]) -> bool {
    let close =
        |p: &[f32; 2], q: &[f32; 2]| (p[0] - q[0]).abs() < 1e-3 && (p[1] - q[1]).abs() < 1e-3;
    a.len() == b.len()
        && (a.iter().zip(b).all(|(p, q)| close(p, q))
            || a.iter().zip(b.iter().rev()).all(|(p, q)| close(p, q))
            // A closed outline may start at another corner.
            || (a.first() == a.last()
                && (0..a.len()).any(|s| {
                    let ring = &a[..a.len() - 1];
                    let turned = ring.iter().cycle().skip(s).take(ring.len());
                    turned.zip(b).all(|(p, q)| close(p, q))
                })))
}

#[test]
fn transport_icons_mirror_each_other() {
    // Pairs mirror (visual language 9.5): each stroke of one, turned left to right, is a stroke
    // of the other.
    for (left, right) in [
        ("step_back", "step_forward"),
        ("skip_start", "skip_end"),
        ("undo", "redo"),
    ] {
        let turned = mirrored(left);
        let other = StudioIcon::from_name(right)
            .unwrap_or_else(|| panic!("`{right}` is missing"))
            .strokes();
        assert_eq!(turned.len(), other.len(), "{left} and {right}");
        for line in &turned {
            assert!(
                other.iter().any(|o| same_line(line, o)),
                "{left} mirrored has {line:?}, which {right} lacks"
            );
        }
    }
}

/// The icons of files, kinds and states that ICN-2 adds (icons-and-logo section 4).
const ICN_2: [&str; 17] = [
    "sun",
    "spot",
    "particles",
    "sprite",
    "tilemap",
    "scene",
    "image",
    "mesh",
    "material",
    "shader",
    "font",
    "reimport",
    "script_as",
    "script_lua",
    "script_rust",
    "success",
    "spinner",
];

#[test]
fn the_set_holds_the_files_kinds_and_states() {
    for name in ICN_2 {
        assert!(StudioIcon::from_name(name).is_some(), "`{name}` is missing");
    }
}

#[test]
fn script_languages_have_their_own_icon() {
    // A file type is the `file` sheet with a mark inside (visual language 9.5).
    let sheet = StudioIcon::File.path();
    let mut marks = Vec::new();
    for name in ["script_as", "script_lua", "script_rust"] {
        let icon = StudioIcon::from_name(name).unwrap_or_else(|| panic!("`{name}` is missing"));
        let mark = icon
            .path()
            .strip_prefix(sheet)
            .unwrap_or_else(|| panic!("{name} is not the file sheet"));
        assert!(!mark.is_empty(), "{name} has no mark");
        marks.push(mark);
    }
    marks.sort_unstable();
    marks.dedup();
    assert_eq!(marks.len(), 3, "each language its own mark");
}

/// The centre of the Meridian bar's circle (visual language 9.6): radius 9.9 through (6.2, 16)
/// and (17.8, 16), so 16 plus the root of 9.9 squared less 5.8 squared below the chord.
const BAR_CENTRE: [f32; 2] = [12.0, 24.023];
/// The radius of the bar's circle.
const BAR_RADIUS: f32 = 9.9;

#[test]
fn logo_is_the_open_a_with_an_arc() {
    // Icons-and-logo section 5: two legs meeting at a sharp apex, and a bar that is a circular
    // arc through the legs rising 2 units at the middle.
    let lines = StudioIcon::Logo.strokes();
    assert_eq!(lines.len(), 2, "the legs and the bar: {lines:?}");
    assert_eq!(lines[0], vec![[4.0, 21.0], [12.0, 3.0], [20.0, 21.0]]);
    let bar = &lines[1];
    assert!(bar.len() > 4, "a straight bar: {bar:?}");
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
    assert!(near(bar[0], [6.2, 16.0]), "{:?}", bar[0]);
    assert!(
        near(bar[bar.len() - 1], [17.8, 16.0]),
        "{:?}",
        bar[bar.len() - 1]
    );
    for p in bar {
        let (dx, dy) = (p[0] - BAR_CENTRE[0], p[1] - BAR_CENTRE[1]);
        let r2 = dx * dx + dy * dy;
        assert!(
            (r2 - BAR_RADIUS * BAR_RADIUS).abs() < 0.5,
            "{p:?} is off the circle"
        );
        assert!(p[1] <= 16.0 + 0.01, "{p:?} bends down, not up");
    }
    let top = bar.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
    let rise = 16.0 - top;
    assert!((1.7..=2.0).contains(&rise), "the bar rises {rise}");
}

#[test]
fn logo_has_no_base_line() {
    // The open base tells the mark from the `warning` triangle at a glance.
    for line in StudioIcon::Logo.strokes() {
        assert_ne!(line.first(), line.last(), "a closed stroke: {line:?}");
        for pair in line.windows(2) {
            let low = pair[0][1].min(pair[1][1]);
            assert!(low < 18.0, "a line along the base: {pair:?}");
        }
    }
}
