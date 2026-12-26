//! Scales: monotonic, on the base unit, and the same under every density.

#![expect(
    clippy::float_cmp,
    reason = "the bezier control points are exact constants"
)]

use crate::tokens::{
    CanvasSize, Density, Duration, Easing, Elevation, FontFamily, IconSize, Radius, Space, State,
    TypeStep, Weight, ZLayer, BASE_UNIT,
};

#[test]
fn spacing_is_on_the_base_unit_or_half_of_it_and_strictly_increasing() {
    let px: Vec<u8> = Space::ALL.iter().map(|s| s.px()).collect();
    assert_eq!(px, [0, 2, 4, 8, 12, 16, 24, 32, 48]);
    assert!(px.windows(2).all(|w| w[0] < w[1]));
    for p in &px {
        assert!(p % (BASE_UNIT / 2) == 0, "{p} is off the half unit grid");
    }
    let names: Vec<&str> = Space::ALL.iter().map(|s| s.name()).collect();
    assert_eq!(
        names,
        ["none", "hair", "xs", "sm", "md", "lg", "xl", "2xl", "3xl"]
    );
}

#[test]
fn shifting_a_space_steps_along_the_scale_and_stops_at_the_ends() {
    assert_eq!(Space::Sm.shift(1), Space::Md);
    assert_eq!(Space::Sm.shift(-1), Space::Xs);
    assert_eq!(Space::Sm.shift(0), Space::Sm);
    assert_eq!(Space::None.shift(-3), Space::None);
    assert_eq!(Space::X3l.shift(5), Space::X3l);
    assert_eq!(Space::None.shift(2), Space::Xs);
    assert_eq!(Space::X3l.shift(-2), Space::Xl);
}

#[test]
fn density_sizes_grow_and_meet_the_target_rules() {
    let d = Density::ALL;
    assert_eq!(d.map(Density::row_height), [24, 32, 44]);
    assert_eq!(d.map(Density::control_height), [24, 32, 44]);
    assert_eq!(d.map(Density::space_shift), [0, 1, 2]);
    // Compact and comfortable share one type size: density changes room, not letter size.
    assert_eq!(d.map(Density::font_bump), [0, 0, 2]);
    assert_eq!(d.map(Density::list_row_height), [32, 38, 48]);
    assert_eq!(d.map(Density::group_header_height), [28, 32, 40]);
    assert_eq!(d.map(Density::nav_item_height), [28, 32, 44]);
    assert_eq!(d.map(Density::palette_input_height), [48, 52, 60]);
    for x in d {
        // Every row-like height holds a body line and is a multiple of the half unit.
        for h in [
            x.row_height(),
            x.list_row_height(),
            x.group_header_height(),
            x.nav_item_height(),
            x.palette_input_height(),
        ] {
            assert!(h >= TypeStep::Body.line_height(x) + 4, "{x:?} {h}");
            assert_eq!(h % (BASE_UNIT / 2), 0);
        }
        assert!(x.list_row_height() >= x.row_height());
    }
    assert!(
        d.iter().all(|x| x.control_height() >= 24),
        "WCAG 2.2 target minimum 24 px"
    );
    assert!(d.windows(2).all(|w| w[0].row_height() < w[1].row_height()));
    assert_eq!(d.map(Density::name), ["compact", "comfortable", "touch"]);
    assert_eq!(Density::from_name("touch"), Some(Density::Touch));
    assert_eq!(Density::from_name("huge"), None);
}

#[test]
fn type_scale_is_increasing_and_line_height_exceeds_size() {
    for density in Density::ALL {
        let mut last = 0;
        for step in TypeStep::ALL {
            let (size, line) = (step.size(density), step.line_height(density));
            assert!(size >= last, "{step:?} {density:?}");
            assert!(line > size, "line height must exceed size: {step:?}");
            last = size;
        }
    }
    assert_eq!(TypeStep::Caption.size(Density::Compact), 11);
    assert_eq!(TypeStep::Body.size(Density::Compact), 13);
    assert_eq!(TypeStep::Body.size(Density::Comfortable), 13);
    assert_eq!(TypeStep::Body.size(Density::Touch), 15);
    assert_eq!(TypeStep::Subtitle.size(Density::Compact), 14);
    assert_eq!(TypeStep::Subtitle.size(Density::Touch), 16);
    assert_eq!(TypeStep::Title.size(Density::Touch), 16);
    assert_eq!(TypeStep::Display.size(Density::Touch), 28);
    assert_eq!(TypeStep::Heading.size(Density::Touch), 20);
    assert_eq!(TypeStep::Body.line_height(Density::Compact), 18);
    assert_eq!(TypeStep::Body.line_height(Density::Touch), 20);
    assert_eq!(TypeStep::Title.line_height(Density::Touch), 24);
    assert_eq!(TypeStep::Display.line_height(Density::Compact), 36);
    let names: Vec<&str> = TypeStep::ALL.iter().map(|s| s.name()).collect();
    assert_eq!(
        names,
        ["caption", "label", "body", "subtitle", "title", "heading", "display"]
    );
    // The label is the body size, and a theme's bump leaves it alone.
    assert_eq!(TypeStep::Label.size(Density::Compact), 13);
    assert_eq!(TypeStep::Label.size_bumped(Density::Compact, 1), 13);
    assert_eq!(TypeStep::Label.line_height_bumped(Density::Compact, 1), 18);
    assert_eq!(TypeStep::Body.size_bumped(Density::Compact, 1), 14);
}

#[test]
fn radii_are_small_and_ordered() {
    let px = [
        Radius::None,
        Radius::Sm,
        Radius::Md,
        Radius::Lg,
        Radius::Xl,
        Radius::X2l,
    ]
    .map(Radius::px);
    assert_eq!(px, [0, 3, 4, 6, 8, 10]);
    assert!(px.windows(2).all(|w| w[0] < w[1]));
    // Controls stop at 6 px, floating panels at 10 px.
    assert!(Radius::Lg.px() <= 6 && Radius::X2l.px() <= 10);
    assert_eq!(Radius::Full.px(), 255);
    let names: Vec<&str> = Radius::ALL.iter().map(|s| s.name()).collect();
    assert_eq!(names, ["none", "sm", "md", "lg", "xl", "2xl", "full"]);
}

#[test]
fn weights_families_and_letter_spacing_are_tokens() {
    let w = Weight::ALL.map(Weight::value);
    assert_eq!(w, [400, 500, 600]);
    let names: Vec<&str> = Weight::ALL.iter().map(|x| x.name()).collect();
    assert_eq!(names, ["regular", "medium", "semibold"]);
    assert_eq!(FontFamily::ALL.len(), 2);
    assert_eq!(FontFamily::Ui.name(), "ui");
    assert_eq!(FontFamily::Mono.name(), "mono");
    // The fallback stacks end in a generic family so text never has no font at all.
    assert!(FontFamily::Ui.stack().ends_with("sans-serif"));
    assert!(FontFamily::Mono.stack().ends_with("monospace"));
    assert!(FontFamily::Ui.stack().contains("system-ui"));
    // Small text opens up a little, large text tightens: thousandths of an em.
    let ls = TypeStep::ALL.map(TypeStep::letter_spacing_milli);
    assert_eq!(ls, [10, 0, 0, -5, -10, -15, -20]);
}

#[test]
fn elevation_grows_with_level_and_only_floating_layers_cast_a_shadow() {
    let levels = Elevation::ALL;
    assert_eq!(Elevation::Flat.shadow().blur, 0);
    assert_eq!(Elevation::Flat.shadow().alpha_pct, 0);
    for pair in levels.windows(2) {
        let (a, b) = (pair[0].shadow(), pair[1].shadow());
        assert!(a.blur <= b.blur && a.offset_y <= b.offset_y && a.alpha_pct <= b.alpha_pct);
    }
    // Panels and cards are flat: a surface step, never a shadow.
    assert_eq!(Elevation::Raised.shadow(), Elevation::Flat.shadow());
    assert_eq!(Elevation::Menu.shadow().offset_y, 4);
    assert_eq!(Elevation::Menu.shadow().blur, 16);
    assert_eq!(Elevation::Menu.shadow().alpha_pct, 40);
    assert_eq!(Elevation::Dialog.shadow().offset_y, 12);
    assert_eq!(Elevation::Dialog.shadow().blur, 32);
    assert_eq!(Elevation::Dialog.shadow().alpha_pct, 45);
    assert_eq!(Elevation::Toast.shadow(), Elevation::Dialog.shadow());
    assert!(
        levels.iter().all(|l| l.shadow().alpha_pct <= 50),
        "no heavy shadows"
    );
    let names: Vec<&str> = levels.iter().map(|s| s.name()).collect();
    assert_eq!(names, ["flat", "raised", "menu", "dialog", "toast"]);
}

#[test]
fn motion_is_short_and_reduced_motion_removes_it() {
    let ms = Duration::ALL.map(|d| d.ms(false));
    assert_eq!(ms, [0, 60, 80, 120, 180]);
    // Colour changes under the pointer stay at or below 60 ms; nothing exceeds 180 ms.
    assert!(Duration::Hover.ms(false) <= 60);
    assert!(ms.iter().all(|m| *m <= 180));
    for d in Duration::ALL {
        assert_eq!(d.ms(true), 0);
    }
    let names: Vec<&str> = Duration::ALL.iter().map(|s| s.name()).collect();
    assert_eq!(names, ["instant", "hover", "fast", "base", "slow"]);
    for e in Easing::ALL {
        let [x1, _, x2, _] = e.bezier();
        assert!(
            (0.0..=1.0).contains(&x1) && (0.0..=1.0).contains(&x2),
            "x points in 0..1"
        );
    }
    assert_eq!(Easing::Linear.bezier(), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(Easing::Standard.bezier(), [0.2, 0.0, 0.0, 1.0]);
    assert_eq!(Easing::Decelerate.bezier(), [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(Easing::Accelerate.bezier(), [0.3, 0.0, 1.0, 1.0]);
    let names: Vec<&str> = Easing::ALL.iter().map(|s| s.name()).collect();
    assert_eq!(names, ["linear", "standard", "decelerate", "accelerate"]);
}

#[test]
fn layers_are_strictly_ordered_and_transient_ui_is_on_top() {
    let all = ZLayer::ALL;
    assert!(all.windows(2).all(|w| w[0].z() < w[1].z()));
    assert!(ZLayer::Tooltip.z() > ZLayer::Dialog.z());
    assert!(ZLayer::Menu.z() > ZLayer::Content.z());
    assert!(ZLayer::Scrim.z() < ZLayer::Dialog.z() && ZLayer::Scrim.z() > ZLayer::Popover.z());
    assert_eq!(ZLayer::Content.z(), 0);
    assert_eq!(ZLayer::Drag.z(), 900);
    let names: Vec<&str> = all.iter().map(|s| s.name()).collect();
    assert_eq!(
        names,
        [
            "content", "sticky", "floating", "menu", "popover", "scrim", "dialog", "toast",
            "tooltip", "drag"
        ]
    );
}

#[test]
fn icon_sizes_follow_the_16_pixel_grid() {
    let px = IconSize::ALL.map(IconSize::px);
    assert_eq!(px, [12, 16, 20, 24, 32]);
    // Thin line icons: 1.5 px stroke on the 16 px grid (tenths of a pixel).
    assert_eq!(IconSize::GRID, 16);
    assert_eq!(IconSize::Sm.stroke_tenths(), 15);
    assert_eq!(
        IconSize::ALL.map(IconSize::stroke_tenths),
        [12, 15, 15, 20, 20]
    );
    let names: Vec<&str> = IconSize::ALL.iter().map(|s| s.name()).collect();
    assert_eq!(names, ["xs", "sm", "md", "lg", "xl"]);
}

#[test]
fn states_have_unique_names_that_read_back() {
    let mut names: Vec<&str> = State::ALL.iter().map(|s| s.name()).collect();
    assert_eq!(
        names,
        ["rest", "hover", "pressed", "focused", "disabled", "selected", "error", "loading"]
    );
    for s in State::ALL {
        assert_eq!(State::from_name(s.name()), Some(s));
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), State::ALL.len());
    assert_eq!(State::from_name("active"), None);
}

/// The canvas size table of the visual language (section 5.6): `(name, pixels)` per row.
fn canvas_table() -> Vec<(String, u16)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/design/studio/studio-visual-language.md");
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let Some(start) = text.find("**Canvas size tokens**") else {
        return Vec::new();
    };
    text[start..]
        .lines()
        .skip_while(|l| !l.starts_with('|'))
        .take_while(|l| l.starts_with('|'))
        .filter_map(|l| {
            let cells: Vec<&str> = l.split('|').map(str::trim).collect();
            let name = cells.get(1)?.strip_prefix('`')?.strip_suffix('`')?;
            Some((name.to_owned(), cells.get(2)?.parse().ok()?))
        })
        .collect()
}

#[test]
fn canvas_sizes_match_the_visual_language() {
    let table = canvas_table();
    let tokens: Vec<(String, u16)> = CanvasSize::ALL
        .iter()
        .map(|s| (s.name().to_owned(), s.px()))
        .collect();
    assert_eq!(
        table, tokens,
        "the canvas size table of studio-visual-language 5.6 and CanvasSize differ"
    );
    for s in CanvasSize::ALL {
        assert_eq!(CanvasSize::from_name(s.name()), Some(s));
    }
    assert_eq!(CanvasSize::from_name("gutter"), None);
}

#[test]
fn hub_tokens_equal_the_visual_language() {
    // HS-15d: the proposed Hub tokens (hub.md section 11) are in the canvas table and in
    // `CanvasSize`, with the values the visual language proposed.
    let hub = [
        ("hub-row", 64),
        ("hub-list", 400),
        ("hub-thumb", 96),
        ("hub-open", 40),
        ("hub-block-pad", 20),
        ("hub-key", 96),
        ("hub-fact", 260),
        ("hub-monogram", 84),
        ("hub-break-wide", 1100),
        ("hub-break-picture", 960),
        ("hub-break-list", 760),
    ];
    let table = canvas_table();
    for (name, px) in hub {
        let token = CanvasSize::from_name(name).map(CanvasSize::px);
        assert_eq!(token, Some(px), "{name} in CanvasSize");
        assert!(
            table.contains(&(name.to_owned(), px)),
            "{name} {px} in the table"
        );
    }
}
