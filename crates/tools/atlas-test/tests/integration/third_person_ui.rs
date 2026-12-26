//! The sample `samples/third-person`, milestone M8 (`sound_and_ui`): its scenario passes at one
//! and at four threads; the mix and the clips it picks are the same at both counts and in the
//! replay of a recorded run; the options' Quieter button turns the sample's sounds down; the
//! pause menu is walked by focus with the keyboard and with the gamepad to the same commands, and
//! answers the mouse; the HUD, the pause menu and the options match their pictures
//! (`tests/images/ui_*.png`, drawn by the software painter of the game interface;
//! `ATLAS_UI_UPDATE_GOLDEN=1` writes them into the sample). Milestone M9 (`save_load`): the pause
//! menu's Load gives back the state its Save kept, in the same run and in a new one. Each test
//! works on a copy of the sample.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own setup must give"
)]

use atlas_image::Image;
use atlas_platform::{
    ButtonState, GamepadButton, GamepadId, InputState, Key, MouseButton, PlatformEvent,
};
use atlas_replay::Recording;
use atlas_runtime::project::{run_project, ProjectRun};
use atlas_runtime::{SoundBook, SoundCommands, SoundHandle};
use atlas_test::{Scenario, StepKind};
use atlas_ui_runtime::GameUiView;

use crate::common::Scratch;
use crate::third_person::{passes_at_one_and_four_threads, sample, sample_copy};

/// The window the screens are drawn at: their reference size.
const SIZE: (u32, u32) = (640, 360);

/// The scenario of the milestone.
const SCENARIO: &str = "tests/sound_and_ui.scenario.atl";

/// Writes the pictures into the sample instead of comparing with them.
const UPDATE_VAR: &str = "ATLAS_UI_UPDATE_GOLDEN";

#[test]
fn third_person_sound_and_ui_passes_at_one_and_four_threads() {
    passes_at_one_and_four_threads(&sample_copy("third-person-sound-ui"), "sound_and_ui");
}

/// Load in the pause menu before any Save: the run goes on with a clean log, the menu stays
/// with its note, and Load after Save loads (owner report 2026-12-05).
#[test]
fn third_person_load_before_save_keeps_the_run_and_the_menu() {
    passes_at_one_and_four_threads(&sample_copy("third-person-pause-load"), "pause_load");
}

/// What a run plays: the tick and the clip (0 the step, 1 the impact) of each play.
type Plays = Vec<(u64, u32)>;

/// The plays the tick just run started, after `last`, the handle of the last one seen.
fn new_plays(run: &ProjectRun, tick: u64, last: &mut SoundHandle, plays: &mut Plays) {
    let resources = &run.host().sim().resources;
    let now = resources.get::<SoundCommands>().unwrap().last();
    let book = resources.get::<SoundBook>().unwrap();
    for handle in last.0 + 1..=now.0 {
        plays.push((tick, book.clip(SoundHandle(handle)).unwrap()));
    }
    *last = now;
}

/// The plays and the mix (heard off line, stereo at 48 kHz) of the scenario `text` replayed at
/// `threads` simulation threads.
fn heard(scratch: &Scratch, text: &str, threads: usize) -> (Plays, Vec<f32>) {
    let scenario = Scenario::from_atl("sound_and_ui", text).unwrap();
    let mut run = run_project(scratch.path(), |p| {
        p.threads(threads);
    })
    .unwrap();
    run.replay(&scenario.recording().unwrap()).unwrap();
    run.hear_offline().unwrap();
    let (mut plays, mut last) = (Vec::new(), SoundHandle(0));
    for tick in 0..scenario.total_ticks() {
        run.step().unwrap();
        new_plays(&run, tick, &mut last, &mut plays);
    }
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "{lines:?}");
    (plays, run.heard().unwrap().to_vec())
}

/// The ticks `scenario` runs before its step `id`.
fn ticks_before(scenario: &Scenario, id: &str) -> u64 {
    let step = scenario
        .steps
        .iter()
        .position(|s| s.id.as_deref() == Some(id))
        .unwrap();
    scenario.steps[..step]
        .iter()
        .map(|s| match s.kind {
            StepKind::Wait { ticks } => ticks,
            _ => 0,
        })
        .sum()
}

/// The samples as bits, so two mixes compare exactly.
fn bits(mix: &[f32]) -> Vec<u32> {
    mix.iter().map(|s| s.to_bits()).collect()
}

/// The largest magnitude of `mix`.
fn peak(mix: &[f32]) -> f32 {
    mix.iter().fold(0.0, |m, s| m.max(s.abs()))
}

/// The tick and the clip of each play of the scenario `sound_and_ui`: a stride every 24 ticks of
/// the walk to the finish zone, two of them the heavier clip the asset draws one time in four.
const PLAYS: [(u64, u32); 10] = [
    (66, 0),
    (90, 0),
    (114, 0),
    (138, 1),
    (162, 0),
    (186, 0),
    (210, 0),
    (234, 0),
    (258, 0),
    (282, 1),
];

#[test]
fn sound_and_ui_mix_is_the_same_at_one_and_four_threads() {
    let scratch = sample_copy("third-person-sound-ui-mix");
    let text = scratch.read(SCENARIO);
    let (plays, mix) = heard(&scratch, &text, 1);
    assert_eq!(plays, PLAYS);
    assert!(peak(&mix) > 0.01, "the steps are heard: {}", peak(&mix));
    let (four, mix_four) = heard(&scratch, &text, 4);
    assert_eq!(four, plays);
    assert!(
        bits(&mix_four) == bits(&mix),
        "the mix differs at four threads"
    );
}

#[test]
fn the_options_turn_the_sound_down() {
    let scratch = sample_copy("third-person-sound-ui-volume");
    let text = scratch.read(SCENARIO);
    let press = "action: \"ui:quieter\", value: 1.0";
    assert_eq!(text.matches(press).count(), 2);
    let (quiet_plays, quiet) = heard(&scratch, &text, 1);
    let loud_text = text.replace(press, "action: \"ui:quieter\", value: 0.0");
    let (loud_plays, loud) = heard(&scratch, &loud_text, 1);
    // The same sounds at the same ticks, only quieter from the presses on: two presses take
    // the volume from 1 to 0.5.
    assert_eq!(quiet_plays, loud_plays);
    assert_eq!(quiet.len(), loud.len());
    let from = quiet
        .iter()
        .zip(&loud)
        .position(|(q, l)| q.to_bits() != l.to_bits())
        .unwrap();
    let scenario = Scenario::from_atl("sound_and_ui", &text).unwrap();
    let ticks_before = ticks_before(&scenario, "quieter");
    // 48 000 frames a second of two samples, 60 ticks a second.
    let frames_before = usize::try_from(ticks_before * 1600).unwrap();
    assert!(from >= frames_before, "{from} before {frames_before}");
    let ratio = peak(&quiet[from..]) / peak(&loud[from..]);
    assert!((ratio - 0.5).abs() < 0.001, "{ratio}");
}

#[test]
fn louder_at_full_volume_changes_nothing() {
    let scratch = sample_copy("third-person-sound-ui-louder");
    let text = scratch.read(SCENARIO);
    let press = "action: \"ui:quieter\", value: 1.0";
    let (_, louder) = heard(
        &scratch,
        &text.replace(press, "action: \"ui:louder\", value: 1.0"),
        1,
    );
    let (_, untouched) = heard(
        &scratch,
        &text.replace(press, "action: \"ui:quieter\", value: 0.0"),
        1,
    );
    assert!(
        bits(&louder) == bits(&untouched),
        "the volume went over full"
    );
}

/// A key as an event of a state.
fn key(key: Key, state: ButtonState) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state,
        repeat: false,
    }
}

/// A button of the first gamepad as an event of a state.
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

/// What a walk through the menus did, tick by tick: the focused element after the tick's frame
/// and the commands its frames raised.
#[derive(Debug, Default, PartialEq)]
struct Trail {
    focus: Vec<Option<(String, String)>>,
    commands: Vec<String>,
}

/// One frame of `view` over the run's interface; the commands its clicks raised.
fn frame(view: &mut GameUiView, run: &ProjectRun, events: &[PlatformEvent]) -> Vec<String> {
    let out = view.frame(&run.ui_state().unwrap(), SIZE, events);
    assert_eq!(out.error, None);
    out.clicks
}

/// Runs `ticks` ticks with `script`'s raw events as a window does: the tick's input, the tick,
/// its interface moves to the view, a frame, and the frame's commands to the next tick.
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

/// Whether the screen `name` shows.
fn shows(run: &ProjectRun, name: &str) -> bool {
    run.ui_state().unwrap().visible(name)
}

/// The ticks of the walk: pause, down three times to Options, accept, accept Quieter, back,
/// up three times to Resume, accept.
const WALK: [u64; 11] = [2, 4, 6, 8, 10, 13, 16, 19, 21, 23, 25];

/// How long the walk runs.
const WALK_TICKS: u64 = 30;

/// The commands of the walk.
const WALK_COMMANDS: [&str; 3] = ["ui:options", "ui:quieter", "ui:resume"];

#[test]
fn the_pause_menu_is_walked_by_keyboard_and_gamepad_to_the_same_commands() {
    let scratch = sample_copy("third-person-focus");
    let keys: [Press; 11] = [
        |s| key(Key::Char('P'), s),
        |s| key(Key::Down, s),
        |s| key(Key::Down, s),
        |s| key(Key::Down, s),
        |s| key(Key::Enter, s),
        |s| key(Key::Enter, s),
        |s| key(Key::Escape, s),
        |s| key(Key::Up, s),
        |s| key(Key::Up, s),
        |s| key(Key::Up, s),
        |s| key(Key::Enter, s),
    ];
    let pads: [Press; 11] = [
        |s| pad(GamepadButton::Start, s),
        |s| pad(GamepadButton::DPadDown, s),
        |s| pad(GamepadButton::DPadDown, s),
        |s| pad(GamepadButton::DPadDown, s),
        |s| pad(GamepadButton::South, s),
        |s| pad(GamepadButton::South, s),
        |s| pad(GamepadButton::East, s),
        |s| pad(GamepadButton::DPadUp, s),
        |s| pad(GamepadButton::DPadUp, s),
        |s| pad(GamepadButton::DPadUp, s),
        |s| pad(GamepadButton::South, s),
    ];
    let mut trails = Vec::new();
    for (presses, gamepad) in [(keys, false), (pads, true)] {
        let mut script = taps(&WALK.into_iter().zip(presses).collect::<Vec<_>>());
        if gamepad {
            script.insert(0, (0, PlatformEvent::GamepadConnected(GamepadId(0))));
        }
        let mut run = run_project(scratch.path(), |_| {}).unwrap();
        let mut view = run.ui_view().unwrap().unwrap();
        let trail = drive(&mut run, &mut view, WALK_TICKS, &script);
        assert!(!shows(&run, "pause") && !shows(&run, "options"));
        assert!(shows(&run, "hud"));
        trails.push(trail);
    }
    assert_eq!(trails[0], trails[1]);
    assert_eq!(trails[0].commands, WALK_COMMANDS);
    let at = |tick: u64| {
        trails[0].focus[usize::try_from(tick).unwrap()]
            .clone()
            .map(|(screen, path)| format!("{screen}/{path}"))
    };
    let focus: Vec<Option<String>> = [1, 3, 5, 7, 9, 12, 15, 18, 24, 27]
        .into_iter()
        .map(at)
        .collect();
    let expected = [
        None,
        Some("pause/menu/resume"),
        Some("pause/menu/save"),
        Some("pause/menu/load"),
        Some("pause/menu/options"),
        Some("options/menu/quieter"),
        Some("options/menu/quieter"),
        Some("pause/menu/options"),
        Some("pause/menu/resume"),
        None,
    ];
    assert_eq!(focus, expected.map(|f| f.map(str::to_owned)));
}

#[test]
fn a_menu_walk_replays_to_the_same_world_and_mix() {
    let scratch = sample_copy("third-person-focus-replay");
    let presses: [Press; 11] = [
        |s| key(Key::Char('P'), s),
        |s| key(Key::Down, s),
        |s| key(Key::Down, s),
        |s| key(Key::Down, s),
        |s| key(Key::Enter, s),
        |s| key(Key::Enter, s),
        |s| key(Key::Escape, s),
        |s| key(Key::Up, s),
        |s| key(Key::Up, s),
        |s| key(Key::Up, s),
        |s| key(Key::Enter, s),
    ];
    let mut script = taps(&WALK.into_iter().zip(presses).collect::<Vec<_>>());
    // Then forward, off the platform, for two seconds: steps at half the volume.
    script.push((WALK_TICKS, key(Key::Char('W'), ButtonState::Pressed)));
    script.push((WALK_TICKS + 120, key(Key::Char('W'), ButtonState::Released)));
    let ticks = WALK_TICKS + 150;
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    run.record();
    run.hear_offline().unwrap();
    let mut view = run.ui_view().unwrap().unwrap();
    let trail = drive(&mut run, &mut view, ticks, &script);
    assert_eq!(trail.commands, WALK_COMMANDS);
    let recording = Recording::from_atl(&run.take_recording().unwrap().to_atl().unwrap()).unwrap();
    let mut replay = run_project(scratch.path(), |_| {}).unwrap();
    replay.replay(&recording).unwrap();
    replay.hear_offline().unwrap();
    for _ in 0..ticks {
        replay.step().unwrap();
    }
    assert_eq!(replay.report().unwrap(), run.report().unwrap());
    let (live, again) = (run.heard().unwrap(), replay.heard().unwrap());
    assert!(peak(live) > 0.01, "the steps are heard: {}", peak(live));
    assert!(bits(live) == bits(again), "the replay mixes another sound");
    // The mixer's state: frames, peak, voices and every counter.
    assert_eq!(replay.audio_stats(), run.audio_stats());
}

/// A press and release of the left button at the centre of the element `path` of `screen`.
fn click(view: &GameUiView, screen: &str, path: &[&str]) -> Vec<PlatformEvent> {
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
fn pause_again_closes_the_menu_and_not_the_options() {
    let scratch = sample_copy("third-person-pause-again");
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    let mut view = run.ui_view().unwrap().unwrap();
    let pause: Press = |s| key(Key::Char('P'), s);
    drive(&mut run, &mut view, 4, &taps(&[(0, pause), (2, pause)]));
    assert!(!shows(&run, "pause"), "a second pause closes the menu");
    drive(&mut run, &mut view, 2, &taps(&[(0, pause)]));
    run.ui_press(&["ui:options".to_owned()]);
    drive(&mut run, &mut view, 4, &taps(&[(1, pause)]));
    assert!(shows(&run, "pause") && shows(&run, "options"));
}

#[test]
fn the_menus_answer_the_mouse() {
    let scratch = sample_copy("third-person-mouse");
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    let mut view = run.ui_view().unwrap().unwrap();
    drive(
        &mut run,
        &mut view,
        4,
        &taps(&[(1, |s| key(Key::Char('P'), s))]),
    );
    assert!(shows(&run, "pause"));
    for (screen, path, command, then) in [
        (
            "pause",
            ["menu", "options"],
            "ui:options",
            ("options", true),
        ),
        ("options", ["menu", "back"], "ui:back", ("options", false)),
        ("pause", ["menu", "resume"], "ui:resume", ("pause", false)),
    ] {
        // A frame of the tick's state lays out the screen the click aims at.
        frame(&mut view, &run, &[]);
        let events = click(&view, screen, &path);
        let clicks = frame(&mut view, &run, &events);
        assert_eq!(clicks, [command]);
        run.ui_press(&clicks);
        run.step().unwrap();
        assert_eq!(shows(&run, then.0), then.1, "{command}");
    }
}

/// Compares what `view` drew with the picture `tests/images/<name>.png` of the sample, pixel
/// for pixel, or writes it into the sample with `ATLAS_UI_UPDATE_GOLDEN=1`.
fn matches_picture(scratch: &Scratch, name: &str, view: &GameUiView) {
    let surface = view.surface();
    assert_eq!(surface.stride, surface.width as usize * 4);
    let drawn = Image::new(surface.width, surface.height, surface.data.clone()).unwrap();
    let file = format!("tests/images/{name}.png");
    if std::env::var_os(UPDATE_VAR).is_some() {
        let png = atlas_ui::paint::png::encode_rgba(surface.width, surface.height, &surface.data);
        std::fs::write(sample().join(&file), png).unwrap();
        return;
    }
    let bytes = std::fs::read(scratch.path().join(&file));
    assert!(bytes.is_ok(), "no picture {file}: set {UPDATE_VAR}=1");
    let expected = Image::from_png(&bytes.unwrap()).unwrap();
    assert_eq!(
        (expected.width(), expected.height()),
        (drawn.width(), drawn.height()),
        "{name}"
    );
    let differ = expected
        .rgba()
        .chunks(4)
        .zip(drawn.rgba().chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(differ, 0, "{name}: {differ} pixels differ");
}

#[test]
fn hud_pause_menu_and_options_match_their_pictures() {
    let scratch = sample_copy("third-person-ui-pictures");
    let mut run = run_project(scratch.path(), |_| {}).unwrap();
    let mut view = run.ui_view().unwrap().unwrap();
    drive(&mut run, &mut view, 2, &[]);
    assert!(shows(&run, "hud") && !shows(&run, "pause"));
    matches_picture(&scratch, "ui_hud", &view);
    drive(
        &mut run,
        &mut view,
        3,
        &taps(&[(0, |s| key(Key::Char('P'), s))]),
    );
    assert!(shows(&run, "pause"));
    matches_picture(&scratch, "ui_pause", &view);
    run.ui_press(&["ui:options".to_owned()]);
    drive(&mut run, &mut view, 2, &[]);
    assert!(shows(&run, "options"));
    matches_picture(&scratch, "ui_options", &view);
}

/// The scenario of the saves (M9).
const SAVE_LOAD: &str = "tests/save_load.scenario.atl";

/// What a run is after a tick: its state hash (the world and every other section of a save), its
/// world hash, the tick of the game, and the place of every entity by scene id.
#[derive(Debug, PartialEq)]
struct Moment {
    state: u64,
    world: u64,
    tick: u64,
    places: Vec<(String, [f64; 3])>,
}

impl Moment {
    fn of(run: &mut ProjectRun) -> Self {
        Self {
            state: run.state_hash().unwrap(),
            world: run.world_hash().unwrap(),
            tick: run.host().sim().world.tick(),
            places: run.places().unwrap(),
        }
    }

    /// The place of the entity `id`.
    fn place(&self, id: &str) -> [f64; 3] {
        self.places.iter().find(|(name, _)| name == id).unwrap().1
    }

    /// Whether the entity `id` is in `other` where it is here, bit for bit.
    fn same_place(&self, other: &Self, id: &str) -> bool {
        self.place(id).map(f64::to_bits) == other.place(id).map(f64::to_bits)
    }
}

/// Runs `ticks` ticks.
fn steps(run: &mut ProjectRun, ticks: u64) {
    for _ in 0..ticks {
        run.step().unwrap();
    }
}

#[test]
fn third_person_save_load_replays_at_1_and_4_threads() {
    passes_at_one_and_four_threads(&sample_copy("third-person-save-load"), "save_load");
}

/// Save in the middle of the course, more ticks, Load: right after the load the run is the one
/// the save kept, in every part a save holds.
#[test]
fn third_person_load_restores_the_hash_of_the_save() {
    let scratch = sample_copy("third-person-save-hash");
    let scenario = Scenario::from_atl("save_load", &scratch.read(SAVE_LOAD)).unwrap();
    let (save, load) = (
        ticks_before(&scenario, "save"),
        ticks_before(&scenario, "load"),
    );
    for threads in [1, 4] {
        let mut run = run_project(scratch.path(), |p| {
            p.threads(threads);
        })
        .unwrap();
        run.replay(&scenario.recording().unwrap()).unwrap();
        let start = Moment::of(&mut run);
        steps(&mut run, save - 30);
        let earlier = Moment::of(&mut run);
        // The tick that hears the button saves at its end.
        steps(&mut run, 31);
        let saved = Moment::of(&mut run);
        let (rider, platform) = (saved.place("ent_player1"), saved.place("ent_platform1"));
        assert!(
            (rider[0] - platform[0]).abs() < 1.0 && (rider[2] - platform[2]).abs() < 1.0,
            "on the platform: {rider:?} {platform:?}"
        );
        assert!((rider[1] - 1.12).abs() < 0.05, "stands on it: {rider:?}");
        let crate1 = saved.place("ent_crate1");
        assert!(
            crate1[2] < start.place("ent_crate1")[2] - 1.0,
            "pushed: {crate1:?}"
        );
        assert!(saved.same_place(&earlier, "ent_crate1"), "at rest");
        assert!(!saved.same_place(&earlier, "ent_platform1"), "on its way");

        steps(&mut run, load - save - 1);
        let later = Moment::of(&mut run);
        assert_eq!(later.tick, saved.tick + load - save - 1);
        assert_ne!(later.world, saved.world);
        for id in ["ent_player1", "ent_platform1"] {
            assert!(!later.same_place(&saved, id), "{id} went on");
        }
        steps(&mut run, 1);
        assert_eq!(Moment::of(&mut run), saved, "{threads} threads");
        assert!(!shows(&run, "pause"), "the menu closed");
        assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
    }
}

/// Runs four ticks: `pause` is pressed at the first, and the command `command` of the menu it
/// opens at the last.
fn pause_and(run: &mut ProjectRun, view: &mut GameUiView, command: &str) {
    drive(run, view, 3, &taps(&[(0, |s| key(Key::Char('P'), s))]));
    assert!(shows(run, "pause"));
    run.ui_press(&[command.to_owned()]);
    drive(run, view, 1, &[]);
    assert!(!shows(run, "pause"), "{command} closes the menu");
}

/// Save, quit, start the game again and Load from its pause menu: the new run is the one that
/// was saved.
#[test]
fn third_person_save_loads_in_a_new_run() {
    let scratch = sample_copy("third-person-save-new-run");
    let open = || {
        let run = run_project(scratch.path(), |_| {}).unwrap();
        let view = run.ui_view().unwrap().unwrap();
        (run, view)
    };
    let (mut run, mut view) = open();
    let walk = [(5, key(Key::Char('D'), ButtonState::Pressed))];
    drive(&mut run, &mut view, 40, &walk);
    pause_and(&mut run, &mut view, "ui:save");
    let saved = Moment::of(&mut run);
    drop(run);

    let (mut run, mut view) = open();
    pause_and(&mut run, &mut view, "ui:load");
    assert_eq!(Moment::of(&mut run), saved);
    assert_eq!(run.diagnostic_lines().unwrap(), Vec::<String>::new());
}
