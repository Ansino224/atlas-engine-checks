//! The game interface in a project run: the data project of `tests/ui_project` shows a menu
//! and a HUD (`UiScreen` entities); a click on a button reaches the next tick, where the
//! project's script reads it and hides the menu, and the HUD's bindings follow the world.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(clippy::float_cmp, reason = "the places are whole metres")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_platform::{
    ButtonState, GamepadButton, GamepadId, InputState, Key, MouseButton, PlatformEvent,
};
use atlas_reflect::reflect;
use atlas_replay::Recording;
use atlas_sim::System;
use atlas_ui::layout::PhysRect;
use atlas_ui_runtime::{BoundValue, GameUiView};

use crate::project::{run_project, ProjectRun};

/// The fixture project, file by file.
const PROJECT: [(&str, &str); 6] = [
    (
        "project.atl",
        include_str!("../tests/ui_project/project.atl"),
    ),
    (
        "settings.atl",
        include_str!("../tests/ui_project/settings.atl"),
    ),
    (
        "scenes/main.atl",
        include_str!("../tests/ui_project/scenes/main.atl"),
    ),
    (
        "ui/menu.atl",
        include_str!("../tests/ui_project/ui/menu.atl"),
    ),
    ("ui/hud.atl", include_str!("../tests/ui_project/ui/hud.atl")),
    (
        "scripts/menu.as",
        include_str!("../tests/ui_project/scripts/menu.as"),
    ),
];

/// A copy of the fixture project, removed on drop.
pub(crate) struct Game(PathBuf);

impl Game {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-game-ui-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in PROJECT {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn run(&self) -> ProjectRun {
        run_project(self.path(), |_| {}).unwrap()
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A press and release of the left button at the centre of `r`.
fn click(r: PhysRect) -> Vec<PlatformEvent> {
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

/// The place of the moved entity, `ent_player1`.
fn place(run: &mut ProjectRun) -> [f64; 3] {
    run.places()
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == "ent_player1")
        .unwrap()
        .1
}

/// One frame of `view` over the run's interface; the commands its clicks raised.
fn frame(view: &mut GameUiView, run: &ProjectRun, events: &[PlatformEvent]) -> Vec<String> {
    let out = view.frame(&run.ui_state().unwrap(), (640, 360), events);
    assert_eq!(out.error, None);
    out.clicks
}

#[test]
fn script_reads_button_event_and_hides_a_screen() {
    let game = Game::new();
    let mut run = game.run();
    run.record();
    let state = run.ui_state().unwrap();
    assert!(state.visible("menu") && state.visible("hud"));
    let mut view = run.ui_view().unwrap().unwrap();
    frame(&mut view, &run, &[]);
    // Where nothing is drawn the picture is transparent: the scene shows through.
    let surface = view.surface();
    let below_menu = surface.stride * 300 + 4 * 320;
    assert_eq!(&surface.data[below_menu..below_menu + 4], [0, 0, 0, 0]);
    assert_eq!(&surface.data[..4], [0, 0, 0, 0]);
    let start = view.rect("menu", &["card", "start"]).unwrap();
    // The click is a command of the frame; the next tick reads it.
    let clicks = frame(&mut view, &run, &click(start));
    assert_eq!(clicks, ["ui:start"]);
    run.ui_press(&clicks);
    run.step().unwrap();
    assert_eq!(
        place(&mut run),
        [0.0, 1.0, 0.0],
        "the script read the event"
    );
    let state = run.ui_state().unwrap();
    assert!(!state.visible("menu"), "the script hid the menu");
    assert!(state.visible("hud"));
    // A hidden screen takes no click; an event lasts one tick.
    assert!(frame(&mut view, &run, &click(start)).is_empty());
    run.step().unwrap();
    assert_eq!(place(&mut run), [0.0, 1.0, 0.0]);
    // The HUD's button raises the input action `jump`.
    let jump = view.rect("hud", &["jump"]).unwrap();
    let clicks = frame(&mut view, &run, &click(jump));
    assert_eq!(clicks, ["jump"]);
    run.ui_press(&clicks);
    run.step().unwrap();
    assert_eq!(place(&mut run), [1.0, 1.0, 0.0]);
    // The bindings follow the world once per tick.
    let state = run.ui_state().unwrap();
    assert_eq!(
        state.value("hud", &["status", "x"]),
        Some(&BoundValue::Text("x 1".to_owned()))
    );
    assert_eq!(
        state.value("hud", &["status", "height"]),
        Some(&BoundValue::Fraction(0.25))
    );
    // The clicks are part of the recorded input: a replay ends in the same place.
    let recording = Recording::from_atl(&run.take_recording().unwrap().to_atl().unwrap()).unwrap();
    let mut replay = game.run();
    replay.replay(&recording).unwrap();
    for _ in 0..3 {
        replay.step().unwrap();
    }
    assert_eq!(replay.report().unwrap(), run.report().unwrap());
    assert!(!replay.ui_state().unwrap().visible("menu"));
}

/// A resource of the project the interface binds to.
#[derive(Clone, Debug, Default, PartialEq)]
struct Score {
    points: i64,
}
reflect!(Score { points: i64 });

#[test]
fn a_label_binds_to_a_resource_the_project_registers() {
    let game = Game::new();
    let hud = PROJECT[4].1.replace(
        "{ kind: \"label\", key: \"x\",",
        "{ kind: \"label\", key: \"score\", format: \"{} pts\", bind: { resource: \"Score\", field: \"points\" } },\n        { kind: \"label\", key: \"x\",",
    );
    std::fs::write(game.path().join("ui/hud.atl"), hud).unwrap();
    // Unregistered, the binding does not resolve and the project is refused.
    let error = run_project(game.path(), |_| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-UIR-0002");
    let mut run = run_project(game.path(), |p| {
        p.ui_resource::<Score>();
        p.add(System::new("score", |ctx| {
            let points = ctx.resources.get::<Score>().map_or(0, |s| s.points);
            ctx.resources.insert(Score { points: points + 5 });
            Ok(())
        }));
    })
    .unwrap();
    let score = |run: &ProjectRun| {
        run.ui_state()
            .unwrap()
            .value("hud", &["status", "score"])
            .cloned()
    };
    assert_eq!(
        score(&run),
        None,
        "nothing before the first tick inserts it"
    );
    run.step().unwrap();
    run.step().unwrap();
    assert_eq!(score(&run), Some(BoundValue::Text("10 pts".to_owned())));
}

/// GS-1b: a HUD label bound to the game value `course.clock` shows what a script set in the
/// tick before, and a bar takes its max from another value; never set, both draw empty.
#[test]
fn a_script_value_reaches_the_hud_after_the_tick() {
    let game = Game::new();
    let hud = PROJECT[4].1.replace(
        "{ kind: \"label\", key: \"x\",",
        "{ kind: \"label\", key: \"clock\", format: \"{} s\", bind: { value: \"course.clock\" } },\n        { kind: \"bar\", key: \"fill\", width: 100, height: 8, bind: { value: \"course.clock\", max: \"course.length\" } },\n        { kind: \"label\", key: \"x\",",
    );
    std::fs::write(game.path().join("ui/hud.atl"), hud).unwrap();
    std::fs::write(
        game.path().join("scripts/clock.as"),
        "void tick() {\n    value_set_number(\"course.clock\", value_number(\"course.clock\") + 1.5);\n    value_set_number(\"course.length\", 6.0);\n}\n",
    )
    .unwrap();
    let mut run = game.run();
    let shown = |run: &ProjectRun, key: &str| {
        run.ui_state()
            .unwrap()
            .value("hud", &["status", key])
            .cloned()
    };
    assert_eq!(shown(&run, "clock"), None, "never set: an empty label");
    assert_eq!(shown(&run, "fill"), None, "never set: an empty bar");
    run.step().unwrap();
    assert_eq!(
        shown(&run, "clock"),
        Some(BoundValue::Text("1.50 s".to_owned()))
    );
    assert_eq!(shown(&run, "fill"), Some(BoundValue::Fraction(0.25)));
    run.step().unwrap();
    assert_eq!(
        shown(&run, "clock"),
        Some(BoundValue::Text("3 s".to_owned()))
    );
    assert_eq!(shown(&run, "fill"), Some(BoundValue::Fraction(0.5)));
}

/// A document binds a value by the name rule the scripts set it by (the interface crate keeps
/// its own copy of the rule, so this test keeps them equal).
#[test]
fn a_bound_value_name_follows_the_scripts_name_rule() {
    let long = "a".repeat(64);
    let longer = "a".repeat(65);
    for name in [
        "course.clock",
        "A_b.9",
        "",
        "has space",
        "dash-name",
        "\u{e9}",
        long.as_str(),
        longer.as_str(),
    ] {
        let text = format!(
            "//! atlas ui 1\n{{ name: \"hud\", reference: [320, 180], elements: [ {{ kind: \"label\", key: \"v\", bind: {{ value: \"{name}\" }} }} ] }}\n"
        );
        assert_eq!(
            atlas_ui_runtime::parse_document("ui/hud.atl", &text).is_ok(),
            atlas_script_as::value_name_ok(name),
            "{name:?}"
        );
    }
}

#[test]
fn the_event_prefix_is_the_one_scripts_read() {
    assert_eq!(
        atlas_ui_runtime::EVENT_PREFIX,
        atlas_script_as::UI_EVENT_PREFIX
    );
}

#[test]
fn a_run_without_screens_has_no_interface() {
    let game = Game::new();
    std::fs::write(
        game.path().join("scenes/main.atl"),
        "//! atlas scene 1\n{ entities: [ { id: \"ent_player1\", transform: { position: [0.0, 0.0, 0.0] } } ] }\n",
    )
    .unwrap();
    std::fs::remove_file(game.path().join("scripts/menu.as")).unwrap();
    let run = game.run();
    assert!(run.ui_state().is_none());
}

/// A key or a controller button changing state.
fn key(key: Key, state: ButtonState) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state,
        repeat: false,
    }
}

fn pad(button: GamepadButton, state: ButtonState) -> PlatformEvent {
    PlatformEvent::GamepadButton {
        id: GamepadId(0),
        button,
        state,
    }
}

/// A key or a button as an event of a state.
type Press = fn(ButtonState) -> PlatformEvent;

/// Each event pressed at its tick and released at the next.
fn taps(events: &[(u64, Press)]) -> Vec<(u64, PlatformEvent)> {
    let mut out = Vec::new();
    for (tick, event) in events {
        out.push((*tick, event(ButtonState::Pressed)));
        out.push((*tick + 1, event(ButtonState::Released)));
    }
    out
}

/// What a run did, frame by frame: the focused element after each frame and the commands it
/// raised.
#[derive(Debug, Default, PartialEq)]
struct Trail {
    focus: Vec<Option<(String, String)>>,
    commands: Vec<String>,
}

/// Runs `ticks` ticks with `script`'s raw events (a replaying run ignores them); after each
/// tick the run's interface moves go to `view`, a frame is drawn and its commands join the
/// next tick, as the window does.
fn drive(
    run: &mut ProjectRun,
    view: &mut GameUiView,
    ticks: u64,
    script: &[(u64, PlatformEvent)],
) -> Trail {
    let mut raw = InputState::default();
    let mut trail = Trail::default();
    for tick in 0..ticks {
        raw.begin_frame();
        for (_, event) in script.iter().filter(|(t, _)| *t == tick) {
            raw.apply(event);
        }
        run.feed(&raw);
        run.step().unwrap();
        view.navigate(&run.ui_take_nav());
        let clicks = frame(view, run, &[]);
        run.ui_press(&clicks);
        trail.focus.push(view.focused());
        trail.commands.extend(clicks);
    }
    trail
}

fn connected() -> (u64, PlatformEvent) {
    (0, PlatformEvent::GamepadConnected(GamepadId(0)))
}

#[test]
fn keyboard_and_gamepad_give_the_same_commands() {
    let game = Game::new();
    let keys = taps(&[
        (1, |s| key(Key::Down, s)),
        (3, |s| key(Key::Right, s)),
        (5, |s| key(Key::Enter, s)),
    ]);
    let mut pads = taps(&[
        (1, |s| pad(GamepadButton::DPadDown, s)),
        (3, |s| pad(GamepadButton::DPadRight, s)),
        (5, |s| pad(GamepadButton::South, s)),
    ]);
    pads.insert(0, connected());
    let mut trails = Vec::new();
    for script in [keys, pads] {
        let mut run = game.run();
        let mut view = run.ui_view().unwrap().unwrap();
        trails.push(drive(&mut run, &mut view, 8, &script));
    }
    assert_eq!(trails[0], trails[1]);
    assert!(
        trails[0].focus.iter().any(Option::is_some),
        "the moves focused a button: {:?}",
        trails[0]
    );
    assert_eq!(trails[0].commands.len(), 1, "{:?}", trails[0]);
}

#[test]
fn modal_screen_traps_focus_and_back_closes_it() {
    let game = Game::new();
    std::fs::write(
        game.path().join("ui/pause.atl"),
        "//! atlas ui 1\n{ name: \"pause\", reference: [320, 180], modal: true, first_focus: \"card/quit\", elements: [\n\
         { kind: \"panel\", key: \"card\", anchor: { left: 10, top: 10 }, direction: \"row\", gap: 8, children: [\n\
           { kind: \"button\", key: \"resume\", text: \"Resume\", width: 60, height: 20, event: \"resume\" },\n\
           { kind: \"button\", key: \"quit\", text: \"Quit\", width: 60, height: 20, event: \"quit\" } ] } ] }\n",
    )
    .unwrap();
    let scene = PROJECT[2].1.replace(
        "  ],",
        "    { id: \"ent_pausescreen\", UiScreen: { document: \"ui/pause.atl\", visible: true } },\n  ],",
    );
    std::fs::write(game.path().join("scenes/main.atl"), scene).unwrap();
    let mut run = game.run();
    let mut view = run.ui_view().unwrap().unwrap();
    let pause = |path: &str| Some(("pause".to_owned(), path.to_owned()));
    // The modal screen takes focus at its first focus as soon as it shows.
    let trail = drive(&mut run, &mut view, 1, &[]);
    assert_eq!(trail.focus, [pause("card/quit")]);
    // No direction leaves it: the menu and the HUD below are out of reach.
    let script = taps(&[
        (0, |s| key(Key::Down, s)),
        (2, |s| key(Key::Right, s)),
        (4, |s| key(Key::Up, s)),
        (6, |s| key(Key::Left, s)),
        (8, |s| key(Key::Left, s)),
    ]);
    let trail = drive(&mut run, &mut view, 10, &script);
    assert!(
        trail
            .focus
            .iter()
            .all(|f| f.as_ref().is_some_and(|f| f.0 == "pause")),
        "{trail:?}"
    );
    assert_eq!(trail.focus.last().unwrap(), &pause("card/resume"));
    // Back hides the top modal screen in the tick that reads it; focus leaves it.
    let trail = drive(
        &mut run,
        &mut view,
        2,
        &taps(&[(0, |s| key(Key::Escape, s))]),
    );
    assert!(!run.ui_state().unwrap().visible("pause"));
    assert!(run.ui_state().unwrap().visible("menu"));
    assert!(
        trail
            .focus
            .last()
            .unwrap()
            .as_ref()
            .is_none_or(|f| f.0 != "pause"),
        "{trail:?}"
    );
    // A back with no modal screen shown hides nothing.
    drive(
        &mut run,
        &mut view,
        2,
        &taps(&[(0, |s| key(Key::Escape, s))]),
    );
    assert!(run.ui_state().unwrap().visible("menu"));
}

#[test]
fn focus_presses_are_recorded_and_replayed() {
    let game = Game::new();
    let script = taps(&[
        (1, |s| key(Key::Up, s)),
        (3, |s| key(Key::Right, s)),
        (5, |s| key(Key::Enter, s)),
        (7, |s| key(Key::Left, s)),
        (9, |s| key(Key::Enter, s)),
    ]);
    let mut run = game.run();
    run.record();
    let mut view = run.ui_view().unwrap().unwrap();
    let live = drive(&mut run, &mut view, 12, &script);
    assert_eq!(live.commands.len(), 2, "{live:?}");
    let recording = Recording::from_atl(&run.take_recording().unwrap().to_atl().unwrap()).unwrap();
    let mut replay = game.run();
    replay.replay(&recording).unwrap();
    let mut view = replay.ui_view().unwrap().unwrap();
    let again = drive(&mut replay, &mut view, 12, &[]);
    assert_eq!(again, live, "the same moves and presses from the recording");
    assert_eq!(replay.report().unwrap(), run.report().unwrap());
}

#[test]
fn ui_moves_are_the_project_ui_actions() {
    let names: Vec<&str> = atlas_project::UI_ACTIONS.iter().map(|(n, _)| *n).collect();
    for nav in atlas_ui_runtime::UiNav::ALL {
        assert!(names.contains(&nav.action()), "{nav:?}");
    }
    assert!(names.contains(&crate::game_ui::UI_BACK));
}

#[test]
fn the_stick_moves_focus_one_way() {
    let game = Game::new();
    let mut run = game.run();
    let stick = |value| PlatformEvent::GamepadAxis {
        id: GamepadId(0),
        axis: atlas_platform::GamepadAxis::LeftY,
        value,
    };
    let mut raw = InputState::default();
    let mut moves = Vec::new();
    let frames = [
        vec![PlatformEvent::GamepadConnected(GamepadId(0)), stick(1.0)],
        vec![],
        vec![stick(0.0)],
        vec![stick(-1.0)],
    ];
    for events in frames {
        raw.begin_frame();
        for event in &events {
            raw.apply(event);
        }
        run.feed(&raw);
        run.step().unwrap();
        moves.push(run.ui_take_nav());
    }
    // Up while the stick is up (`ui_down` reads only the push down), nothing while it is held
    // or at rest, down when it goes down.
    assert_eq!(
        moves.concat(),
        [atlas_ui_runtime::UiNav::Up, atlas_ui_runtime::UiNav::Down],
        "{moves:?}"
    );
}

#[test]
fn a_stick_flick_with_a_rebound_inside_one_tick_moves_focus_up_once() {
    let game = Game::new();
    let mut run = game.run();
    let stick = |value| PlatformEvent::GamepadAxis {
        id: GamepadId(0),
        axis: atlas_platform::GamepadAxis::LeftY,
        value,
    };
    let mut raw = InputState::default();
    // Two frames, one tick: the peak up, then the stick springs back a little past the centre
    // (L-ui-runtime-11: this moved focus down).
    for events in [
        vec![PlatformEvent::GamepadConnected(GamepadId(0)), stick(0.95)],
        vec![stick(-0.2)],
    ] {
        raw.begin_frame();
        for event in &events {
            raw.apply(event);
        }
        run.feed(&raw);
    }
    run.step().unwrap();
    assert_eq!(run.ui_take_nav(), [atlas_ui_runtime::UiNav::Up]);
}

/// A screen a script shows later draws whole in the first frame that shows it: its picture
/// (read at load with the documents and the font, never on the way) is in that frame, run after
/// run.
#[test]
fn a_screen_shows_its_picture_in_the_first_frame_that_shows_it() {
    let game = Game::new();
    let red = atlas_image::Image::new(8, 8, [255, 0, 0, 255].repeat(64)).unwrap();
    std::fs::write(game.path().join("ui/badge.png"), red.to_png().unwrap()).unwrap();
    std::fs::write(
        game.path().join("ui/badge.atl"),
        "//! atlas ui 1\n{ name: \"badge\", reference: [320, 180], elements: [ { kind: \"image\", \
         key: \"icon\", image: \"ui/badge.png\", anchor: { left: 0, top: 100 }, width: 40, height: 40 } ] }\n",
    )
    .unwrap();
    let scene = game.path().join("scenes/main.atl");
    let text = std::fs::read_to_string(&scene).unwrap().replace(
        "    { id: \"ent_hudscreen\"",
        "    { id: \"ent_badgescreen\", UiScreen: { document: \"ui/badge.atl\", visible: false } },\n    { id: \"ent_hudscreen\"",
    );
    std::fs::write(&scene, text).unwrap();
    std::fs::write(
        game.path().join("scripts/badge.as"),
        "int runs = 0;\nvoid tick() {\n    runs += 1;\n    if (runs == 3) { ui_show(\"badge\"); }\n}\n",
    )
    .unwrap();
    for _ in 0..20 {
        let mut run = game.run();
        let mut view = run.ui_view().unwrap().unwrap();
        let mut shown_at = None;
        for tick in 0..5_u64 {
            run.step().unwrap();
            frame(&mut view, &run, &[]);
            let Some(r) = view.rect("badge", &["icon"]) else {
                continue;
            };
            shown_at.get_or_insert(tick);
            let surface = view.surface();
            let x = usize::try_from(r.x + r.w / 2).unwrap();
            let y = usize::try_from(r.y + r.h / 2).unwrap();
            let at = y * surface.stride + x * 4;
            assert_eq!(
                &surface.data[at..at + 4],
                &[255, 0, 0, 255],
                "tick {tick}: the picture is drawn in the frame that shows its screen"
            );
        }
        assert_eq!(
            shown_at,
            Some(2),
            "the script shows it after its third tick"
        );
    }
}

/// Escape is the game's key (owner, 2026-12-07): a window run of a game with no interface (the
/// run of `atlas run --window` and of an exported game), driven frame by frame as the window
/// drives it, never ends on Escape, and the game's script reads it through its `ui_back` action.
#[test]
fn escape_reaches_an_exported_game_and_never_ends_its_run() {
    let game = Game::new();
    std::fs::write(
        game.path().join("scenes/main.atl"),
        "//! atlas scene 1\n{ entities: [ { id: \"ent_player1\", transform: { position: [0.0, 0.0, 0.0] } } ] }\n",
    )
    .unwrap();
    std::fs::write(
        game.path().join("scripts/menu.as"),
        "void tick(LocalTransform& transform) {\n    if (action_pressed(\"ui_back\")) {\n        transform.translation.x += 1.0;\n    }\n}\n",
    )
    .unwrap();
    let run = game.run();
    assert!(run.ui_state().is_none(), "a game with no interface");
    // The options of the window path (`project_main::windowed`) without `--frames`.
    let options = crate::LoopOptions { max_frames: None };
    let source = crate::ProjectSource::new(run).unwrap();
    let mut lp = crate::WindowLoop::new(
        source,
        crate::window_loop_tests::Recorder::default(),
        options,
    );
    let mut driver = atlas_platform::FrameDriver::new((640, 360), 1.0);
    let key = |state| PlatformEvent::Key {
        key: Key::Escape,
        state,
        repeat: false,
    };
    let frames = [
        vec![key(ButtonState::Pressed)],
        vec![key(ButtonState::Released)],
        vec![],
        vec![key(ButtonState::Pressed)],
        vec![key(ButtonState::Released)],
        vec![],
    ];
    for (i, events) in frames.into_iter().enumerate() {
        for event in events {
            driver.push(event);
        }
        let flow = driver.step(&mut lp, std::time::Duration::from_nanos(16_666_667));
        assert_eq!(
            flow,
            atlas_platform::Flow::Continue,
            "frame {i}: Escape ended the run"
        );
    }
    assert!(lp.take_failure().is_none());
    assert_eq!(
        place(lp.source_mut().run_mut()),
        [2.0, 0.0, 0.0],
        "the script read both presses of Escape"
    );
}

#[test]
fn a_screen_with_a_bad_document_refuses_the_project() {
    let game = Game::new();
    std::fs::write(
        game.path().join("ui/menu.atl"),
        "//! atlas ui 1\n{ name: \"menu\", reference: [320, 180], elements: [ { kind: \"dial\", key: \"a\" } ] }\n",
    )
    .unwrap();
    let error = run_project(game.path(), |_| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-UIR-0001");
}
