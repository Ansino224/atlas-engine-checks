//! The style pass: state flags, theme and density switches, variants and overrides, no allocation.

use atlas_ui_style::color::Rgba;
use atlas_ui_style::component::{resolve_flags, StateFlags};
use atlas_ui_style::theme::Theme;
use atlas_ui_style::tokens::Density;
use atlas_ui_style::Component;

use crate::test_support::{at, screen};
use crate::{Dirty, NodeKind, StyleOverrides, UiTree, Variant};

const NAMES: [&str; 4] = ["a", "b", "c", "d"];

fn styled() -> UiTree {
    let mut tree = UiTree::new();
    tree.reconcile(&screen(&NAMES)).unwrap();
    tree
}

#[test]
fn state_flags_change_marks_style_and_paint_on_that_node_only() {
    let mut tree = styled();
    let first = tree.style_pass();
    assert_eq!(first.resolved, 6, "root, group and four labels");
    tree.clear_dirty_all();
    let b = at(&tree, &["root", "group", "b"]);

    tree.set_flags(b, StateFlags::HOVER).unwrap();
    for name in ["a", "c", "d"] {
        assert_eq!(
            tree.dirty(at(&tree, &["root", "group", name])),
            Some(Dirty::NONE)
        );
    }
    assert_eq!(tree.dirty(b), Some(Dirty::STYLE.with(Dirty::PAINT)));

    let stats = tree.style_pass();
    assert_eq!(stats.resolved, 1);
    let expected = resolve_flags(
        NodeKind::Label.default_component(),
        StateFlags::HOVER,
        &Theme::dark(),
        Density::Compact,
    );
    assert_eq!(tree.style(b), Some(&expected));
    assert!(
        !tree.dirty(b).unwrap().contains(Dirty::STYLE),
        "the pass clears its bit"
    );
    assert!(
        tree.dirty(b).unwrap().contains(Dirty::PAINT),
        "the painter clears its own"
    );
}

#[test]
fn a_theme_switch_revalidates_only_visible_dirty_nodes_and_never_rebuilds_the_tree() {
    let mut tree = styled();
    tree.style_pass();
    let handles: Vec<_> = NAMES
        .iter()
        .map(|n| at(&tree, &["root", "group", n]))
        .collect();
    let hidden = handles[3];
    let hidden_before = *tree.style(hidden).unwrap();
    tree.set_visible(hidden, false).unwrap();
    tree.clear_dirty_all();
    let version = tree.theme_version();

    tree.set_theme(Theme::light());
    assert_ne!(tree.theme_version(), version);
    assert_eq!(
        tree.dirty(handles[0]),
        Some(Dirty::NONE),
        "no bit is set by the switch"
    );
    let stats = tree.style_pass();
    assert_eq!(stats.resolved, 5, "root, group and three visible labels");
    let light = resolve_flags(
        Component::SectionLabel,
        StateFlags::NONE,
        &Theme::light(),
        Density::Compact,
    );
    assert_eq!(tree.style(handles[0]), Some(&light));
    assert_eq!(
        tree.style(hidden),
        Some(&hidden_before),
        "hidden nodes wait"
    );
    for (name, handle) in NAMES.iter().zip(&handles) {
        assert_eq!(at(&tree, &["root", "group", name]), *handle, "same nodes");
    }
    assert_eq!(tree.len(), 6);

    // A second pass has nothing to do.
    assert_eq!(tree.style_pass().resolved, 0);
    // Showing the hidden node revalidates it, and only it.
    tree.set_visible(hidden, true).unwrap();
    assert_eq!(tree.style_pass().resolved, 1);
    assert_eq!(tree.style(hidden), Some(&light));
}

#[test]
fn a_density_switch_revalidates_lazily_and_changes_sizes() {
    let mut tree = styled();
    tree.style_pass();
    let a = at(&tree, &["root", "group", "a"]);
    let compact = *tree.style(a).unwrap();
    tree.set_density(Density::Touch);
    assert_eq!(tree.style_pass().resolved, 6);
    assert_eq!(
        tree.style(a),
        Some(&resolve_flags(
            Component::SectionLabel,
            StateFlags::NONE,
            &Theme::dark(),
            Density::Touch
        ))
    );
    assert_ne!(tree.style(a), Some(&compact));
    // Setting what is already set is not a switch.
    let version = tree.theme_version();
    tree.set_density(Density::Touch);
    tree.set_theme(Theme::dark());
    assert_eq!(tree.theme_version(), version);
}

#[test]
fn variants_and_node_overrides_apply_after_the_theme_in_that_order() {
    let mut tree = UiTree::new();
    let red = Rgba::rgb(200, 0, 0);
    let blue = Rgba::rgb(0, 0, 200);
    let variant = Variant::named("alert");
    tree.define_variant(
        variant,
        StyleOverrides {
            bg: Some(red),
            fg: Some(red),
            ..StyleOverrides::NONE
        },
    );
    let decl = crate::Decl::named("root", NodeKind::Panel)
        .child(crate::Decl::named("plain", NodeKind::Label))
        .child(crate::Decl::named("v", NodeKind::Label).variant(variant))
        .child(
            crate::Decl::named("o", NodeKind::Label)
                .variant(variant)
                .overrides(StyleOverrides {
                    fg: Some(blue),
                    ..StyleOverrides::NONE
                }),
        );
    tree.reconcile(&decl).unwrap();
    tree.style_pass();
    let plain = *tree.style(at(&tree, &["root", "plain"])).unwrap();
    let v = *tree.style(at(&tree, &["root", "v"])).unwrap();
    let o = *tree.style(at(&tree, &["root", "o"])).unwrap();
    assert_ne!(plain.bg, red);
    assert_eq!((v.bg, v.fg), (red, red));
    assert_eq!((o.bg, o.fg), (red, blue));
    assert_eq!(
        plain.pad_x, v.pad_x,
        "untouched fields keep the theme value"
    );
}

#[test]
fn a_declared_component_beats_the_default_of_the_kind() {
    let mut tree = UiTree::new();
    let decl = crate::Decl::named("root", NodeKind::Panel)
        .child(crate::Decl::named("go", NodeKind::Button).component(Component::ButtonPrimary))
        .child(crate::Decl::named("plain", NodeKind::Button));
    tree.reconcile(&decl).unwrap();
    tree.style_pass();
    let go = at(&tree, &["root", "go"]);
    let plain = at(&tree, &["root", "plain"]);
    assert_eq!(tree.component(go), Some(Component::ButtonPrimary));
    assert_eq!(tree.component(plain), Some(Component::ButtonSecondary));
    assert_ne!(tree.style(go), tree.style(plain));
}

#[test]
fn the_style_pass_does_not_allocate_in_the_steady_state() {
    // `unsafe` is forbidden, so no counting allocator: the capacities of every column, scratch
    // buffer and table are the footprint, and they must not move while the tree is in use.
    let mut tree = styled();
    tree.style_pass();
    tree.clear_dirty_all();
    let footprint = tree.capacity_signature();
    let handles: Vec<_> = NAMES
        .iter()
        .map(|n| at(&tree, &["root", "group", n]))
        .collect();
    let decl = screen(&NAMES);
    for round in 0..20_u32 {
        for (i, handle) in handles.iter().enumerate() {
            let flags = if (round + i as u32).is_multiple_of(2) {
                StateFlags::HOVER
            } else {
                StateFlags::SELECTED
            };
            tree.set_flags(*handle, flags).unwrap();
        }
        tree.set_theme(if round % 2 == 0 {
            Theme::light()
        } else {
            Theme::dark()
        });
        tree.set_density(if round % 3 == 0 {
            Density::Touch
        } else {
            Density::Compact
        });
        tree.style_pass();
        tree.reconcile(&decl).unwrap();
        tree.clear_dirty_all();
    }
    assert_eq!(tree.capacity_signature(), footprint);
}

#[test]
fn touched_lists_restyled_and_relaid_nodes_while_tracked() {
    let mut tree = styled();
    let mut out = Vec::new();
    tree.style_pass();
    tree.take_touched(&mut out);
    assert!(out.is_empty(), "nothing is kept until a host asks");
    tree.track_touched(true);
    let b = at(&tree, &["root", "group", "b"]);
    let c = at(&tree, &["root", "group", "c"]);
    tree.set_flags(b, StateFlags::HOVER).unwrap();
    tree.style_pass();
    let mut style = tree.layout_style(c).unwrap().clone();
    tree.set_layout_style(c, style.clone()).unwrap();
    style.grow = 2.0;
    tree.set_layout_style(c, style).unwrap();
    tree.take_touched(&mut out);
    assert_eq!(
        out,
        [b, c],
        "the restyled node, then the one with a new layout style"
    );
    tree.take_touched(&mut out);
    assert!(out.is_empty(), "taken once");
    tree.track_touched(false);
    tree.set_flags(b, StateFlags::NONE).unwrap();
    tree.style_pass();
    tree.take_touched(&mut out);
    assert!(out.is_empty());
}
