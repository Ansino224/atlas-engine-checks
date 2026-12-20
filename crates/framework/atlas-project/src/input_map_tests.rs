//! The input map of a project: its `.atl` document, the `input.map` setting and the defaults.

use atlas_input::{Binding, InputMap};
use atlas_platform::{GamepadAxis, GamepadButton, Key};

use crate::testutil::Scratch;
use crate::{
    input_map, input_map_of, with_ui_actions, Manifest, DEFAULT_INPUT_MAP, INPUT_MAP_FILE,
    UI_ACTIONS, UI_CONTEXT,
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

/// The engine's default map with the interface's actions: what a project without a document
/// gets.
fn defaults() -> InputMap {
    with_ui_actions(InputMap::defaults()).unwrap()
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
    assert_eq!(map.contexts.len(), 3, "the two of the project and `ui`");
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
        ["play", UI_CONTEXT]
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
        let ui = map.contexts.last().unwrap();
        assert_eq!(ui.name, UI_CONTEXT);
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
    let ui = &defaults.contexts.last().unwrap().actions;
    assert_eq!(
        ui.get("ui_up").unwrap().bindings,
        [
            Binding::Key(Key::Up),
            Binding::GamepadButton(GamepadButton::DPadUp),
            Binding::GamepadAxis {
                axis: GamepadAxis::LeftY,
                scale: 1.0
            },
        ]
    );
    let down = &ui.get("ui_down").unwrap().bindings;
    assert_eq!(
        down[2],
        Binding::GamepadAxis {
            axis: GamepadAxis::LeftY,
            scale: -1.0
        }
    );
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
    assert_eq!(map.contexts.len(), 2);
    let ui = &map.contexts[1].actions;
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
    assert_eq!(map.contexts.len(), 1);
    assert_eq!(map.contexts[0].name, "mine");
    // The interface's actions are not written into the document itself.
    assert_eq!(input_map_of(INPUT_MAP_FILE, own).unwrap().contexts.len(), 1);
}

#[test]
fn an_unreadable_input_map_is_an_io_error() {
    let scratch = Scratch::new();
    std::fs::create_dir_all(scratch.path().join(INPUT_MAP_FILE)).unwrap();
    let error = input_map(scratch.path(), &Manifest::new("p").unwrap()).unwrap_err();
    assert_eq!(code(&error), "ATL-PROJECT-0005", "{error}");
}
