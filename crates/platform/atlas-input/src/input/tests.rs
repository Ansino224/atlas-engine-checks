use atlas_platform::{ButtonState, InputState, Key, MouseButton, PlatformEvent};
use proptest::prelude::*;

use super::{Input, InputBuilder};
use crate::{ActionId, ActionMap, Axis, Binding};

fn key(c: char, state: ButtonState) -> PlatformEvent {
    PlatformEvent::Key {
        key: Key::Char(c),
        state,
        repeat: false,
    }
}

fn down(c: char) -> PlatformEvent {
    key(c, ButtonState::Pressed)
}

fn up(c: char) -> PlatformEvent {
    key(c, ButtonState::Released)
}

/// A raw state and an input driven together, frame by frame.
struct Rig {
    raw: InputState,
    input: Input,
}

impl Rig {
    fn new(input: Input) -> Self {
        Self {
            raw: InputState::default(),
            input,
        }
    }

    fn frame(&mut self, events: &[PlatformEvent]) {
        self.raw.begin_frame();
        for event in events {
            self.raw.apply(event);
        }
        self.input.update(&self.raw);
    }

    fn id(&self, name: &str) -> ActionId {
        self.input.id(name).unwrap()
    }
}

fn gameplay() -> Input {
    let map = ActionMap::new()
        .bind("jump", Binding::Key(Key::Space))
        .bind("jump", Binding::Key(Key::Char('W')))
        .bind("fire", Binding::Mouse(MouseButton::Left))
        .bind(
            "move_x",
            Binding::KeyPair {
                negative: Key::Char('A'),
                positive: Key::Char('D'),
            },
        )
        .bind(
            "look_x",
            Binding::MouseMotion {
                axis: Axis::X,
                scale: 0.5,
            },
        )
        .bind(
            "zoom",
            Binding::Scroll {
                axis: Axis::Y,
                scale: -1.0,
            },
        );
    let mut input = InputBuilder::new()
        .context("gameplay", map, false)
        .build()
        .unwrap();
    input.activate("gameplay").unwrap();
    input
}

#[test]
fn a_binding_makes_the_action_down_with_one_press_edge_and_one_release_edge() {
    let mut rig = Rig::new(gameplay());
    let jump = rig.id("jump");
    rig.frame(&[]);
    assert!(!rig.input.down(jump));
    rig.frame(&[PlatformEvent::Key {
        key: Key::Space,
        state: ButtonState::Pressed,
        repeat: false,
    }]);
    assert!(rig.input.down(jump) && rig.input.just_pressed(jump));
    assert!((rig.input.value(jump) - 1.0).abs() < f64::EPSILON);
    rig.frame(&[]);
    assert!(
        rig.input.down(jump) && !rig.input.just_pressed(jump),
        "held, not a new press"
    );
    rig.frame(&[PlatformEvent::Key {
        key: Key::Space,
        state: ButtonState::Released,
        repeat: false,
    }]);
    assert!(!rig.input.down(jump) && rig.input.just_released(jump));
    rig.frame(&[]);
    assert!(!rig.input.just_released(jump));
}

#[test]
fn releasing_one_of_two_bound_keys_keeps_the_action_down() {
    let mut rig = Rig::new(gameplay());
    let jump = rig.id("jump");
    rig.frame(&[
        PlatformEvent::Key {
            key: Key::Space,
            state: ButtonState::Pressed,
            repeat: false,
        },
        down('W'),
    ]);
    assert!(rig.input.just_pressed(jump));
    rig.frame(&[up('W')]);
    assert!(rig.input.down(jump), "Space is still held");
    assert!(!rig.input.just_released(jump));
    rig.frame(&[PlatformEvent::Key {
        key: Key::Space,
        state: ButtonState::Released,
        repeat: false,
    }]);
    assert!(rig.input.just_released(jump));
}

#[test]
fn a_tap_inside_one_frame_is_not_lost() {
    let mut rig = Rig::new(gameplay());
    let jump = rig.id("jump");
    rig.frame(&[down('W'), up('W')]);
    assert!(rig.input.just_pressed(jump), "the press is seen");
    assert!(rig.input.down(jump));
    rig.frame(&[]);
    assert!(
        rig.input.just_released(jump),
        "and the release one frame later"
    );
    assert!(!rig.input.down(jump));
}

#[test]
fn a_key_pair_gives_minus_one_zero_or_plus_one() {
    let mut rig = Rig::new(gameplay());
    let move_x = rig.id("move_x");
    rig.frame(&[down('A')]);
    assert!((rig.input.value(move_x) + 1.0).abs() < f64::EPSILON);
    assert!(rig.input.down(move_x), "magnitude 1 reaches the threshold");
    rig.frame(&[down('D')]);
    assert!(
        rig.input.value(move_x).abs() < f64::EPSILON,
        "both held cancel out"
    );
    rig.frame(&[up('A')]);
    assert!((rig.input.value(move_x) - 1.0).abs() < f64::EPSILON);
    rig.frame(&[up('D')]);
    assert!(rig.input.value(move_x).abs() < f64::EPSILON);
}

#[test]
fn motion_and_scroll_are_per_frame_amounts_times_their_scale() {
    let mut rig = Rig::new(gameplay());
    let (look, zoom) = (rig.id("look_x"), rig.id("zoom"));
    rig.frame(&[
        PlatformEvent::MouseDelta { dx: 4.0, dy: 9.0 },
        PlatformEvent::MouseDelta { dx: 2.0, dy: 0.0 },
        PlatformEvent::Scroll { dx: 0.0, dy: 3.0 },
    ]);
    assert!((rig.input.value(look) - 3.0).abs() < 1e-12, "(4 + 2) * 0.5");
    assert!((rig.input.value(zoom) + 3.0).abs() < 1e-12, "3 * -1");
    rig.frame(&[]);
    assert!(
        rig.input.value(look).abs() < f64::EPSILON,
        "nothing carries over"
    );
    assert!(rig.input.value(zoom).abs() < f64::EPSILON);
}

#[test]
fn losing_focus_releases_every_action() {
    let mut rig = Rig::new(gameplay());
    let (jump, fire) = (rig.id("jump"), rig.id("fire"));
    rig.frame(&[
        down('W'),
        PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
        },
    ]);
    assert!(rig.input.down(jump) && rig.input.down(fire));
    rig.frame(&[PlatformEvent::FocusLost]);
    assert!(
        !rig.input.down(jump) && !rig.input.down(fire),
        "nothing stays stuck"
    );
    assert!(rig.input.just_released(jump) && rig.input.just_released(fire));
}

fn stacked() -> Input {
    let gameplay = ActionMap::new()
        .bind("fire", Binding::Mouse(MouseButton::Left))
        .bind("jump", Binding::Key(Key::Space))
        .bind("use", Binding::Key(Key::Char('E')));
    // The menu rebinds `use` and defines `confirm`; it does not mention `fire` or `jump`.
    let menu = ActionMap::new()
        .bind("confirm", Binding::Key(Key::Enter))
        .bind("use", Binding::Key(Key::Char('F')));
    InputBuilder::new()
        .context("gameplay", gameplay, false)
        .context("menu", menu, true)
        .context(
            "overlay",
            ActionMap::new().bind("use", Binding::Key(Key::Char('G'))),
            false,
        )
        .build()
        .unwrap()
}

#[test]
fn the_top_context_wins_and_deactivating_restores_the_one_below() {
    let mut input = stacked();
    input.activate("gameplay").unwrap();
    let mut rig = Rig::new(input);
    let use_action = rig.id("use");
    rig.frame(&[down('E')]);
    assert!(rig.input.down(use_action));
    rig.frame(&[up('E')]);
    rig.input.activate("overlay").unwrap();
    rig.frame(&[down('E')]);
    assert!(
        !rig.input.down(use_action),
        "the overlay rebinds `use` to G"
    );
    rig.frame(&[down('G')]);
    assert!(rig.input.down(use_action));
    rig.input.deactivate("overlay").unwrap();
    rig.frame(&[up('G'), down('E')]);
    assert!(rig.input.down(use_action), "back to gameplay's E");
    let active: Vec<_> = rig.input.active_contexts().collect();
    assert_eq!(active, ["gameplay"]);
}

#[test]
fn a_blocking_context_hides_what_it_does_not_define_and_releases_what_was_held() {
    let mut input = stacked();
    input.activate("gameplay").unwrap();
    let mut rig = Rig::new(input);
    let (jump, confirm) = (rig.id("jump"), rig.id("confirm"));
    rig.frame(&[PlatformEvent::Key {
        key: Key::Space,
        state: ButtonState::Pressed,
        repeat: false,
    }]);
    assert!(rig.input.down(jump));
    rig.input.activate("menu").unwrap();
    rig.frame(&[]);
    assert!(!rig.input.down(jump), "the menu blocks gameplay actions");
    assert!(
        rig.input.just_released(jump),
        "a held action is released, not left stuck"
    );
    rig.frame(&[PlatformEvent::Key {
        key: Key::Enter,
        state: ButtonState::Pressed,
        repeat: false,
    }]);
    assert!(rig.input.just_pressed(confirm));
    rig.input.deactivate("menu").unwrap();
    rig.frame(&[]);
    assert!(
        rig.input.down(jump),
        "Space is still held when gameplay returns"
    );
    assert!(
        rig.input.just_pressed(jump),
        "and it counts as a fresh press"
    );
}

#[test]
fn a_non_blocking_context_lets_lower_actions_through() {
    let mut input = stacked();
    input.activate("gameplay").unwrap();
    input.activate("overlay").unwrap();
    let mut rig = Rig::new(input);
    let jump = rig.id("jump");
    rig.frame(&[PlatformEvent::Key {
        key: Key::Space,
        state: ButtonState::Pressed,
        repeat: false,
    }]);
    assert!(rig.input.down(jump), "the overlay does not block");
}

#[test]
fn the_fixed_step_sees_each_edge_exactly_once_at_three_ticks_per_frame() {
    let mut rig = Rig::new(gameplay());
    let jump = rig.id("jump");
    let mut seen = Vec::new();
    rig.frame(&[down('W')]);
    for _ in 0..3 {
        rig.input.begin_fixed_tick();
        seen.push(rig.input.fixed_just_pressed(jump));
    }
    assert_eq!(seen, [true, false, false]);
    rig.frame(&[]);
    for _ in 0..3 {
        rig.input.begin_fixed_tick();
        assert!(!rig.input.fixed_just_pressed(jump));
    }
}

#[test]
fn an_edge_waits_for_the_next_tick_when_a_frame_runs_none() {
    let mut rig = Rig::new(gameplay());
    let jump = rig.id("jump");
    rig.frame(&[down('W')]);
    rig.frame(&[up('W')]);
    rig.frame(&[]); // two frames, no fixed tick yet
    rig.input.begin_fixed_tick();
    assert!(
        rig.input.fixed_just_pressed(jump),
        "the press is delivered once"
    );
    assert!(rig.input.fixed_just_released(jump), "and so is the release");
    rig.input.begin_fixed_tick();
    assert!(!rig.input.fixed_just_pressed(jump) && !rig.input.fixed_just_released(jump));
}

#[test]
fn the_dead_zone_and_threshold_of_an_action_are_honoured() {
    let map = ActionMap::new()
        .bind(
            "look",
            Binding::MouseMotion {
                axis: Axis::X,
                scale: 0.1,
            },
        )
        .deadzone("look", 0.2)
        .threshold("look", 0.5);
    let mut input = InputBuilder::new()
        .context("c", map, false)
        .build()
        .unwrap();
    input.activate("c").unwrap();
    let mut rig = Rig::new(input);
    let look = rig.id("look");
    rig.frame(&[PlatformEvent::MouseDelta { dx: 2.0, dy: 0.0 }]); // 0.2: edge of the zone
    assert!(rig.input.value(look).abs() < f64::EPSILON);
    rig.frame(&[PlatformEvent::MouseDelta { dx: 6.0, dy: 0.0 }]); // 0.6 -> (0.6-0.2)/0.8
    assert!((rig.input.value(look) - 0.5).abs() < 1e-12);
    assert!(rig.input.down(look), "0.5 reaches the threshold");
}

#[test]
fn the_vector_helper_combines_four_actions_with_a_circular_zone() {
    let map = ActionMap::new()
        .bind("left", Binding::Key(Key::Char('A')))
        .bind("right", Binding::Key(Key::Char('D')))
        .bind("back", Binding::Key(Key::Char('S')))
        .bind("forward", Binding::Key(Key::Char('W')));
    let mut input = InputBuilder::new()
        .context("c", map, false)
        .build()
        .unwrap();
    input.activate("c").unwrap();
    let mut rig = Rig::new(input);
    let ids = (
        rig.id("left"),
        rig.id("right"),
        rig.id("back"),
        rig.id("forward"),
    );
    rig.frame(&[down('D'), down('W')]);
    let (x, y) = rig.input.vector(ids.0, ids.1, ids.2, ids.3, 0.0);
    assert!((x - y).abs() < 1e-12 && x > 0.0);
    assert!(
        ((x * x + y * y).sqrt() - 1.0).abs() < 1e-12,
        "a diagonal is limited to length 1"
    );
    rig.frame(&[up('D'), up('W'), down('A')]);
    assert_eq!(
        rig.input.vector(ids.0, ids.1, ids.2, ids.3, 0.0),
        (-1.0, 0.0)
    );
}

#[test]
fn ids_follow_name_order_whatever_the_definition_order() {
    let a = InputBuilder::new()
        .context(
            "x",
            ActionMap::new().bind("zeta", Binding::Key(Key::Space)),
            false,
        )
        .context(
            "y",
            ActionMap::new().bind("alpha", Binding::Key(Key::Enter)),
            false,
        )
        .build()
        .unwrap();
    let b = InputBuilder::new()
        .context(
            "y",
            ActionMap::new().bind("alpha", Binding::Key(Key::Enter)),
            false,
        )
        .context(
            "x",
            ActionMap::new().bind("zeta", Binding::Key(Key::Space)),
            false,
        )
        .build()
        .unwrap();
    for input in [&a, &b] {
        assert_eq!(input.id("alpha").unwrap().index(), 0);
        assert_eq!(input.id("zeta").unwrap().index(), 1);
        assert_eq!(input.name(input.id("zeta").unwrap()), Some("zeta"));
        assert_eq!(input.len(), 2);
    }
    assert!(a.id("missing").is_none());
}

#[test]
fn unknown_and_duplicate_contexts_are_coded_errors() {
    let mut input = gameplay();
    let error = input.activate("nope").unwrap_err().to_string();
    assert!(
        error.contains("INPUT-0002") && error.contains("nope"),
        "{error}"
    );
    assert!(input.deactivate("nope").is_err());
    let duplicate = InputBuilder::new()
        .context("same", ActionMap::new(), false)
        .context("same", ActionMap::new(), false)
        .build();
    let error = duplicate.err().unwrap().to_string();
    assert!(error.contains("INPUT-0001"), "{error}");
}

#[test]
fn nothing_is_active_until_a_context_is_activated() {
    let map = ActionMap::new().bind("jump", Binding::Key(Key::Space));
    let input = InputBuilder::new()
        .context("c", map, false)
        .build()
        .unwrap();
    let mut rig = Rig::new(input);
    let jump = rig.id("jump");
    rig.frame(&[PlatformEvent::Key {
        key: Key::Space,
        state: ButtonState::Pressed,
        repeat: false,
    }]);
    assert!(!rig.input.down(jump));
}

fn press(key: Key) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state: ButtonState::Pressed,
        repeat: false,
    }
}

fn release(key: Key) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state: ButtonState::Released,
        repeat: false,
    }
}

/// The proof of reserved-input 4.2: `full` on `key:Alt+Enter` in a context `engine` above a
/// context `ui` whose `accept` is on `key:Enter`.
fn chorded() -> Input {
    let engine = ActionMap::new().bind("full", Binding::parse("key:Alt+Enter").unwrap());
    let ui = ActionMap::new().bind("accept", Binding::parse("key:Enter").unwrap());
    let mut input = InputBuilder::new()
        .context("ui", ui, false)
        .context("engine", engine, false)
        .build()
        .unwrap();
    input.activate("ui").unwrap();
    input.activate("engine").unwrap();
    input
}

#[test]
fn a_chord_parses_and_prints_back() {
    let chord = Binding::parse("key:Alt+Enter").unwrap();
    assert_eq!(
        chord,
        Binding::Chord {
            modifier: Key::Alt,
            key: Key::Enter
        }
    );
    assert_eq!(chord.to_string(), "key:Alt+Enter");
    for text in [
        "key:Shift+F5",
        "key:Control+S",
        "key:Super+7",
        "key:Alt+#57",
        "key:Control+Backquote",
    ] {
        assert_eq!(Binding::parse(text).unwrap().to_string(), text);
    }
}

#[test]
fn a_chord_with_two_modifiers_is_refused() {
    for bad in [
        "key:Control+Alt+Enter",
        "key:Shift+Control+S",
        "key:Alt+Alt",
        "key:Enter+Alt",
    ] {
        let error = Binding::parse(bad).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-INPUT-0004", "{bad}: {error}");
        assert!(error.to_string().contains(&format!("`{bad}`")), "{error}");
    }
    let two = Binding::parse("key:Control+Alt+Enter").unwrap_err();
    assert!(two.to_string().contains("one modifier"), "{two}");
}

#[test]
fn a_chord_needs_its_modifier_held() {
    let mut rig = Rig::new(chorded());
    let full = rig.id("full");
    rig.frame(&[press(Key::Enter)]);
    assert!(!rig.input.down(full));
    // The modifier after the key: the key did not go down under it.
    rig.frame(&[press(Key::Alt)]);
    assert!(!rig.input.down(full));
    rig.frame(&[release(Key::Enter), release(Key::Alt)]);
    rig.frame(&[press(Key::Alt)]);
    assert!(!rig.input.down(full));
    rig.frame(&[press(Key::Enter)]);
    assert!(rig.input.down(full) && rig.input.just_pressed(full));
    rig.frame(&[]);
    assert!(rig.input.down(full) && !rig.input.just_pressed(full));
    rig.frame(&[release(Key::Alt)]);
    assert!(!rig.input.down(full) && rig.input.just_released(full));
    // Both in one frame count as the modifier held when the key goes down.
    rig.frame(&[release(Key::Enter)]);
    rig.frame(&[press(Key::Alt), press(Key::Enter)]);
    assert!(rig.input.just_pressed(full));
}

#[test]
fn a_chord_keeps_the_plain_key_from_firing() {
    let mut rig = Rig::new(chorded());
    let (full, accept) = (rig.id("full"), rig.id("accept"));
    rig.frame(&[press(Key::Alt)]);
    rig.frame(&[press(Key::Enter)]);
    assert!(rig.input.just_pressed(full));
    assert!(!rig.input.down(accept) && !rig.input.just_pressed(accept));
    rig.input.begin_fixed_tick();
    assert!(rig.input.fixed_just_pressed(full) && !rig.input.fixed_just_pressed(accept));
    rig.frame(&[]);
    assert!(!rig.input.down(accept));
    // The press was the chord's: letting the modifier go first does not hand it to `accept`.
    rig.frame(&[release(Key::Alt)]);
    assert!(!rig.input.down(full) && !rig.input.down(accept));
    rig.frame(&[release(Key::Enter)]);
    assert!(!rig.input.just_released(accept));
    // Once released, the key is the plain bindings' again.
    rig.frame(&[press(Key::Enter)]);
    assert!(rig.input.just_pressed(accept) && !rig.input.down(full));
    rig.frame(&[release(Key::Enter)]);
    // A tap of the key inside one frame, under the modifier.
    rig.frame(&[press(Key::Alt)]);
    rig.frame(&[press(Key::Enter), release(Key::Enter)]);
    assert!(rig.input.just_pressed(full) && !rig.input.just_pressed(accept));
    // The tap's claim ends with it: the next plain press is `accept`'s.
    rig.frame(&[release(Key::Alt)]);
    rig.frame(&[press(Key::Enter)]);
    assert!(rig.input.just_pressed(accept));
    // A pair that reads the key is kept from it too.
    let map = ActionMap::new()
        .bind("full", Binding::parse("key:Shift+D").unwrap())
        .bind("move_x", Binding::parse("keys:A/D").unwrap());
    let mut input = InputBuilder::new()
        .context("c", map, false)
        .build()
        .unwrap();
    input.activate("c").unwrap();
    let mut rig = Rig::new(input);
    let move_x = rig.id("move_x");
    rig.frame(&[press(Key::Shift), press(Key::Char('D'))]);
    assert_eq!(rig.input.value(move_x).to_bits(), 0.0_f64.to_bits());
}

#[test]
fn the_plain_key_fires_without_the_modifier() {
    let mut rig = Rig::new(chorded());
    let (full, accept) = (rig.id("full"), rig.id("accept"));
    rig.frame(&[press(Key::Enter)]);
    assert!(rig.input.just_pressed(accept) && !rig.input.down(full));
    // The modifier joining a held key changes nothing.
    rig.frame(&[press(Key::Alt)]);
    assert!(rig.input.down(accept) && !rig.input.down(full));
    rig.frame(&[release(Key::Enter), release(Key::Alt)]);
    assert!(rig.input.just_released(accept));
    // A modifier let go before the key goes down.
    rig.frame(&[press(Key::Alt)]);
    rig.frame(&[release(Key::Alt)]);
    rig.frame(&[press(Key::Enter)]);
    assert!(rig.input.just_pressed(accept) && !rig.input.down(full));
    // Another modifier is not this chord's.
    rig.frame(&[release(Key::Enter)]);
    rig.frame(&[press(Key::Control)]);
    rig.frame(&[press(Key::Enter)]);
    assert!(rig.input.just_pressed(accept) && !rig.input.down(full));
}

#[test]
fn a_chord_in_an_inactive_context_keeps_nothing() {
    let mut input = chorded();
    input.deactivate("engine").unwrap();
    let mut rig = Rig::new(input);
    let accept = rig.id("accept");
    rig.frame(&[press(Key::Alt)]);
    rig.frame(&[press(Key::Enter)]);
    assert!(rig.input.just_pressed(accept));
}

fn chord_events() -> impl Strategy<Value = Vec<Vec<PlatformEvent>>> {
    let event = prop_oneof![
        Just(press(Key::Alt)),
        Just(release(Key::Alt)),
        Just(press(Key::Enter)),
        Just(release(Key::Enter)),
        Just(PlatformEvent::FocusLost),
    ];
    proptest::collection::vec(proptest::collection::vec(event, 0..4), 0..60)
}

proptest! {
    /// Over any presses of Alt and Enter: the chord and the plain key are never down in the
    /// same frame, and the chord is down only while Alt is held.
    #[test]
    fn a_chord_and_its_plain_key_are_never_down_together(frames in chord_events()) {
        let mut rig = Rig::new(chorded());
        let (full, accept) = (rig.id("full"), rig.id("accept"));
        for events in &frames {
            rig.frame(events);
            prop_assert!(!(rig.input.down(full) && rig.input.down(accept)));
            prop_assert!(!(rig.input.just_pressed(full) && rig.input.just_pressed(accept)));
            if rig.input.down(full) {
                prop_assert!(rig.raw.key_down(Key::Alt) || rig.raw.key_just_pressed(Key::Alt));
            }
        }
    }
}

fn random_events() -> impl Strategy<Value = Vec<Vec<PlatformEvent>>> {
    let event = prop_oneof![
        Just(down('W')),
        Just(up('W')),
        Just(down('E')),
        Just(up('E')),
        Just(PlatformEvent::FocusLost),
    ];
    proptest::collection::vec(proptest::collection::vec(event, 0..4), 0..60)
}

proptest! {
    /// Over any sequence of frames: presses and releases alternate strictly (none lost, none
    /// doubled), and every fixed tick sees exactly "a press happened" and "a release happened"
    /// for the frame edges since the previous tick, however many ticks each frame ran.
    #[test]
    fn edges_alternate_and_each_fixed_tick_sees_the_edges_since_the_previous_one(
        frames in random_events(), ticks in proptest::collection::vec(0usize..4, 60)
    ) {
        let map = ActionMap::new()
            .bind("act", Binding::Key(Key::Char('W')))
            .bind("act", Binding::Key(Key::Char('E')));
        let mut input = InputBuilder::new().context("c", map, false).build().unwrap();
        input.activate("c").unwrap();
        let mut rig = Rig::new(input);
        let act = rig.id("act");
        let mut frame_edges = Vec::new();
        // Edges the frames produced since the last tick.
        let (mut window_press, mut window_release) = (false, false);
        for (i, events) in frames.iter().enumerate() {
            rig.frame(events);
            prop_assert!(!(rig.input.just_pressed(act) && rig.input.just_released(act)));
            if rig.input.just_pressed(act) { frame_edges.push(true); window_press = true; }
            if rig.input.just_released(act) { frame_edges.push(false); window_release = true; }
            for _ in 0..ticks[i % ticks.len()] {
                rig.input.begin_fixed_tick();
                prop_assert_eq!(rig.input.fixed_just_pressed(act), window_press);
                prop_assert_eq!(rig.input.fixed_just_released(act), window_release);
                (window_press, window_release) = (false, false);
            }
        }
        rig.input.begin_fixed_tick(); // the tick that flushes what was still waiting
        prop_assert_eq!(rig.input.fixed_just_pressed(act), window_press);
        prop_assert_eq!(rig.input.fixed_just_released(act), window_release);
        for (n, edge) in frame_edges.iter().enumerate() {
            prop_assert_eq!(*edge, n % 2 == 0, "edges alternate, starting with a press");
        }
    }

    /// The same events always give the same actions (replaying the platform events replays
    /// the input).
    #[test]
    fn the_same_events_give_the_same_values(frames in random_events()) {
        let run = |frames: &[Vec<PlatformEvent>]| {
            let map = ActionMap::new().bind("act", Binding::Key(Key::Char('W')));
            let mut input = InputBuilder::new().context("c", map, false).build().unwrap();
            input.activate("c").unwrap();
            let mut rig = Rig::new(input);
            let act = rig.id("act");
            frames.iter().map(|events| {
                rig.frame(events);
                (rig.input.down(act), rig.input.just_pressed(act), rig.input.just_released(act))
            }).collect::<Vec<_>>()
        };
        prop_assert_eq!(run(&frames), run(&frames));
    }
}
