//! The input map of a project: its `.atl` document, the `input.map` setting and the defaults.

use atlas_input::{Binding, InputMap};
use atlas_platform::{GamepadAxis, GamepadButton, Key};

use crate::testutil::Scratch;
use crate::{
    engine_bindings, input_map, input_map_of, with_engine_actions, with_ui_actions, Manifest,
    CONSOLE_ACTION, DEBUG_OVERLAY_ACTION, DEFAULT_INPUT_MAP, ENGINE_ACTIONS, ENGINE_CONTEXT,
    FULLSCREEN_ACTION, INPUT_MAP_FILE, POINTER_RELEASE_ACTION, UI_ACTIONS, UI_CONTEXT,
};

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

fn map_in(settings: Option<&str>, files: &[(&str, &str)]) -> atlas_core::Result<InputMap> {
    let scratch = Scratch::new();
    if let Some(settings) = settings {
        std::fs::write(scratch.path().join("settings.atl"), settings).unwrap();
    }
    for (path, text) in files {
        std::fs::write(scratch.path().join(path), text).unwrap();
    }
    input_map(scratch.path(), &Manifest::new("p").unwrap())
}

/// The engine's default map with the interface's and the engine's actions: what a project
/// without a document gets.
fn defaults() -> InputMap {
    with_engine_actions(with_ui_actions(InputMap::defaults()).unwrap()).unwrap()
}

/// The context named `name` of `map`.
fn context<'a>(map: &'a InputMap, name: &str) -> &'a atlas_input::ContextDef {
    map.contexts.iter().find(|c| c.name == name).unwrap()
}

#[test]
fn input_map_is_project_data_with_defaults() {
    // No document: the engine's default map, with the interface's actions.
    assert_eq!(map_in(None, &[]).unwrap(), defaults());
    // The template's document is the default map written out.
    assert_eq!(INPUT_MAP_FILE, "input.atl");
    assert_eq!(
        input_map_of(INPUT_MAP_FILE, DEFAULT_INPUT_MAP).unwrap(),
        InputMap::defaults()
    );
    // A project's own document replaces the defaults.
    let own = "//! atlas input 1
{
  contexts: [
    { name: \"menu\", active: false, blocks_lower: true, actions: [
      { name: \"accept\", bindings: [\"key:Enter\"], threshold: 0.25 },
    ] },
    { name: \"play\", actions: [ { name: \"fire\", bindings: [\"mouse:Left\", \"key:F\"], deadzone: 0.2 } ] },
  ],
}
";
    let map = map_in(None, &[(INPUT_MAP_FILE, own)]).unwrap();
    assert_eq!(
        map.contexts.len(),
        4,
        "the two of the project, `ui` and `engine`"
    );
    let menu = &map.contexts[0];
    assert_eq!(menu.name, "menu");
    assert!(!menu.active && menu.blocks_lower);
    let accept = menu.actions.get("accept").unwrap();
    assert_eq!(accept.bindings, [Binding::Key(Key::Enter)]);
    assert!((accept.threshold - 0.25).abs() < 1e-12);
    let play = &map.contexts[1];
    assert!(
        play.active && !play.blocks_lower,
        "the defaults of a context"
    );
    let fire = play.actions.get("fire").unwrap();
    assert_eq!(fire.bindings.len(), 2);
    assert!((fire.deadzone - 0.2).abs() < 1e-12);
    assert!(
        (fire.threshold - 0.5).abs() < 1e-12,
        "the default threshold"
    );
    assert!(map.vectors.is_empty());
    let input = map.build().unwrap();
    assert_eq!(
        input.active_contexts().collect::<Vec<_>>(),
        ["play", UI_CONTEXT, ENGINE_CONTEXT]
    );
}

#[test]
fn the_input_map_setting_names_the_document() {
    let settings = "//! atlas settings 1\n{ input: { map: \"config/keys.atl\" } }\n";
    let scratch = Scratch::new();
    std::fs::create_dir_all(scratch.path().join("config")).unwrap();
    std::fs::write(scratch.path().join("settings.atl"), settings).unwrap();
    std::fs::write(
        scratch.path().join("config/keys.atl"),
        "//! atlas input 1\n{ contexts: [ { name: \"only\", actions: [] } ] }\n",
    )
    .unwrap();
    let map = input_map(scratch.path(), &Manifest::new("p").unwrap()).unwrap();
    assert_eq!(map.contexts[0].name, "only");
    // A document the setting names must exist.
    let error = map_in(Some(settings), &[]).unwrap_err();
    assert_eq!(code(&error), "ATL-PROJECT-0005", "{error}");
    // Settings without the key: the default file name, then the defaults.
    let plain = "//! atlas settings 1\n{ format: { max_values: 10 } }\n";
    assert_eq!(map_in(Some(plain), &[]).unwrap(), defaults());
}

#[test]
fn a_bad_input_map_setting_is_a_coded_error_naming_the_key() {
    for bad in [
        "{ input: 3 }",
        "{ input: { map: 3 } }",
        "{ input: { map: \"\" } }",
    ] {
        let error = map_in(Some(&format!("//! atlas settings 1\n{bad}\n")), &[]).unwrap_err();
        assert_eq!(code(&error), "ATL-PROJECT-0024", "{bad}: {error}");
        assert!(error.to_string().contains("`input"), "{error}");
    }
}

#[test]
fn a_bad_input_map_is_a_coded_error_naming_the_place() {
    let cases = [
        ("{ contexts: 1 }", "contexts"),
        ("{ }", "contexts"),
        ("{ contexts: [ 1 ] }", "contexts[0]"),
        ("{ contexts: [ { actions: [] } ] }", "contexts[0].name"),
        ("{ contexts: [ { name: 1, actions: [] } ] }", "contexts[0].name"),
        ("{ contexts: [ { name: \"a\" } ] }", "contexts[0].actions"),
        ("{ contexts: [ { name: \"a\", active: 1, actions: [] } ] }", "contexts[0].active"),
        ("{ contexts: [ { name: \"a\", blocks_lower: \"no\", actions: [] } ] }", "contexts[0].blocks_lower"),
        ("{ contexts: [ { name: \"a\", actions: [ 2 ] } ] }", "contexts[0].actions[0]"),
        ("{ contexts: [ { name: \"a\", actions: [ { bindings: [] } ] } ] }", "contexts[0].actions[0].name"),
        ("{ contexts: [ { name: \"a\", actions: [ { name: \"x\" } ] } ] }", "contexts[0].actions[0].bindings"),
        ("{ contexts: [ { name: \"a\", actions: [ { name: \"x\", bindings: [ 1 ] } ] } ] }", "contexts[0].actions[0].bindings[0]"),
        ("{ contexts: [ { name: \"a\", actions: [ { name: \"x\", bindings: [ \"key:w\" ] } ] } ] }", "contexts[0].actions[0].bindings[0]"),
        ("{ contexts: [ { name: \"a\", actions: [ { name: \"x\", bindings: [], deadzone: 1.0 } ] } ] }", "contexts[0].actions[0].deadzone"),
        ("{ contexts: [ { name: \"a\", actions: [ { name: \"x\", bindings: [], deadzone: -0.1 } ] } ] }", "contexts[0].actions[0].deadzone"),
        ("{ contexts: [ { name: \"a\", actions: [ { name: \"x\", bindings: [], deadzone: \"z\" } ] } ] }", "contexts[0].actions[0].deadzone"),
        ("{ contexts: [ { name: \"a\", actions: [ { name: \"x\", bindings: [], threshold: 0 } ] } ] }", "contexts[0].actions[0].threshold"),
        ("{ contexts: [ { name: \"a\", actions: [ { name: \"x\", bindings: [] }, { name: \"x\", bindings: [] } ] } ] }", "contexts[0].actions[1].name"),
        ("{ contexts: [], vectors: 1 }", "vectors"),
        ("{ contexts: [], vectors: [ 1 ] }", "vectors[0]"),
        ("{ contexts: [], vectors: [ { x: \"a\", y: \"b\" } ] }", "vectors[0].name"),
        ("{ contexts: [], vectors: [ { name: \"v\", y: \"b\" } ] }", "vectors[0].x"),
        ("{ contexts: [], vectors: [ { name: \"v\", x: \"a\" } ] }", "vectors[0].y"),
        ("{ contexts: [], vectors: [ { name: \"v\", x: \"a\", y: \"b\", deadzone: 2 } ] }", "vectors[0].deadzone"),
    ];
    for (body, key) in cases {
        let text = format!("//! atlas input 1\n{body}\n");
        let error = input_map_of("input.atl", &text).unwrap_err();
        assert_eq!(code(&error), "ATL-PROJECT-0024", "{body}: {error}");
        assert!(
            error.to_string().contains(&format!("`{key}`")),
            "{body}: {error}"
        );
    }
    // A document of another type, and text that is not a document.
    let error = input_map_of("input.atl", "//! atlas settings 1\n{ contexts: [] }\n").unwrap_err();
    assert_eq!(code(&error), "ATL-PROJECT-0024", "{error}");
    let error = input_map_of("input.atl", "//! atlas input 1\n{ contexts: [\n").unwrap_err();
    assert!(code(&error).starts_with("ATL-FORMAT-"), "{error}");
}

#[test]
fn every_input_map_has_the_ui_actions() {
    let own = "//! atlas input 1\n{ contexts: [ { name: \"play\", actions: [] } ] }\n";
    for map in [
        map_in(None, &[]).unwrap(),
        map_in(None, &[(INPUT_MAP_FILE, own)]).unwrap(),
    ] {
        let ui = context(&map, UI_CONTEXT);
        assert!(ui.active && !ui.blocks_lower, "on top, blocking nothing");
        let names: Vec<&str> = ui.actions.names().collect();
        let mut expected: Vec<&str> = UI_ACTIONS.iter().map(|(n, _)| *n).collect();
        expected.sort_unstable();
        assert_eq!(names, expected);
        for (name, bindings) in UI_ACTIONS {
            let def = ui.actions.get(name).unwrap();
            assert_eq!(def.bindings.len(), bindings.len(), "{name}");
            assert!((def.threshold - 0.5).abs() < 1e-12, "{name}");
            assert!((def.deadzone - 0.15).abs() < 1e-12, "{name}");
        }
        map.build().unwrap();
    }
    let defaults = defaults();
    let ui = &context(&defaults, UI_CONTEXT).actions;
    assert_eq!(
        ui.get("ui_up").unwrap().bindings,
        [
            Binding::Key(Key::Up),
            Binding::GamepadButton(GamepadButton::DPadUp),
            Binding::GamepadHalfAxis {
                axis: GamepadAxis::LeftY,
                positive: true,
                scale: 1.0
            },
        ]
    );
    let down = &ui.get("ui_down").unwrap().bindings;
    assert_eq!(
        down[2],
        Binding::GamepadHalfAxis {
            axis: GamepadAxis::LeftY,
            positive: false,
            scale: 1.0
        }
    );
    for (name, axis, positive) in [
        ("ui_left", GamepadAxis::LeftX, false),
        ("ui_right", GamepadAxis::LeftX, true),
    ] {
        assert_eq!(
            ui.get(name).unwrap().bindings[2],
            Binding::GamepadHalfAxis {
                axis,
                positive,
                scale: 1.0
            },
            "{name}"
        );
    }
    assert_eq!(
        ui.get("ui_accept").unwrap().bindings,
        [
            Binding::Key(Key::Enter),
            Binding::GamepadButton(GamepadButton::South)
        ]
    );
    assert_eq!(
        ui.get("ui_back").unwrap().bindings,
        [
            Binding::Key(Key::Escape),
            Binding::GamepadButton(GamepadButton::East)
        ]
    );
}

#[test]
fn a_project_remaps_a_ui_action() {
    // Defining a UI action in its own map replaces the default of that action only.
    let own = "//! atlas input 1\n{ contexts: [ { name: \"menu\", actions: [\n\
        { name: \"ui_accept\", bindings: [\"key:F\"] } ] } ] }\n";
    let map = map_in(None, &[(INPUT_MAP_FILE, own)]).unwrap();
    assert_eq!(map.contexts.len(), 3);
    let ui = &context(&map, UI_CONTEXT).actions;
    assert!(ui.get("ui_accept").is_none());
    assert_eq!(ui.names().count(), UI_ACTIONS.len() - 1);
    assert_eq!(
        map.contexts[0].actions.get("ui_accept").unwrap().bindings,
        [Binding::Key(Key::Char('F'))]
    );
    // A map that defines them all gets no `ui` context.
    let mut all = String::from("//! atlas input 1\n{ contexts: [ { name: \"mine\", actions: [\n");
    for (name, _) in UI_ACTIONS {
        all.push_str("{ name: \"");
        all.push_str(name);
        all.push_str("\", bindings: [] },\n");
    }
    all.push_str("] } ] }\n");
    let map = map_in(None, &[(INPUT_MAP_FILE, &all)]).unwrap();
    assert_eq!(map.contexts.len(), 2, "`mine` and `engine`");
    assert_eq!(map.contexts[0].name, "mine");
    // The interface's actions are not written into the document itself.
    assert_eq!(input_map_of(INPUT_MAP_FILE, own).unwrap().contexts.len(), 1);
}

/// The focus moves (up, down) a recorded left stick Y makes through the default interface
/// actions: the readings are fed one frame each, and a tick is sampled after every
/// `frames_per_tick` frames; a move counts as the game interface counts it (`with_presses`:
/// the action went down since the last tick, with a value of zero or more).
fn focus_moves(readings: &[f64], frames_per_tick: usize) -> (usize, usize) {
    use atlas_platform::{GamepadId, InputState, PlatformEvent};
    let pad = GamepadId(1);
    let mut input = defaults().build().unwrap();
    let mut raw = InputState::default();
    raw.apply(&PlatformEvent::GamepadConnected(pad));
    let (mut up, mut down) = (0, 0);
    for (frame, value) in readings.iter().enumerate() {
        raw.begin_frame();
        raw.apply(&PlatformEvent::GamepadAxis {
            id: pad,
            axis: GamepadAxis::LeftY,
            value: *value,
        });
        input.update(&raw);
        if (frame + 1) % frames_per_tick == 0 {
            let tick = input.sample_tick(frame as u64);
            let moved = |name: &str| {
                let sample = tick.action(name);
                usize::from(sample.pressed && sample.value >= 0.0)
            };
            up += moved("ui_up");
            down += moved("ui_down");
        }
    }
    (up, down)
}

#[test]
fn a_stick_flick_moves_ui_focus_once() {
    // A flick up: the stick goes to a positive peak and springs back past the centre a little
    // before it rests (L-ui-runtime-11).
    let flick = [0.0, 0.6, 0.95, 0.3, -0.2, -0.05, 0.0, 0.0];
    assert_eq!(focus_moves(&flick, 1), (1, 0), "one frame per tick");
    // The whole flick between two ticks: the tick sees the press and the rebound at once.
    assert_eq!(
        focus_moves(&[0.95, -0.2], 2),
        (1, 0),
        "peak and rebound in one tick"
    );
    assert_eq!(
        focus_moves(&[0.95, 0.0], 2),
        (1, 0),
        "pushed and released in one tick"
    );
    // A flick down is the mirror.
    assert_eq!(focus_moves(&[-0.95, 0.2], 2), (0, 1), "a flick down");
    // A rebound that is a push of its own (past the threshold) is a second move.
    assert_eq!(
        focus_moves(&[0.95, 0.0, -0.95, 0.0], 1),
        (1, 1),
        "two pushes"
    );
}

#[test]
fn an_unreadable_input_map_is_an_io_error() {
    let scratch = Scratch::new();
    std::fs::create_dir_all(scratch.path().join(INPUT_MAP_FILE)).unwrap();
    let error = input_map(scratch.path(), &Manifest::new("p").unwrap()).unwrap_err();
    assert_eq!(code(&error), "ATL-PROJECT-0005", "{error}");
}

/// A project's own document with `actions` (the action lines) in a context `play`.
fn own_map(actions: &str) -> InputMap {
    let own = format!(
        "//! atlas input 1\n{{ contexts: [ {{ name: \"play\", actions: [\n{actions}\n] }} ] }}\n"
    );
    map_in(None, &[(INPUT_MAP_FILE, &own)]).unwrap()
}

#[test]
fn engine_actions_are_added_when_absent() {
    for map in [map_in(None, &[]).unwrap(), own_map("")] {
        let engine = map.contexts.last().unwrap();
        assert_eq!(engine.name, ENGINE_CONTEXT, "on top of every context");
        assert!(engine.active && !engine.blocks_lower, "blocking nothing");
        let mut expected: Vec<&str> = ENGINE_ACTIONS.iter().map(|(n, _)| *n).collect();
        expected.sort_unstable();
        assert_eq!(engine.actions.names().collect::<Vec<_>>(), expected);
        map.build().unwrap();
        let keys = |name| engine_bindings(&map, name).unwrap();
        assert_eq!(
            keys(POINTER_RELEASE_ACTION),
            [],
            "no release key by default"
        );
        assert_eq!(keys(FULLSCREEN_ACTION), [Binding::Key(Key::F(11))]);
        assert_eq!(
            keys(CONSOLE_ACTION),
            [Binding::Key(Key::named("Backquote"))],
            "the key left of 1"
        );
        assert_eq!(keys(DEBUG_OVERLAY_ACTION), [Binding::Key(Key::F(3))]);
        for (name, _) in ENGINE_ACTIONS {
            let def = engine.actions.get(name).unwrap();
            assert!((def.threshold - 0.5).abs() < 1e-12, "{name}");
            assert!(def.deadzone.abs() < 1e-12, "{name}");
        }
    }
    // Escape stays the game's: only `ui_back` has it.
    let defaults = defaults();
    for context in &defaults.contexts {
        for name in context.actions.names() {
            let escape = Binding::Key(Key::Escape);
            let has = context
                .actions
                .get(name)
                .unwrap()
                .bindings
                .contains(&escape);
            assert_eq!(has, name == "ui_back", "{name} has Escape");
        }
    }
    // A project's own binding replaces the default of that action only.
    let map = own_map("{ name: \"pointer_release\", bindings: [\"key:P\"] }");
    assert_eq!(
        engine_bindings(&map, POINTER_RELEASE_ACTION).unwrap(),
        [Binding::Key(Key::Char('P'))]
    );
    let engine = context(&map, ENGINE_CONTEXT);
    assert!(engine.actions.get(POINTER_RELEASE_ACTION).is_none());
    assert_eq!(engine.actions.names().count(), ENGINE_ACTIONS.len() - 1);
    // A map that defines them all gets no `engine` context; the document never holds them.
    let all = ENGINE_ACTIONS
        .iter()
        .map(|(name, _)| format!("{{ name: \"{name}\", bindings: [] }}"))
        .collect::<Vec<_>>()
        .join(",\n");
    let map = own_map(&all);
    assert!(map.contexts.iter().all(|c| c.name != ENGINE_CONTEXT));
    let plain = "//! atlas input 1\n{ contexts: [ { name: \"play\", actions: [] } ] }\n";
    assert_eq!(
        input_map_of(INPUT_MAP_FILE, plain).unwrap().contexts.len(),
        1
    );
    // Without the action anywhere there are no bindings to read.
    assert_eq!(engine_bindings(&InputMap::defaults(), CONSOLE_ACTION), None);
}

#[test]
fn an_engine_action_with_no_binding_has_no_key() {
    for (name, _) in ENGINE_ACTIONS {
        let map = own_map(&format!("{{ name: \"{name}\", bindings: [] }}"));
        assert_eq!(engine_bindings(&map, name), Some(Vec::new()), "{name}");
        let pressed = map.contexts.iter().filter_map(|c| c.actions.get(name));
        assert_eq!(pressed.count(), 1, "{name}: only the project's, empty");
    }
    // Bindings of the action in several contexts are all read, in order.
    let own = "//! atlas input 1\n{ contexts: [\n\
        { name: \"a\", actions: [ { name: \"fullscreen_toggle\", bindings: [\"key:F\"] } ] },\n\
        { name: \"b\", actions: [ { name: \"fullscreen_toggle\", bindings: [\"pad:Start\"] } ] } ] }\n";
    let map = map_in(None, &[(INPUT_MAP_FILE, own)]).unwrap();
    assert_eq!(
        engine_bindings(&map, FULLSCREEN_ACTION).unwrap(),
        [
            Binding::Key(Key::Char('F')),
            Binding::GamepadButton(GamepadButton::Start)
        ]
    );
}

#[test]
fn an_empty_console_has_no_toggle() {
    let map = own_map("{ name: \"console\", bindings: [] }");
    assert_eq!(engine_bindings(&map, CONSOLE_ACTION), Some(Vec::new()));
    // The other engine actions keep their defaults.
    assert_eq!(
        engine_bindings(&map, DEBUG_OVERLAY_ACTION).unwrap(),
        [Binding::Key(Key::F(3))]
    );
}
