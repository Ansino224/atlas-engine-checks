//! Input for a game: the per-tick sample, the default map, remapping and bindings as text.

#![expect(
    clippy::float_cmp,
    reason = "key and pair values are exactly 0 or 1, and rescaled stick values are compared with a tolerance"
)]

use atlas_platform::{
    ButtonState, GamepadAxis, GamepadButton, GamepadId, InputState, Key, MouseButton, PlatformEvent,
};
use proptest::prelude::*;

use crate::{ActionMap, ActionSample, Axis, Binding, Input, InputBuilder, InputMap, TickInput};

fn key(key: Key, state: ButtonState) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state,
        repeat: false,
    }
}

/// The default map built and fed frame by frame.
struct Game {
    raw: InputState,
    input: Input,
}

impl Game {
    fn new() -> Self {
        Self {
            raw: InputState::default(),
            input: InputMap::defaults().build().unwrap(),
        }
    }

    fn frame(&mut self, events: &[PlatformEvent]) {
        self.raw.begin_frame();
        for event in events {
            self.raw.apply(event);
        }
        self.input.update(&self.raw);
    }
}

#[test]
fn input_resource_samples_once_per_tick() {
    let mut game = Game::new();
    game.frame(&[key(Key::Space, ButtonState::Pressed)]);
    let first = game.input.sample_tick(7);
    assert_eq!(first.tick, 7);
    assert_eq!(
        first.action("jump"),
        ActionSample {
            value: 1.0,
            down: true,
            pressed: true,
            released: false
        }
    );
    // A second tick in the same frame: the press was handed to the first tick only.
    let second = game.input.sample_tick(8);
    assert_eq!(
        second.action("jump"),
        ActionSample {
            value: 1.0,
            down: true,
            pressed: false,
            released: false
        }
    );
    // Nothing touched is left out, and reads as at rest.
    assert!(!second.actions.contains_key("move_x"));
    assert_eq!(second.action("move_x"), ActionSample::default());
    assert!(second.action("move_x").is_rest());
    assert_eq!(second.vector("move"), [0.0, 0.0]);
    // A frame with no tick, then a tick: the release is delivered once.
    game.frame(&[key(Key::Space, ButtonState::Released)]);
    game.frame(&[]);
    let third = game.input.sample_tick(9);
    assert!(third.released("jump") && !third.down("jump") && !third.pressed("jump"));
    assert!(game.input.sample_tick(10).is_empty());
}

#[test]
fn action_edges_pressed_and_released_are_exact() {
    let mut game = Game::new();
    // A tap inside one frame: one press and one release, both on the next tick.
    game.frame(&[
        key(Key::Space, ButtonState::Pressed),
        key(Key::Space, ButtonState::Released),
    ]);
    game.frame(&[]);
    let tick = game.input.sample_tick(0);
    assert!(tick.pressed("jump") && tick.released("jump"), "{tick:?}");
    assert!(!tick.down("jump"));
    assert_eq!(tick.value("jump"), 0.0);
    let after = game.input.sample_tick(1);
    assert!(!after.pressed("jump") && !after.released("jump"));
    // Held across ticks: pressed on the first tick only, released on the tick after the release.
    game.frame(&[key(Key::Space, ButtonState::Pressed)]);
    let ticks: Vec<TickInput> = (2..5).map(|t| game.input.sample_tick(t)).collect();
    assert_eq!(
        ticks.iter().map(|t| t.pressed("jump")).collect::<Vec<_>>(),
        [true, false, false]
    );
    assert!(ticks.iter().all(|t| t.down("jump") && !t.released("jump")));
    game.frame(&[key(Key::Space, ButtonState::Released)]);
    let up = game.input.sample_tick(5);
    assert!(up.released("jump") && !up.pressed("jump") && !up.down("jump"));
}

#[test]
fn the_default_move_vector_is_wasd_and_limited_to_the_circle() {
    let mut game = Game::new();
    game.frame(&[key(Key::Char('W'), ButtonState::Pressed)]);
    assert_eq!(game.input.sample_tick(0).vector("move"), [0.0, 1.0]);
    game.frame(&[key(Key::Char('A'), ButtonState::Pressed)]);
    let [x, y] = game.input.sample_tick(1).vector("move");
    assert!((x + std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12, "{x}");
    assert!((y - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12, "{y}");
    game.frame(&[
        key(Key::Char('W'), ButtonState::Released),
        key(Key::Char('S'), ButtonState::Pressed),
    ]);
    let [x, y] = game.input.sample_tick(2).vector("move");
    assert!(x < 0.0 && y < 0.0);
}

#[test]
fn gamepad_axis_binds_to_move() {
    let mut game = Game::new();
    let pad = GamepadId(3);
    game.frame(&[
        PlatformEvent::GamepadConnected(pad),
        PlatformEvent::GamepadAxis {
            id: pad,
            axis: GamepadAxis::LeftX,
            value: 1.0,
        },
    ]);
    let tick = game.input.sample_tick(0);
    assert_eq!(tick.vector("move"), [1.0, 0.0]);
    assert_eq!(tick.value("move_x"), 1.0);
    // Inside the dead zone of the stick: at rest.
    game.frame(&[PlatformEvent::GamepadAxis {
        id: pad,
        axis: GamepadAxis::LeftX,
        value: 0.1,
    }]);
    assert_eq!(game.input.sample_tick(1).vector("move"), [0.0, 0.0]);
    // Past it, rescaled from zero: (0.575 - 0.15) / 0.85 = 0.5.
    game.frame(&[PlatformEvent::GamepadAxis {
        id: pad,
        axis: GamepadAxis::LeftY,
        value: -0.575,
    }]);
    let [x, y] = game.input.sample_tick(2).vector("move");
    assert_eq!(x, 0.0);
    assert!((y + 0.5).abs() < 1e-12, "{y}");
    // The bottom face button is jump.
    game.frame(&[PlatformEvent::GamepadButton {
        id: pad,
        button: GamepadButton::South,
        state: ButtonState::Pressed,
    }]);
    assert!(game.input.sample_tick(3).pressed("jump"));
}

#[test]
fn remap_at_run_time_changes_the_binding() {
    let mut game = Game::new();
    assert_eq!(
        game.input.bindings("gameplay", "jump").unwrap(),
        Some(
            &[
                Binding::Key(Key::Space),
                Binding::GamepadButton(GamepadButton::South)
            ][..]
        )
    );
    game.input
        .rebind("gameplay", "jump", vec![Binding::Key(Key::Char('J'))])
        .unwrap();
    assert_eq!(
        game.input.bindings("gameplay", "jump").unwrap(),
        Some(&[Binding::Key(Key::Char('J'))][..])
    );
    game.frame(&[key(Key::Space, ButtonState::Pressed)]);
    assert!(
        !game.input.sample_tick(0).down("jump"),
        "the old key is gone"
    );
    game.frame(&[key(Key::Char('J'), ButtonState::Pressed)]);
    let tick = game.input.sample_tick(1);
    assert!(tick.pressed("jump") && tick.down("jump"));
    let id = game.input.id("jump").unwrap();
    assert_eq!(game.input.name(id), Some("jump"), "ids do not change");
    let code = |e: atlas_core::AtlasError| e.code().to_string();
    assert_eq!(
        code(
            game.input
                .rebind("gameplay", "fly", Vec::new())
                .unwrap_err()
        ),
        "ATL-INPUT-0003"
    );
    assert_eq!(
        code(game.input.rebind("menu", "jump", Vec::new()).unwrap_err()),
        "ATL-INPUT-0002"
    );
    assert_eq!(game.input.bindings("gameplay", "fly").unwrap(), None);
    assert_eq!(
        code(game.input.bindings("menu", "jump").unwrap_err()),
        "ATL-INPUT-0002"
    );
}

#[test]
fn a_vector_of_an_unknown_action_is_a_coded_error() {
    let built = InputBuilder::new()
        .context(
            "play",
            ActionMap::new().bind("x", Binding::Key(Key::Char('A'))),
            false,
        )
        .vector("move", "x", "y", 0.0)
        .build();
    let error = built.err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-INPUT-0005");
    assert!(error.to_string().contains("`y`"), "{error}");
    let built = InputBuilder::new()
        .context(
            "play",
            ActionMap::new().bind("y", Binding::Key(Key::Char('A'))),
            false,
        )
        .vector("move", "x", "y", 0.0)
        .build();
    assert!(built.is_err(), "the x action is checked too");
}

#[test]
fn only_the_active_contexts_of_a_map_are_activated() {
    let mut map = InputMap::defaults();
    map.contexts[0].active = false;
    let input = map.build().unwrap();
    assert_eq!(input.active_contexts().count(), 0);
    let input = InputMap::defaults().build().unwrap();
    assert_eq!(input.active_contexts().collect::<Vec<_>>(), ["gameplay"]);
}

#[test]
fn bindings_read_back_from_their_text() {
    let cases = [
        ("key:W", Binding::Key(Key::Char('W'))),
        ("key:7", Binding::Key(Key::Char('7'))),
        ("key:Space", Binding::Key(Key::Space)),
        ("key:PageDown", Binding::Key(Key::PageDown)),
        ("key:F12", Binding::Key(Key::F(12))),
        ("key:#57", Binding::Key(Key::Other(57))),
        ("key:Backquote", Binding::Key(Key::named("Backquote"))),
        ("key:Period", Binding::Key(Key::named("Period"))),
        (
            "key:Alt+Enter",
            Binding::Chord {
                modifier: Key::Alt,
                key: Key::Enter,
            },
        ),
        (
            "keys:Minus/Equal",
            Binding::KeyPair {
                negative: Key::named("Minus"),
                positive: Key::named("Equal"),
            },
        ),
        (
            "keys:A/D",
            Binding::KeyPair {
                negative: Key::Char('A'),
                positive: Key::Char('D'),
            },
        ),
        ("mouse:Right", Binding::Mouse(MouseButton::Right)),
        ("mouse:#9", Binding::Mouse(MouseButton::Other(9))),
        (
            "motion:x*0.5",
            Binding::MouseMotion {
                axis: Axis::X,
                scale: 0.5,
            },
        ),
        (
            "scroll:y",
            Binding::Scroll {
                axis: Axis::Y,
                scale: 1.0,
            },
        ),
        (
            "pad:DPadLeft",
            Binding::GamepadButton(GamepadButton::DPadLeft),
        ),
        ("pad:unplugged", Binding::GamepadLost),
        (
            "pad_axis:RightTrigger*-1.0",
            Binding::GamepadAxis {
                axis: GamepadAxis::RightTrigger,
                scale: -1.0,
            },
        ),
        (
            "pad_axis:LeftY+",
            Binding::GamepadHalfAxis {
                axis: GamepadAxis::LeftY,
                positive: true,
                scale: 1.0,
            },
        ),
        (
            "pad_axis:LeftX-*0.5",
            Binding::GamepadHalfAxis {
                axis: GamepadAxis::LeftX,
                positive: false,
                scale: 0.5,
            },
        ),
        (
            "pads:West/East",
            Binding::GamepadButtonPair {
                negative: GamepadButton::West,
                positive: GamepadButton::East,
            },
        ),
    ];
    for (text, binding) in cases {
        assert_eq!(Binding::parse(text).unwrap(), binding, "{text}");
        assert_eq!(binding.to_string(), text, "{binding:?}");
    }
    assert_eq!(
        Binding::parse("motion:y*2").unwrap().to_string(),
        "motion:y*2.0"
    );
    // A key with a place name written as its platform code (as projects did before the name)
    // still reads, and is written back by its name.
    assert_eq!(
        Binding::parse("key:#1462265726").unwrap().to_string(),
        "key:Backquote"
    );
}

#[test]
fn a_binding_that_is_not_one_is_a_coded_error_naming_the_text() {
    for bad in [
        "",
        "W",
        "key:",
        "key:w",
        "key:F0",
        "key:F25",
        "key:Spacebar",
        "key:#x",
        "keys:A",
        "keys:A/",
        "keys:/D",
        "mouse:Top",
        "motion:z",
        "motion:x*",
        "motion:x*inf",
        "scroll:y*nan",
        "pad:A",
        "pad_axis:LeftZ",
        "pad_axis:LeftX*fast",
        "pad_axis:LeftY+-",
        "pad_axis:+",
        "pad_axis:LeftY+*",
        "pads:South",
        "pads:South/Up",
        "joystick:1",
        "key:backquote",
        "key:Alt+",
        "key:+Enter",
        "key:A+Enter",
        "key:Alt+Shift",
        "key:Alt+Spacebar",
        "keys:Alt+A/D",
    ] {
        let error = Binding::parse(bad).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-INPUT-0004", "{bad}: {error}");
        assert!(error.to_string().contains(&format!("`{bad}`")), "{error}");
    }
}

fn any_binding() -> impl Strategy<Value = Binding> {
    let key = prop_oneof![
        proptest::char::range('A', 'Z').prop_map(Key::Char),
        proptest::char::range('0', '9').prop_map(Key::Char),
        (1_u8..=24).prop_map(Key::F),
        any::<u32>().prop_map(Key::Other),
        Just(Key::Space),
        Just(Key::Super),
    ];
    let scale = prop_oneof![Just(1.0), -1.0e6..1.0e6_f64];
    let axis = prop_oneof![Just(Axis::X), Just(Axis::Y)];
    prop_oneof![
        Just(Binding::GamepadLost),
        key.clone().prop_map(Binding::Key),
        (key.clone(), key.clone())
            .prop_map(|(negative, positive)| Binding::KeyPair { negative, positive }),
        (
            prop_oneof![
                Just(Key::Shift),
                Just(Key::Control),
                Just(Key::Alt),
                Just(Key::Super)
            ],
            key.prop_filter("the key of a chord is not a modifier", |k| *k != Key::Super),
        )
            .prop_map(|(modifier, key)| Binding::Chord { modifier, key }),
        any::<u16>().prop_map(|c| Binding::Mouse(MouseButton::Other(c))),
        (axis.clone(), scale.clone())
            .prop_map(|(axis, scale)| Binding::MouseMotion { axis, scale }),
        (axis, scale.clone()).prop_map(|(axis, scale)| Binding::Scroll { axis, scale }),
        scale.clone().prop_map(|scale| Binding::GamepadAxis {
            axis: GamepadAxis::LeftY,
            scale
        }),
        (any::<bool>(), scale).prop_map(|(positive, scale)| Binding::GamepadHalfAxis {
            axis: GamepadAxis::RightX,
            positive,
            scale
        }),
    ]
}

proptest! {
    #[test]
    fn every_binding_reads_back_from_its_text(binding in any_binding()) {
        prop_assert_eq!(Binding::parse(&binding.to_string()).unwrap(), binding);
    }

    #[test]
    fn reading_any_text_never_panics(text in "\\PC{0,24}") {
        let _ = Binding::parse(&text);
    }
}
