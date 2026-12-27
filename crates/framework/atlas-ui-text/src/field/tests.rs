//! Text field scenarios through the interaction-script harness: typing, selecting with the
//! keyboard and the pointer, the clipboard, undo, commit and revert, scrolling, the number,
//! password, read-only and disabled fields, the caret blink and the composition.

#![expect(
    clippy::float_cmp,
    reason = "the scroll rule gives exact values on these whole numbers"
)]

use atlas_ui::input::ImeEvent;
use atlas_ui::widgets::{FieldInput, FieldKind, WidgetEvent};

use super::tests_support::{surface, Surface};
use super::view::keep_visible;
use super::{FieldEvent, FieldMode, FieldSpec, NumberSpec};

fn plain(value: &str) -> Surface {
    surface(FieldKind::Text, FieldSpec::default(), value, false)
}

/// Focuses field `f` with a press at the end of its text.
fn focus(s: &mut Surface) {
    let at = s.rect("f");
    s.run(&format!(
        "move {} {}; down left; up left; wait 1000",
        at.x + at.w - 2.0,
        at.y + at.h / 2.0
    ));
}

#[test]
fn typing_inserts_at_the_caret_and_reports_each_change() {
    let mut s = plain("");
    focus(&mut s);
    s.run("expect focus f; text he; text llo; expect text f hello; expect selection f 5 5");
    assert_eq!(
        s.field_log(),
        vec!["field changed f he", "field changed f hello"]
    );
    s.run(
        "key Left; key Left; text X; expect text f helXlo; key Home; text >; expect text f >helXlo",
    );
    s.run("key End; key Backspace; key ctrl+Backspace; expect text f >");
}

#[test]
fn the_keyboard_moves_and_selects_by_cluster_and_by_word() {
    let mut s = plain("one two three");
    focus(&mut s);
    s.run("expect selection f 13 13; key shift+Left; key shift+Left; expect selection f 11 13");
    s.run("key ctrl+Left; expect selection f 8 8; key ctrl+shift+Left; expect selection f 4 8");
    s.run("key Home; expect selection f 0 0; key shift+End; expect selection f 0 13");
    s.run("key Right; expect selection f 13 13; key ctrl+a; expect selection f 0 13");
    s.run("key Home; key ctrl+Delete; expect text f two three; key End; key ctrl+Backspace");
    assert_eq!(s.host.borrow().fields.text(s.key("f")), Some("two "));
}

#[test]
fn the_pointer_places_the_caret_drags_a_selection_and_counts_clicks() {
    let mut s = plain("one two three");
    focus(&mut s);
    let (a, b) = (s.at_index(1), s.at_index(6));
    s.run(&format!("{a}; down left; up left; expect selection f 1 1"));
    s.run(&format!(
        "wait 1000; {a}; down left; {b}; up left; expect selection f 1 6"
    ));
    s.run(&format!(
        "wait 1000; {b}; down left; up left; down left; up left; expect selection f 4 7"
    ));
    s.run("down left; up left; expect selection f 0 13");
    // Shift extends from the anchor the pointer set.
    s.run(&format!(
        "wait 1000; {a}; down left; up left; {b}; key shift+Home"
    ));
    s.run("expect selection f 0 1");
}

#[test]
fn copy_cut_and_paste_go_through_the_clipboard() {
    let mut s = plain("one two");
    focus(&mut s);
    s.run("key ctrl+shift+Left; key ctrl+c; key End; key ctrl+v; expect text f one twotwo");
    assert_eq!(s.host.borrow().clip.0.as_deref(), Some("two"));
    s.run("key Home; key shift+Right; key shift+Right; key shift+Right; key ctrl+x; expect text f  twotwo");
    assert_eq!(s.host.borrow().clip.0.as_deref(), Some("one"));
    // Nothing selected: copy and cut leave the clipboard alone.
    s.run("key ctrl+c; key ctrl+x; expect text f  twotwo");
    assert_eq!(s.host.borrow().clip.0.as_deref(), Some("one"));
}

#[test]
fn undo_and_redo_keys_follow_the_typing_groups() {
    let mut s = plain("");
    focus(&mut s);
    s.run("text a; wait 10; text b; wait 2000; text c; wait 10; text d; expect text f abcd");
    s.run("key ctrl+z; expect text f ab; key ctrl+z; expect text f ; key ctrl+y; expect text f ab");
    s.run("key ctrl+shift+z; expect text f abcd; key ctrl+shift+z; expect text f abcd");
}

/// What the field `f` says of its edit.
fn settled(s: &Surface) -> bool {
    let f = s.run.names.key("f").unwrap();
    s.host.borrow().fields.is_settled(f)
}

fn declare(s: &Surface, value: &str) {
    let f = s.run.names.key("f").unwrap();
    let mut h = s.host.borrow_mut();
    let h = &mut *h;
    h.fields.declare(&h.bridge, f, FieldSpec::default(), value);
}

#[test]
fn a_committed_field_takes_the_value_an_undo_of_its_host_gives_back() {
    let mut s = plain("start");
    focus(&mut s);
    assert!(settled(&s), "just focused");
    s.run("text !");
    assert!(!settled(&s));
    // An edit in hand: what the host declares does not touch it.
    declare(&s, "other");
    s.run("expect text f start!; key Enter");
    assert!(settled(&s));
    // The host refused the commit and declares the value it declared before.
    declare(&s, "other");
    s.run("expect text f start!");
    declare(&s, "undone");
    s.run("expect text f undone; text ?; key ctrl+z; expect text f undone");
    assert!(!settled(&s), "the undo was of the text");
    s.run("key Escape; expect text f undone");
    assert!(settled(&s));
}

#[test]
fn enter_commits_escape_reverts_and_losing_focus_commits() {
    let mut s = plain("start");
    focus(&mut s);
    s.run("text !; key Enter; expect text f start!");
    assert!(s.field_log().contains(&"field committed f start!"));
    s.run("text ??; key Escape; expect text f start!");
    assert!(s.field_log().contains(&"field reverted f start!"));
    s.run("text +; focus g; expect focus g; expect text f start!+");
    assert!(s.field_log().contains(&"field committed f start!+"));
    // A value from the host replaces the text only while the field is not being edited.
    {
        let mut h = s.host.borrow_mut();
        let h = &mut *h;
        let f = s.run.names.key("f").unwrap();
        h.fields
            .declare(&h.bridge, f, FieldSpec::default(), "from host");
        assert_eq!(h.fields.text(f), Some("from host"));
    }
}

#[test]
fn the_caret_stays_visible_when_typing_past_the_width() {
    let mut s = plain("");
    focus(&mut s);
    let field = s.rect("f");
    s.run("text abcdefghijklmnopqrstuvwxyz0123456789");
    let scroll = s.host.borrow().fields.scroll(s.key("f")).unwrap();
    assert!(scroll > 0.0, "the text scrolled: {scroll}");
    let caret = s.part("caret").expect("a visible caret");
    assert!(
        caret.x >= field.x && caret.x + caret.w <= field.x + field.w,
        "{caret:?} in {field:?}"
    );
    s.run("key Home");
    assert_eq!(s.host.borrow().fields.scroll(s.key("f")), Some(0.0));
    let caret = s.part("caret").unwrap();
    assert!(caret.x >= field.x && caret.x < field.x + 10.0);
    // A selection piece is clipped to the box.
    s.run("key shift+End");
    let sel = s.part("sel0").expect("a selection piece");
    assert!(sel.x >= field.x && sel.x + sel.w <= field.x + field.w);
    assert!(s.part("sel1").is_none());
}

#[test]
fn the_scroll_moves_as_little_as_the_caret_needs() {
    // Inside: no move. Past the right edge: the caret lands at the right edge. Left of the
    // box: the caret lands at the left edge. Shorter text pulls the scroll back.
    assert_eq!(keep_visible(0.0, 50.0, 1.0, 200.0, 100.0), 0.0);
    assert_eq!(keep_visible(0.0, 150.0, 1.0, 200.0, 100.0), 51.0);
    assert_eq!(keep_visible(60.0, 30.0, 1.0, 200.0, 100.0), 30.0);
    assert_eq!(keep_visible(60.0, 70.0, 1.0, 120.0, 100.0), 21.0);
    assert_eq!(keep_visible(60.0, 10.0, 1.0, 40.0, 100.0), 0.0);
    assert_eq!(keep_visible(0.0, 99.0, 1.0, 200.0, 100.0), 0.0);
    assert_eq!(keep_visible(0.0, 100.0, 1.0, 200.0, 100.0), 1.0);
}

fn number(value: &str) -> Surface {
    let spec = FieldSpec {
        mode: FieldMode::Number(NumberSpec {
            min: 0.0,
            max: 10.0,
            step: 0.5,
        }),
        ..FieldSpec::default()
    };
    surface(FieldKind::Number, spec, value, false)
}

#[test]
fn a_number_field_clamps_steps_and_shows_text_that_is_not_a_number() {
    let mut s = number("2");
    focus(&mut s);
    s.run("key Up; expect text f 2.5; key Down; key Down; expect text f 1.5");
    s.run("key ctrl+a; text 99; key Enter; expect text f 10.0");
    assert!(s.field_log().contains(&"field committed f 10.0"));
    s.run("key Up; expect text f 10.0; key ctrl+a; text -3; key Enter; expect text f 0.0");
    s.run("key ctrl+a; text abc; key Enter; expect text f abc");
    assert!(s.host.borrow().fields.is_invalid(s.key("f")));
    assert!(s.run.widgets.access(s.key("f")).unwrap().invalid);
    assert!(
        !s.field_log().contains(&"field committed f abc"),
        "never committed"
    );
    s.run("key Down; expect text f 0.0");
    assert!(!s.host.borrow().fields.is_invalid(s.key("f")));
}

/// The resolved style of a part of field `f`.
fn part_style(s: &Surface, name: &str) -> atlas_ui_style::StyleValues {
    let local = atlas_ui::LocalKey::named(name);
    let n = s
        .tree
        .children(s.node("f"))
        .find(|c| s.tree.local_key(*c) == Some(local))
        .expect("the part exists");
    assert_eq!(s.tree.is_visible(n), Some(true), "{name} is shown");
    *s.tree.style(n).expect("the part is styled")
}

#[test]
fn selected_digits_stay_readable_in_every_theme() {
    use atlas_ui_style::{contrast_ratio, Accent, ColorRole, Theme};
    // The owner could not read a number while it was selected (L-studio-101): the digits keep
    // the field's text colour, so the selection under them must be a fill that colour reads on.
    let mut s = number("12.5");
    focus(&mut s);
    s.run("key ctrl+a; expect selection f 0 4");
    for base in [
        Theme::dark(),
        Theme::light(),
        Theme::high_contrast(),
        Theme::studio(),
    ] {
        for accent in Accent::ALL {
            let theme = base.with_accent(accent);
            let min = theme.kind.minimums();
            s.tree.set_theme(theme);
            s.tree.style_pass();
            let digits = part_style(&s, "text").fg;
            let fill = part_style(&s, "sel0").bg;
            let read = contrast_ratio(digits, fill);
            assert!(
                read >= min.text,
                "{:?} {accent:?}: digits {digits:?} on selection {fill:?} are {read:.2}:1, need {}",
                theme.kind,
                min.text
            );
            // And the selection still shows on the inside of the field.
            let seen = contrast_ratio(fill, theme.color(ColorRole::BgInput));
            assert!(
                seen >= min.fill,
                "{:?} {accent:?}: selection {seen:.2}:1 on the field",
                theme.kind
            );
        }
    }
}

#[test]
fn field_value_reads_in_the_text_tone_and_placeholder_in_tertiary() {
    use atlas_ui_style::{resolve, Accent, ColorRole, Component, State, Theme};
    // Every value was drawn as a section label (caption step, tertiary tone): the owner found
    // edited numbers hard to read. A value is body text in the primary tone; only the hint of
    // an empty field is tertiary (studio-visual-language 4.2 and 6.2).
    let mut s = plain("Crate");
    let check = |s: &mut Surface, value_in_f: bool| {
        for base in [
            Theme::dark(),
            Theme::light(),
            Theme::high_contrast(),
            Theme::studio(),
        ] {
            for accent in Accent::ALL {
                let theme = base.with_accent(accent);
                s.tree.set_theme(theme);
                s.tree.style_pass();
                let body = resolve(
                    Component::TextField,
                    State::Rest,
                    &theme,
                    s.tree.style_context().density(),
                );
                let (text, hint) = (
                    theme.color(ColorRole::Text),
                    theme.color(ColorRole::TextTertiary),
                );
                let f = part_style(s, "text");
                let want = if value_in_f { text } else { hint };
                assert_eq!(f.fg, want, "{:?} {accent:?}: tone of f", theme.kind);
                assert_eq!(
                    (f.font_size, f.line_height, f.font_weight),
                    (body.font_size, body.line_height, body.font_weight),
                    "{:?}: a value and a hint are body text",
                    theme.kind
                );
                // `g` is empty: it shows its hint.
                let g = s.tree.find(s.key("g")).expect("g");
                let local = atlas_ui::LocalKey::named("text");
                let g_text = s
                    .tree
                    .children(g)
                    .find(|c| s.tree.local_key(*c) == Some(local))
                    .expect("the text of g");
                let g_fg = s.tree.style(g_text).expect("styled").fg;
                assert_eq!(g_fg, hint, "{:?} {accent:?}: hint of g", theme.kind);
            }
        }
    };
    check(&mut s, true);
    // Emptied, the field shows its hint in the hint's tone; typed again, the value's tone.
    focus(&mut s);
    s.run("key ctrl+a; key Backspace");
    check(&mut s, false);
    s.run("text 7; expect text f 7");
    check(&mut s, true);
}

#[test]
fn a_number_being_edited_keeps_the_look_of_its_box() {
    use atlas_ui_style::{resolve, ColorRole, Component, State, Theme};
    // An inspector number at rest is `mono_text` in its box; editing it must not turn it into
    // small tertiary text in another face (the owner: edited numbers are hard to read).
    let mut s = number("12.5");
    focus(&mut s);
    for theme in [
        Theme::dark(),
        Theme::light(),
        Theme::high_contrast(),
        Theme::studio(),
    ] {
        s.tree.set_theme(theme);
        s.tree.style_pass();
        let want = resolve(
            Component::MonoText,
            State::Rest,
            &theme,
            s.tree.style_context().density(),
        );
        let got = part_style(&s, "text");
        assert_eq!(got.fg, theme.color(ColorRole::Text), "{:?}", theme.kind);
        assert_eq!(
            (got.font_size, got.line_height, got.font_family, got.tabular),
            (
                want.font_size,
                want.line_height,
                want.font_family,
                want.tabular
            ),
            "{:?}",
            theme.kind
        );
    }
}

#[test]
fn number_text_is_parsed_clamped_and_formatted_by_the_step() {
    let n = NumberSpec {
        min: -1.0,
        max: 1.0,
        step: 0.25,
    };
    assert_eq!(NumberSpec::parse(" 0.5 "), Some(0.5));
    assert_eq!(NumberSpec::parse("1e400"), None);
    assert_eq!(NumberSpec::parse("x"), None);
    assert_eq!(n.commit("3"), Some("1.00".to_owned()));
    assert_eq!(n.commit("-1"), Some("-1.00".to_owned()));
    assert_eq!(n.commit("-1.01"), Some("-1.00".to_owned()));
    assert_eq!(
        n.commit("-0.001"),
        Some("0.00".to_owned()),
        "never minus zero"
    );
    assert_eq!(n.stepped("0.75", 1.0), "1.00");
    assert_eq!(n.stepped("1", 1.0), "1.00");
    assert_eq!(n.stepped("nope", 1.0), "-0.75");
    let whole = NumberSpec {
        min: 10.0,
        max: 0.0,
        step: 1.0,
    };
    assert_eq!(whole.commit("4"), Some("4".to_owned()));
    assert_eq!(
        whole.commit("11"),
        Some("10".to_owned()),
        "the ends in either order"
    );
}

#[test]
fn a_password_field_masks_its_text_and_refuses_copy() {
    let spec = FieldSpec {
        mode: FieldMode::Password,
        ..FieldSpec::default()
    };
    let mut s = surface(FieldKind::Password, spec, "", false);
    focus(&mut s);
    s.run("text se\u{301}cret; key ctrl+a; key ctrl+c; key ctrl+x; expect selection f 0 8");
    assert!(
        s.host.borrow().clip.0.is_none(),
        "nothing reached the clipboard"
    );
    assert!(s.run.widgets.access(s.key("f")).unwrap().text.is_none());
    let text_node = s
        .tree
        .children(s.node("f"))
        .find(|c| s.tree.local_key(*c) == Some(atlas_ui::LocalKey::named("text")))
        .unwrap();
    let h = s.host.borrow();
    let placed = h.fields.glyph_run(text_node).unwrap();
    assert_eq!(
        placed.run,
        h.bridge
            .run_node("\u{2022}".repeat(6).as_str(), super::DEFAULT_TEXT)
    );
    // The paste still works (a password manager pastes).
    drop(h);
    s.host.borrow_mut().clip.0 = Some("xy".to_owned());
    s.run("key End; key ctrl+v; expect selection f 10 10");
}

#[test]
fn a_read_only_field_selects_and_copies_but_never_changes() {
    let spec = FieldSpec {
        read_only: true,
        ..FieldSpec::default()
    };
    let mut s = surface(FieldKind::Text, spec, "fixed", false);
    focus(&mut s);
    s.host.borrow_mut().clip.0 = Some("paste".to_owned());
    s.run("text x; key Backspace; key ctrl+v; key ctrl+x; key ctrl+z; expect text f fixed");
    s.run("key ctrl+a; key ctrl+c; expect selection f 0 5");
    assert_eq!(s.host.borrow().clip.0.as_deref(), Some("fixed"));
    assert!(s
        .field_log()
        .iter()
        .all(|l| !l.starts_with("field changed")));
}

#[test]
fn a_disabled_field_takes_no_focus() {
    let mut s = surface(FieldKind::Text, FieldSpec::default(), "off", true);
    focus(&mut s);
    s.run("text x; expect text f off; expect disabled f");
    assert_ne!(s.run.router.focused(), Some(s.key("f")));
}

#[test]
fn the_caret_blinks_on_input_time_and_not_under_reduced_motion() {
    let mut s = plain("ab");
    focus(&mut s);
    let f = s.key("f");
    let mut h = s.host.borrow_mut();
    let since = 0; // the press of `focus` set the blink start
    let on = |h: &super::TextFields, t: u64| h.caret_on(f, t);
    assert!(on(&h.fields, since));
    assert!(on(&h.fields, since + super::BLINK_MS - 1));
    assert!(!on(&h.fields, since + super::BLINK_MS));
    assert!(on(&h.fields, since + 2 * super::BLINK_MS));
    h.fields.set_reduced_motion(true);
    assert!(on(&h.fields, since + super::BLINK_MS));
    // Not focused: no caret.
    assert!(!h.fields.caret_on(s.run.names.key("g").unwrap(), since));
    drop(h);
}

#[test]
fn a_caret_that_comes_back_has_its_place_in_the_same_frame() {
    let mut s = plain("ab");
    focus(&mut s);
    let place = |s: &mut Surface, at: u64| {
        let mut host = s.host.borrow_mut();
        host.sync(&mut s.tree, &mut s.run.widgets, at);
    };
    place(&mut s, 0);
    let mut bridge = s.host.borrow().bridge.clone();
    s.tree.layout_pass(&mut bridge).unwrap();
    let caret = s.part("caret").expect("a visible caret");
    place(&mut s, super::BLINK_MS);
    assert_eq!(s.part("caret"), None, "it blinks");
    // The layout of the next frame: what is hidden is laid out empty.
    s.tree.layout_pass(&mut bridge).unwrap();
    place(&mut s, 2 * super::BLINK_MS);
    assert_eq!(s.part("caret"), Some(caret));
}

#[test]
fn a_composition_shows_inline_and_enters_the_text_only_on_commit() {
    let mut s = plain("ab");
    focus(&mut s);
    let f = s.key("f");
    let ev = |input| WidgetEvent::Field { node: f, input };
    let mut h = s.host.borrow_mut();
    let h = &mut *h;
    let update = ev(FieldInput::Ime(ImeEvent::Update {
        text: "ka".to_owned(),
        cursor: Some([1, 1]),
    }));
    let out = h
        .fields
        .handle(&h.bridge, &s.tree, &[update], 2_000, &mut h.clip);
    assert!(out.is_empty(), "no change while composing");
    assert_eq!(h.fields.text(f), Some("ab"));
    assert_eq!(
        h.fields.edit(f).unwrap().preedit(),
        Some(("ka", Some([1, 1])))
    );
    let commit = ev(FieldInput::Ime(ImeEvent::Commit("K".to_owned())));
    let out = h
        .fields
        .handle(&h.bridge, &s.tree, &[commit], 2_010, &mut h.clip);
    assert_eq!(
        out,
        vec![FieldEvent::Changed {
            node: f,
            text: "abK".to_owned()
        }]
    );
    let end = ev(FieldInput::Ime(ImeEvent::End));
    let out = h
        .fields
        .handle(&h.bridge, &s.tree, &[end], 2_020, &mut h.clip);
    assert!(out.is_empty());
    assert!(h.fields.edit(f).unwrap().preedit().is_none());
}

#[test]
fn a_field_that_selects_on_focus_replaces_and_one_that_always_commits_tells() {
    let spec = FieldSpec {
        select_on_focus: true,
        commit_unchanged: true,
        ..FieldSpec::default()
    };
    let mut s = surface(FieldKind::Text, spec, "12", false);
    s.run("key Tab; text 7; expect text f 7");
    s.run("key Tab; expect text f 7");
    assert!(s.field_log().contains(&"field committed f 7"));
    // Leaving it unchanged tells the host too; a press just after the focus keeps the selection.
    let before = s.field_log().len();
    s.run("key shift+Tab; key Tab");
    assert_eq!(s.field_log().len(), before + 1, "{:?}", s.field_log());
    let at = s.rect("f");
    let (x, y) = (at.x + at.w - 2.0, at.y + at.h / 2.0);
    s.run(&format!(
        "key shift+Tab; move {x} {y}; down left; up left; text 5; expect text f 5"
    ));
    // Later a press places the caret.
    s.run(&format!(
        "wait 1000; move {x} {y}; down left; up left; text 6; expect text f 56"
    ));
}
