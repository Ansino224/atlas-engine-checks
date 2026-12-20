//! The app icon: its sizes against goldens, its clear corners, its colours and its bar.

use super::{app_icon, optical, Mark};
use crate::{Image, ReferenceSet, Tolerance};

/// The sizes Windows asks of an icon.
const SIDES: [u32; 6] = [16, 24, 32, 48, 64, 256];

const PLATE: [u8; 4] = [0x1a, 0x1d, 0x23, 0xff];
const BORDER: [u8; 4] = [0x32, 0x38, 0x45, 0xff];
const ACCENT: [u8; 4] = [0x4c, 0x8d, 0xff, 0xff];

fn icon(side: u32) -> Image {
    app_icon(side).unwrap()
}

#[test]
fn app_icon_sizes_match_goldens() {
    let set = ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"));
    for side in SIDES {
        let icon = icon(side);
        assert_eq!((icon.width(), icon.height()), (side, side));
        set.check(&format!("app_icon_{side}"), &icon, Tolerance::EXACT)
            .unwrap();
    }
}

#[test]
fn app_icon_corners_are_clear() {
    for side in SIDES {
        let icon = icon(side);
        let last = side - 1;
        for (x, y) in [(0, 0), (last, 0), (0, last), (last, last)] {
            assert_eq!(icon.pixel(x, y).unwrap()[3], 0, "{side}: corner {x} {y}");
        }
        // The plate reaches the middle of every edge.
        let half = side / 2;
        for (x, y) in [(half, 0), (0, half), (last, half), (half, last)] {
            assert_eq!(icon.pixel(x, y).unwrap()[3], 255, "{side}: edge {x} {y}");
        }
        // The mark is the same on both sides.
        for y in 0..side {
            for x in 0..half {
                assert_eq!(icon.pixel(x, y), icon.pixel(last - x, y), "{side}: {x} {y}");
            }
        }
    }
    for side in [0, 15, 1025] {
        let error = app_icon(side).unwrap_err();
        assert_eq!(
            error.code().to_string(),
            "ATL-IMAGE-0001",
            "{side}: {error}"
        );
    }
}

#[test]
fn mark_is_accent_on_graphite() {
    for side in SIDES {
        let icon = icon(side);
        let row = optical(side);
        let scale = row.share * f64::from(side) / 18.0;
        // The middle of the bar under the apex: the top of the arc, or the straight bar.
        let bar = if row.arc { 13.6 } else { 15.6 };
        let y = (f64::from(side) / 2.0 + (bar - 12.0) * scale) as u32;
        assert_eq!(icon.pixel(side / 2, y), Some(ACCENT), "{side}: bar at {y}");
        assert_eq!(icon.pixel(2, side / 2), Some(PLATE), "{side}: plate");
        let edge = if side >= 32 { BORDER } else { PLATE };
        assert_eq!(icon.pixel(0, side / 2), Some(edge), "{side}: edge");
        // Between the legs above the bar is the plate (below 48 the counter is narrower than a
        // pixel).
        if side < 48 {
            continue;
        }
        let counter = (f64::from(side) / 2.0 + (bar - 12.0 - 1.9) * scale) as u32;
        assert_eq!(
            icon.pixel(side / 2, counter),
            Some(PLATE),
            "{side}: counter"
        );
    }
}

#[test]
fn small_sizes_use_the_straight_bar() {
    let sides = |of: &[u32]| of.iter().map(|s| optical(*s).side).collect::<Vec<_>>();
    assert_eq!(
        sides(&[16, 23, 24, 31, 32, 48, 63, 64, 255, 256, 1024]),
        [16, 16, 24, 24, 32, 48, 48, 64, 64, 256, 256]
    );
    assert!(!optical(16).arc);
    assert!(SIDES[1..].iter().all(|s| optical(*s).arc));
    // At 16 the bar is straight: its top is level across the counter.
    let small = Mark::new(optical(16));
    for x in [-2.0, -1.0, 0.0, 1.0, 2.0] {
        assert!(small.in_bar(x, 15.6), "{x}");
        assert!(small.in_bar(x, 14.1), "{x}");
        assert!(!small.in_bar(x, 14.0), "{x}");
    }
    assert!(!small.contains(0.0, 13.6));
    // From 24 up the bar is an arc: it rises 2 units at the middle.
    for side in &SIDES[1..] {
        let mark = Mark::new(optical(*side));
        assert!(mark.contains(0.0, 13.6), "{side}");
        assert!(!mark.contains(0.0, 15.6), "{side}");
        let top = |x: f64| {
            (0..400)
                .map(|i| 10.0 + f64::from(i) * 0.01)
                .find(|y| mark.in_bar(x, *y))
                .unwrap()
        };
        assert!(top(-2.0) > top(0.0) + 0.2, "{side}");
        assert!((top(-2.0) - top(2.0)).abs() < 1e-9, "{side}");
    }
    // The legs: open at the foot, no base between them.
    for side in SIDES {
        let mark = Mark::new(optical(side));
        assert!(!mark.contains(0.0, 20.5), "{side}");
        assert!(mark.contains(-7.0, 20.5), "{side}");
        assert!(!mark.contains(-8.5, 20.5), "{side}");
        assert!(!mark.contains(-7.0, 21.5), "{side}");
        assert!(mark.contains(0.0, 3.2), "{side}");
        assert!(!mark.contains(0.0, 2.9), "{side}");
    }
}
