//! Keyboard and gamepad focus in the game interface (GUI1-2): buttons take focus by default,
//! directions move it spatially or to an explicit neighbour, accept presses the focused button
//! as a click does, the ring is drawn with the theme's `focus_ring` colour, and a hidden screen
//! gives its focus up.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::fmt::Write as _;
use std::sync::Arc;

use atlas_ecs::World;
use atlas_platform::{ButtonState, MouseButton, PlatformEvent};
use atlas_reflect::TypeRegistry;
use atlas_ui_runtime::{
    default_text, parse_document, test_text, GameUiView, UiModel, UiNav, UiSources, UiState,
};

use crate::golden;

const SIZE: (u32, u32) = (320, 180);

/// A screen of three rows of three buttons, `r<row>/b<row><column>`, each raising the event of
/// its own name; `extra` goes into the fields of the button `b00`.
fn grid(name: &str, extra: &str) -> String {
    let mut rows = String::new();
    for r in 0..3 {
        let mut buttons = String::new();
        for c in 0..3 {
            let fields = if (r, c) == (0, 0) { extra } else { "" };
            let _ = writeln!(
                buttons,
                "{{ kind: \"button\", key: \"b{r}{c}\", text: \"{r}{c}\", width: 40, height: 20, event: \"b{r}{c}\"{fields} }},"
            );
        }
        let _ = writeln!(
            rows,
            "{{ kind: \"panel\", key: \"r{r}\", direction: \"row\", gap: 8, children: [\n{buttons}] }},"
        );
    }
    format!("//! atlas ui 1\n{{ name: \"{name}\", reference: [320, 180], elements: [\n{rows}] }}\n")
}

fn model(documents: &[(&str, String)]) -> UiModel {
    let sources = UiSources::new(Arc::new(TypeRegistry::new()));
    let screens = documents
        .iter()
        .map(|(path, text)| ((*path).to_owned(), parse_document(path, text).unwrap()))
        .collect();
    UiModel::load(screens, &sources, &World::new()).unwrap()
}

/// One frame after the moves `nav`; the commands it raised.
fn step(view: &mut GameUiView, state: &UiState, nav: &[UiNav]) -> Vec<String> {
    view.navigate(nav);
    let out = view.frame(state, SIZE, &[]);
    assert_eq!(out.error, None, "the frame is built");
    out.clicks
}

/// The focused element as `screen:path`.
fn focus(view: &GameUiView) -> Option<String> {
    view.focused()
        .map(|(screen, path)| format!("{screen}:{path}"))
}

fn click_at(view: &GameUiView, screen: &str, path: &[&str]) -> Vec<PlatformEvent> {
    let r = view.rect(screen, path).unwrap();
    let (x, y) = (
        f64::from(r.x) + f64::from(r.w) / 2.0,
        f64::from(r.y) + f64::from(r.h) / 2.0,
    );
    vec![
        PlatformEvent::MouseMove { x, y },
        PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
        },
        PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Released,
        },
    ]
}

#[test]
fn focus_moves_spatially_in_a_grid_of_buttons() {
    let model = model(&[("ui/grid.atl", grid("grid", ""))]);
    let state = model.state();
    let mut view = GameUiView::new(test_text().unwrap());
    step(&mut view, &state, &[]);
    assert_eq!(focus(&view), None, "nothing has focus before a move");
    // The first move focuses the first button of the screen.
    step(&mut view, &state, &[UiNav::Down]);
    assert_eq!(focus(&view).as_deref(), Some("grid:r0/b00"));
    let moves = [
        (UiNav::Right, "grid:r0/b01"),
        (UiNav::Right, "grid:r0/b02"),
        (UiNav::Right, "grid:r0/b02"),
        (UiNav::Down, "grid:r1/b12"),
        (UiNav::Left, "grid:r1/b11"),
        (UiNav::Down, "grid:r2/b21"),
        (UiNav::Down, "grid:r2/b21"),
        (UiNav::Up, "grid:r1/b11"),
        (UiNav::Left, "grid:r1/b10"),
        (UiNav::Left, "grid:r1/b10"),
        (UiNav::Up, "grid:r0/b00"),
    ];
    for (nav, expected) in moves {
        assert!(
            step(&mut view, &state, &[nav]).is_empty(),
            "a move raises no command"
        );
        assert_eq!(focus(&view).as_deref(), Some(expected), "after {nav:?}");
    }
    // Several moves in one frame apply in order.
    step(
        &mut view,
        &state,
        &[UiNav::Right, UiNav::Down, UiNav::Right],
    );
    assert_eq!(focus(&view).as_deref(), Some("grid:r1/b12"));
}

#[test]
fn explicit_neighbour_wins_over_spatial() {
    let model = model(&[(
        "ui/grid.atl",
        grid("grid", ", nav_right: \"r2/b22\", nav_up: \"r1/b10\""),
    )]);
    let state = model.state();
    let mut view = GameUiView::new(test_text().unwrap());
    step(&mut view, &state, &[UiNav::Down]);
    assert_eq!(focus(&view).as_deref(), Some("grid:r0/b00"));
    // Right is explicit: it skips the spatial neighbour `b01`.
    step(&mut view, &state, &[UiNav::Right]);
    assert_eq!(focus(&view).as_deref(), Some("grid:r2/b22"));
    // Back on `b00`, up is explicit too (spatially there is nothing above).
    step(
        &mut view,
        &state,
        &[UiNav::Up, UiNav::Up, UiNav::Left, UiNav::Left],
    );
    assert_eq!(focus(&view).as_deref(), Some("grid:r0/b00"));
    step(&mut view, &state, &[UiNav::Up]);
    assert_eq!(focus(&view).as_deref(), Some("grid:r1/b10"));
    // A direction without a neighbour of its own stays spatial.
    step(&mut view, &state, &[UiNav::Up]);
    assert_eq!(focus(&view).as_deref(), Some("grid:r0/b00"));
    step(&mut view, &state, &[UiNav::Down]);
    assert_eq!(focus(&view).as_deref(), Some("grid:r1/b10"));
}

#[test]
fn an_element_can_opt_in_or_out_of_focus() {
    let doc = "//! atlas ui 1\n{ name: \"m\", reference: [320, 180], first_focus: \"c/b\", elements: [\n\
        { kind: \"panel\", key: \"c\", direction: \"row\", gap: 8, children: [\n\
          { kind: \"button\", key: \"a\", text: \"A\", width: 40, height: 20, event: \"a\", focusable: false },\n\
          { kind: \"button\", key: \"b\", text: \"B\", width: 40, height: 20, event: \"b\" },\n\
          { kind: \"label\", key: \"l\", text: \"L\", focusable: true },\n\
        ] } ] }\n";
    let model = model(&[("ui/m.atl", doc.to_owned())]);
    let state = model.state();
    let mut view = GameUiView::new(test_text().unwrap());
    // The first move goes to the screen's first focus.
    step(&mut view, &state, &[UiNav::Right]);
    assert_eq!(focus(&view).as_deref(), Some("m:c/b"));
    step(&mut view, &state, &[UiNav::Left]);
    assert_eq!(focus(&view).as_deref(), Some("m:c/b"), "`a` opted out");
    step(&mut view, &state, &[UiNav::Right]);
    assert_eq!(focus(&view).as_deref(), Some("m:c/l"), "the label opted in");
}

#[test]
fn accept_on_focused_button_equals_a_click() {
    let model = model(&[("ui/grid.atl", grid("grid", ""))]);
    let state = model.state();
    // A click on `b11`.
    let mut clicked = GameUiView::new(test_text().unwrap());
    step(&mut clicked, &state, &[]);
    let events = click_at(&clicked, "grid", &["r1", "b11"]);
    let by_click = clicked.frame(&state, SIZE, &events).clicks;
    assert_eq!(by_click, ["ui:b11"]);
    // Accept on the focused `b11`: the same command in the same frame's output, so the run
    // gives it the same next tick.
    let mut view = GameUiView::new(test_text().unwrap());
    step(&mut view, &state, &[]);
    assert!(
        step(&mut view, &state, &[UiNav::Accept]).is_empty(),
        "accept with nothing focused raises nothing"
    );
    step(&mut view, &state, &[UiNav::Down, UiNav::Down, UiNav::Right]);
    assert_eq!(focus(&view).as_deref(), Some("grid:r1/b11"));
    assert_eq!(step(&mut view, &state, &[UiNav::Accept]), by_click);
    // Moves and accepts in one frame keep their order.
    assert_eq!(
        step(
            &mut view,
            &state,
            &[UiNav::Accept, UiNav::Right, UiNav::Accept]
        ),
        ["ui:b11", "ui:b12"]
    );
}

#[test]
fn focus_ring_uses_the_focus_ring_token() {
    let doc = "//! atlas ui 1\n{ name: \"ring\", reference: [160, 90], \
        theme: { base: \"dark\", colors: { focus_ring: \"#ff00ff\" } }, elements: [\n\
        { kind: \"button\", key: \"ok\", text: \"OK\", anchor: { left: 50, top: 30 }, width: 60, height: 30, event: \"ok\" } ] }\n";
    let model = model(&[("ui/ring.atl", doc.to_owned())]);
    let state = model.state();
    let mut view = GameUiView::new(default_text().unwrap());
    let magenta = |view: &GameUiView| {
        view.surface()
            .data
            .chunks(4)
            .filter(|p| *p == [255, 0, 255, 255])
            .count()
    };
    view.frame(&state, (160, 90), &[]);
    assert_eq!(magenta(&view), 0, "no ring before focus");
    view.navigate(&[UiNav::Down]);
    let out = view.frame(&state, (160, 90), &[]);
    assert_eq!(out.error, None);
    assert_eq!(focus(&view).as_deref(), Some("ring:ok"));
    assert!(
        magenta(&view) > 0,
        "the ring is drawn in the token's colour"
    );
    golden::check("focus_ring_160x90", view.surface());
}

#[test]
fn hidden_screen_gives_up_focus() {
    let mut model = model(&[("ui/a.atl", grid("a", "")), ("ui/b.atl", grid("b", ""))]);
    model.set_visible("b", false);
    let mut view = GameUiView::new(test_text().unwrap());
    step(&mut view, &model.state(), &[UiNav::Down, UiNav::Right]);
    assert_eq!(focus(&view).as_deref(), Some("a:r0/b01"));
    // Hiding the screen takes its focus away; accept presses nothing of it.
    model.set_visible("a", false);
    model.set_visible("b", true);
    let clicks = step(&mut view, &model.state(), &[UiNav::Accept]);
    assert!(
        !focus(&view).is_some_and(|f| f.starts_with("a:")),
        "{:?}",
        focus(&view)
    );
    assert_ne!(clicks, ["ui:b01"], "the hidden button is not pressed");
    // Shown again, it does not take focus back by itself.
    model.set_visible("a", true);
    step(&mut view, &model.state(), &[]);
    assert!(!focus(&view).is_some_and(|f| f.starts_with("a:")));
}

#[test]
fn the_top_modal_is_the_last_shown_modal_screen() {
    let trap = |name: &str| grid(name, "").replace("reference:", "modal: true, reference:");
    let mut model = model(&[
        ("ui/a.atl", trap("a")),
        ("ui/b.atl", trap("b")),
        ("ui/c.atl", grid("c", "")),
    ]);
    let top = |model: &UiModel| model.state().top_modal().map(|s| s.document.name.clone());
    assert_eq!(top(&model).as_deref(), Some("b"), "`c` is not modal");
    model.set_visible("b", false);
    assert_eq!(
        top(&model).as_deref(),
        Some("a"),
        "a hidden screen is not the top"
    );
    model.set_visible("a", false);
    assert_eq!(top(&model), None);
}

#[test]
fn a_neighbour_or_first_focus_must_name_an_element() {
    let bad = grid("grid", ", nav_down: \"r9/b99\"");
    let error = parse_document("ui/grid.atl", &bad).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-UIR-0001");
    assert!(
        error
            .to_string()
            .contains("elements[0].children[0].nav_down"),
        "{error}"
    );
    let bad = grid("grid", "").replace("reference:", "first_focus: \"nope\", reference:");
    let error = parse_document("ui/grid.atl", &bad).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-UIR-0001");
    assert!(error.to_string().contains("first_focus"), "{error}");
    let ok =
        grid("grid", ", nav_left: \"r0/b02\"").replace("reference:", "modal: true, reference:");
    let doc = parse_document("ui/grid.atl", &ok).unwrap();
    assert!(doc.modal);
    assert_eq!(
        doc.element(&["r0", "b00"]).unwrap().nav.left.as_deref(),
        Some("r0/b02")
    );
}
