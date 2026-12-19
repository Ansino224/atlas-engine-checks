//! The icon set: names, drawing grid and the vocabulary the ten-window minimum needs.

use crate::icons::Icon;

/// The numbers of a path: every run of digits, dots and minus signs.
fn numbers(path: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut flush = |current: &mut String| {
        if !current.is_empty() {
            out.push(current.parse::<f64>().unwrap_or(f64::NAN));
            current.clear();
        }
    };
    for ch in path.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            current.push(ch);
        } else if ch == '-' {
            flush(&mut current);
            current.push(ch);
        } else {
            flush(&mut current);
        }
    }
    flush(&mut current);
    out
}

#[test]
fn names_are_unique_snake_case_and_read_back() {
    let mut names: Vec<&str> = Icon::ALL.iter().map(|i| i.name()).collect();
    for icon in Icon::ALL {
        assert_eq!(Icon::from_name(icon.name()), Some(icon));
        assert!(
            icon.name()
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_'),
            "{}",
            icon.name()
        );
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), Icon::ALL.len());
    assert_eq!(Icon::from_name("Search"), None);
    assert_eq!(Icon::from_name(""), None);
}

#[test]
fn every_icon_is_a_stroke_path_inside_the_16_pixel_grid() {
    for icon in Icon::ALL {
        let path = icon.path();
        assert!(!path.is_empty(), "{} has no path", icon.name());
        assert!(
            path.starts_with('M'),
            "{} must start with a move",
            icon.name()
        );
        assert!(
            path.chars()
                .all(|c| c.is_ascii_digit() || " .-MLHVCASZmlhvcasz".contains(c)),
            "{}: only path commands and numbers",
            icon.name()
        );
        let nums = numbers(path);
        assert!(!nums.is_empty());
        for n in nums {
            assert!(n.is_finite(), "{}: unreadable number", icon.name());
            // Arc radii may be up to 7; every coordinate stays inside the 16 grid with the
            // 1 px margin that keeps a 1.5 px stroke inside the box.
            assert!(
                (0.0..=16.0).contains(&n),
                "{}: {n} is outside the grid",
                icon.name()
            );
        }
    }
}

#[test]
fn icons_stay_inside_the_safe_area_so_the_stroke_is_never_clipped() {
    // Absolute coordinates of the commands that use them (M, L, H, V) stay in 1.5..14.5.
    for icon in Icon::ALL {
        let mut chars = icon.path().chars().peekable();
        while let Some(cmd) = chars.next() {
            if !matches!(cmd, 'M' | 'L' | 'H' | 'V') {
                continue;
            }
            let mut text = String::new();
            while let Some(&next) = chars.peek() {
                if next.is_ascii_alphabetic() {
                    break;
                }
                text.push(next);
                chars.next();
            }
            for value in numbers(&text) {
                assert!(
                    (1.5..=14.5).contains(&value),
                    "{} {cmd}: {value} leaves the safe area",
                    icon.name()
                );
            }
        }
    }
}

#[test]
fn the_ten_window_minimum_has_its_vocabulary() {
    // Project hub, scene tabs, hierarchy, viewport, inspector, asset browser, game view, console,
    // settings, export, status bar and task centre: the icons they need.
    let required = [
        "search",
        "plus",
        "close",
        "more",
        "check",
        "chevron_right",
        "chevron_down",
        "folder",
        "file",
        "clock",
        "settings",
        "entity",
        "hierarchy",
        "eye",
        "eye_off",
        "lock",
        "unlock",
        "move",
        "rotate",
        "scale",
        "select",
        "grid",
        "camera",
        "reset",
        "link",
        "image",
        "mesh",
        "audio",
        "script",
        "material",
        "list",
        "play",
        "pause",
        "stop",
        "step",
        "terminal",
        "info",
        "warning",
        "error",
        "filter",
        "trash",
        "export",
        "command",
        "tasks",
        "bell",
        "spinner",
        "sidebar",
        "save",
        "edit",
        "duplicate",
        "arrow_left",
        "arrow_right",
    ];
    for name in required {
        assert!(Icon::from_name(name).is_some(), "icon `{name}` is missing");
    }
    assert!(Icon::ALL.len() >= required.len());
}

#[test]
fn different_icons_have_different_drawings() {
    let mut paths: Vec<&str> = Icon::ALL.iter().map(|i| i.path()).collect();
    paths.sort_unstable();
    let before = paths.len();
    paths.dedup();
    assert_eq!(paths.len(), before, "two icons share one drawing");
}
