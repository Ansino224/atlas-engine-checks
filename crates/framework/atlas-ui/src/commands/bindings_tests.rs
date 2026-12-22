//! The binding table: layers, scopes, `when`, unbinding, conflicts, the text form and lookup.

use super::bindings::{BindingTable, ConflictKind, Layer, Resolution};
use super::chord::{Chord, Sequence};
use super::when::{Context, When};
use crate::errors::BINDINGS_DAMAGED;
use crate::test_support::Rng;

fn seq(text: &str) -> Sequence {
    Sequence::parse(text).unwrap()
}

fn chord(text: &str) -> Chord {
    Chord::parse(text).unwrap()
}

#[expect(clippy::unnecessary_wraps, reason = "reads as the argument of bind")]
fn when(text: &str) -> Option<When> {
    Some(When::parse(text).unwrap())
}

fn command(table: &BindingTable, chords: &[&str], ctx: &Context) -> Option<String> {
    let chords: Vec<Chord> = chords.iter().map(|c| chord(c)).collect();
    match table.resolve(&chords, ctx) {
        Resolution::Run(c) => Some(c.to_owned()),
        _ => None,
    }
}

#[test]
fn the_last_layer_wins() {
    let mut t = BindingTable::new();
    t.bind(Layer::Default, seq("Ctrl+P"), "app.palette", None, None);
    t.bind(Layer::User, seq("Ctrl+P"), "app.quick_open", None, None);
    let ctx = Context::new();
    assert_eq!(
        command(&t, &["Ctrl+P"], &ctx).as_deref(),
        Some("app.quick_open")
    );
    t.bind(Layer::Project, seq("Ctrl+P"), "project.find", None, None);
    assert_eq!(
        command(&t, &["Ctrl+P"], &ctx).as_deref(),
        Some("project.find")
    );
    // Adding to a lower layer afterwards does not change the winner.
    t.bind(Layer::Default, seq("Ctrl+P"), "late.default", None, None);
    assert_eq!(
        command(&t, &["Ctrl+P"], &ctx).as_deref(),
        Some("project.find")
    );
}

#[test]
fn inside_a_layer_the_later_binding_wins() {
    let mut t = BindingTable::new();
    t.bind(Layer::User, seq("F5"), "a.one", None, None);
    t.bind(Layer::User, seq("F5"), "a.two", None, None);
    assert_eq!(
        command(&t, &["F5"], &Context::new()).as_deref(),
        Some("a.two")
    );
}

#[test]
fn when_decides_which_binding_applies() {
    let mut t = BindingTable::new();
    t.bind(
        Layer::Default,
        seq("Delete"),
        "scene.delete",
        None,
        when("panel.focused == 'hierarchy'"),
    );
    t.bind(
        Layer::Default,
        seq("Delete"),
        "assets.delete",
        None,
        when("panel.focused == 'assets'"),
    );
    let mut ctx = Context::new();
    assert_eq!(command(&t, &["Delete"], &ctx), None);
    ctx.set_str("panel.focused", "assets");
    assert_eq!(
        command(&t, &["Delete"], &ctx).as_deref(),
        Some("assets.delete")
    );
    ctx.set_str("panel.focused", "hierarchy");
    assert_eq!(
        command(&t, &["Delete"], &ctx).as_deref(),
        Some("scene.delete")
    );
}

#[test]
fn the_active_scope_comes_before_the_global_binding() {
    let mut t = BindingTable::new();
    t.bind(Layer::Project, seq("Escape"), "selection.clear", None, None);
    t.bind(
        Layer::Default,
        seq("Escape"),
        "menu.close",
        Some("menu"),
        None,
    );
    let mut ctx = Context::new();
    assert_eq!(
        command(&t, &["Escape"], &ctx).as_deref(),
        Some("selection.clear")
    );
    ctx.set_str("scope", "menu");
    assert_eq!(
        command(&t, &["Escape"], &ctx).as_deref(),
        Some("menu.close")
    );
}

#[test]
fn unbind_in_a_higher_layer_removes_a_lower_binding_only() {
    let mut t = BindingTable::new();
    t.bind(Layer::Default, seq("Ctrl+Z"), "edit.undo", None, None);
    t.bind(Layer::Default, seq("Ctrl+Y"), "edit.redo", None, None);
    t.unbind(Layer::User, &seq("Ctrl+Z"), "edit.undo");
    let ctx = Context::new();
    assert_eq!(command(&t, &["Ctrl+Z"], &ctx), None);
    assert_eq!(command(&t, &["Ctrl+Y"], &ctx).as_deref(), Some("edit.redo"));
    // A project binding added after the unbind works again.
    t.bind(Layer::Project, seq("Ctrl+Z"), "edit.undo", None, None);
    assert_eq!(command(&t, &["Ctrl+Z"], &ctx).as_deref(), Some("edit.undo"));
}

#[test]
fn rebind_moves_a_command_in_its_layer_and_chord_for_follows() {
    let mut t = BindingTable::new();
    t.bind(
        Layer::Default,
        seq("Ctrl+Shift+P"),
        "app.palette",
        None,
        None,
    );
    let ctx = Context::new();
    assert_eq!(t.chord_for("app.palette", &ctx), Some(seq("Ctrl+Shift+P")));
    t.rebind(Layer::User, "app.palette", seq("F1"));
    assert_eq!(t.chord_for("app.palette", &ctx), Some(seq("F1")));
    assert_eq!(command(&t, &["Ctrl+Shift+P"], &ctx), None);
    assert_eq!(command(&t, &["F1"], &ctx).as_deref(), Some("app.palette"));
    t.rebind(Layer::User, "app.palette", seq("F2"));
    assert_eq!(command(&t, &["F1"], &ctx), None);
    assert_eq!(t.chord_for("nothing.here", &ctx), None);
}

#[test]
fn a_first_chord_of_a_sequence_is_a_prefix() {
    let mut t = BindingTable::new();
    t.bind(
        Layer::Default,
        seq("Ctrl+K Ctrl+S"),
        "app.shortcuts",
        None,
        None,
    );
    let ctx = Context::new();
    assert_eq!(t.resolve(&[chord("Ctrl+K")], &ctx), Resolution::Prefix);
    assert_eq!(
        command(&t, &["Ctrl+K", "Ctrl+S"], &ctx).as_deref(),
        Some("app.shortcuts")
    );
    assert_eq!(
        t.resolve(&[chord("Ctrl+K"), chord("Ctrl+D")], &ctx),
        Resolution::None
    );
    assert_eq!(t.resolve(&[chord("Ctrl+J")], &ctx), Resolution::None);
}

#[test]
fn conflicts_need_the_same_layer_scope_and_overlapping_when() {
    let mut t = BindingTable::new();
    t.bind(Layer::User, seq("F5"), "a.one", None, None);
    t.bind(Layer::User, seq("F5"), "a.two", None, None);
    t.bind(Layer::User, seq("F6"), "b.one", None, when("x == 'a'"));
    t.bind(Layer::User, seq("F6"), "b.two", None, when("x == 'b'"));
    t.bind(Layer::User, seq("F7"), "c.one", None, when("p"));
    t.bind(Layer::User, seq("F7"), "c.two", None, when("!p"));
    t.bind(Layer::User, seq("F8"), "d.one", None, when("p || q"));
    t.bind(Layer::User, seq("F8"), "d.two", None, when("!p"));
    t.bind(Layer::Default, seq("F9"), "e.one", None, None);
    t.bind(Layer::User, seq("F9"), "e.two", None, None);
    t.bind(Layer::User, seq("F10"), "f.one", Some("menu"), None);
    t.bind(Layer::User, seq("F10"), "f.two", None, None);
    t.bind(Layer::User, seq("Ctrl+K"), "g.one", None, None);
    t.bind(Layer::User, seq("Ctrl+K Ctrl+S"), "g.two", None, None);
    let found: Vec<(String, String, ConflictKind)> = t
        .conflicts()
        .into_iter()
        .map(|c| (c.first.command, c.second.command, c.kind))
        .collect();
    assert_eq!(
        found,
        vec![
            ("a.one".into(), "a.two".into(), ConflictKind::SameChord),
            ("d.one".into(), "d.two".into(), ConflictKind::SameChord),
            ("g.one".into(), "g.two".into(), ConflictKind::Prefix),
        ]
    );
}

#[test]
fn the_text_form_reads_back_and_prints_canonically() {
    let text = "atlas-bindings 1\n\
default bind Ctrl+Shift+P => app.palette\n\
default bind Ctrl+K Ctrl+S => app.shortcuts scope editor when !editing\n\
user unbind Ctrl+Z => edit.undo\n\
project bind F5 => play.start when panel.focused == 'viewport' && !play\n";
    let t = BindingTable::from_text(text).unwrap();
    assert_eq!(t.to_text(), text);
    assert_eq!(
        BindingTable::from_text(&t.to_text()).unwrap().to_text(),
        text
    );
    let with_comments = format!("# keys\n\n{text}");
    assert_eq!(
        BindingTable::from_text(&with_comments).unwrap().to_text(),
        text
    );
}

#[test]
fn damaged_text_is_refused_with_the_line() {
    for (text, line) in [
        ("", 1),
        ("atlas-bindings 2\n", 1),
        ("atlas-bindings 1\nnobody bind F5 => a.b\n", 2),
        ("atlas-bindings 1\nuser push F5 => a.b\n", 2),
        ("atlas-bindings 1\nuser bind F5 a.b\n", 2),
        ("atlas-bindings 1\nuser bind Hyper+F5 => a.b\n", 2),
        ("atlas-bindings 1\nuser bind F5 =>\n", 2),
        ("atlas-bindings 1\nuser bind F5 => a.b when &&\n", 2),
        (
            "atlas-bindings 1\nuser bind F5 => a.b\nuser bind F6 => Not A Command\n",
            3,
        ),
    ] {
        let err = BindingTable::from_text(text).unwrap_err();
        assert_eq!(err.code(), BINDINGS_DAMAGED.code, "{text:?}");
        assert!(
            err.to_string().contains(&format!("line {line}")),
            "{text:?}: {err}"
        );
    }
}

#[test]
fn layer_order_is_the_same_for_any_insertion_order() {
    // The winner depends on layers and on the order inside a layer, not on how layers interleave.
    for seed in 0..100 {
        let mut rng = Rng(seed);
        let layers = [Layer::Default, Layer::User, Layer::Project];
        let mut ops: Vec<(Layer, String)> = (0..6)
            .map(|i| (layers[rng.below(3) as usize], format!("c.n{i}")))
            .collect();
        let mut t = BindingTable::new();
        for (l, c) in &ops {
            t.bind(*l, seq("F5"), c, None, None);
        }
        // Expected: highest layer, then the latest of it.
        ops.reverse();
        let best = ops.iter().max_by_key(|(l, _)| *l).unwrap();
        let top: Vec<_> = ops.iter().filter(|(l, _)| *l == best.0).collect();
        let expected = &top[0].1; // reversed, so the first is the latest inserted
        assert_eq!(
            command(&t, &["F5"], &Context::new()).as_deref(),
            Some(expected.as_str()),
            "seed {seed}"
        );
    }
}

fn nth_chord(k: u32) -> String {
    let letter = char::from(b'a' + (k % 26) as u8);
    format!("{}+{letter}", if k < 26 { "Ctrl" } else { "Alt" })
}

#[test]
fn lookup_finds_one_binding_among_a_thousand() {
    let mut t = BindingTable::new();
    for i in 0..1000u32 {
        let text = format!("{} {}", nth_chord(i % 52), nth_chord(i / 52));
        t.bind(Layer::Default, seq(&text), &format!("cmd.n{i}"), None, None);
    }
    assert_eq!(t.len(), 1000);
    let first = nth_chord(0);
    assert_eq!(
        command(&t, &[&first, &first], &Context::new()).as_deref(),
        Some("cmd.n0")
    );
    assert_eq!(
        t.resolve(&[chord(&first)], &Context::new()),
        Resolution::Prefix
    );
}
