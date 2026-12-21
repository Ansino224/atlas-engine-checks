//! Input to the Game panel (studio-ux-v2 3.2, PT-4): a click in the panel gives the run the
//! keyboard and mouse, `Shift+F1` gives them back; while the game has them the Studio's shortcuts
//! are off except `Shift+F1`, `Shift+F5` (stop) and `F6` (pause); the pointer goes to the run in
//! frame pixels; the play frame shows who has the input. Over a fake launcher and a fake view.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_runtime::ViewInput;
use atlas_ui::layout::PhysRect;
use atlas_ui::{LocalKey, NodeKind, UiNode};
use atlas_ui_style::ColorRole;

use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::play::view::Frame;
use crate::play::PlayState;
use crate::project::{obj, text};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL, SCENE, SHIFT};

/// How long a test waits for the other side before it calls it hung: a guard against a hang only,
/// never a speed claim (three agents' builds stretched short guards past, 2026-12-06).
const HANG: std::time::Duration = std::time::Duration::from_mins(5);

pub(super) fn rig(name: &str) -> (Rig, FakeState) {
    let mut r = Rig::with(name, SCENE, (1280, 720), Lang::En, ThemeChoice::Dark);
    let fake = FakeState::default();
    r.s.app_mut()
        .set_launcher(Box::new(FakeLauncher(fake.clone())));
    (r, fake)
}

pub(super) fn state(r: &Rig) -> PlayState {
    r.studio().shared().play.state()
}

/// Play, the run's first line, and one frame of the size the Studio asked for.
pub(super) fn play_with_frame(r: &mut Rig, fake: &FakeState) {
    r.key(PKey::F(5), &[]);
    fake.borrow_mut()
        .pending
        .push("atlas run: started fixture scene scenes/main.atl entities 4".into());
    r.settle();
    assert_eq!(state(r), PlayState::Running);
    let (w, h) = *fake.borrow().sizes.last().expect("the Studio asks a size");
    let pixels = [200, 40, 90, 255].repeat(usize::try_from(w * h).unwrap());
    fake.borrow_mut().frames.push(Frame {
        width: w,
        height: h,
        tick: 1,
        pixels,
        pointer: false,
    });
    r.settle();
}

fn game_rect(r: &Rig) -> PhysRect {
    r.studio()
        .game_rect(r.tree())
        .expect("the Game panel shows")
}

fn click_at(r: &mut Rig, (x, y): (f64, f64)) {
    r.events(&[
        PlatformEvent::MouseMove { x, y },
        PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
        },
        PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Released,
        },
    ]);
}

/// A click in the middle of the Game panel's picture.
pub(super) fn capture(r: &mut Rig) {
    let rect = game_rect(r);
    click_at(
        r,
        (
            f64::from(rect.x + rect.w / 2),
            f64::from(rect.y + rect.h / 2),
        ),
    );
    assert!(
        r.studio().game_has_input(),
        "a click gives the game the input"
    );
}

pub(super) fn inputs(fake: &FakeState) -> Vec<ViewInput> {
    fake.borrow().inputs.clone()
}

fn key_input(key: PKey, down: bool) -> ViewInput {
    ViewInput::Key {
        key,
        state: if down {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
        repeat: false,
    }
}

#[test]
fn game_panel_forwards_keys_until_release() {
    let (mut r, fake) = rig("game-input-keys");
    play_with_frame(&mut r, &fake);
    // Before a click the keys are the Studio's.
    r.key(PKey::Char('W'), &[]);
    assert!(inputs(&fake).is_empty(), "{:?}", inputs(&fake));
    assert!(!r.studio().game_has_input());
    capture(&mut r);
    let at_capture = inputs(&fake);
    assert_eq!(at_capture.first(), Some(&ViewInput::Focus(true)));
    assert!(
        at_capture.contains(&ViewInput::Button {
            button: MouseButton::Left,
            state: ButtonState::Pressed
        }),
        "the click is the game's: {at_capture:?}"
    );
    fake.borrow_mut().inputs.clear();
    r.key(PKey::Char('W'), &[]);
    r.type_text("w");
    assert_eq!(
        inputs(&fake),
        [
            key_input(PKey::Char('W'), true),
            key_input(PKey::Char('W'), false),
            ViewInput::Text("w".into()),
        ]
    );
    // Shift+F1 gives the input back: the game is told it lost the focus (it releases what it
    // held) and the next key is the Studio's again.
    fake.borrow_mut().inputs.clear();
    r.key(PKey::F(1), &[SHIFT]);
    assert!(!r.studio().game_has_input());
    assert!(
        inputs(&fake).contains(&ViewInput::Focus(false)),
        "{:?}",
        inputs(&fake)
    );
    fake.borrow_mut().inputs.clear();
    r.key(PKey::Char('W'), &[]);
    assert!(inputs(&fake).is_empty(), "{:?}", inputs(&fake));
    assert_eq!(state(&r), PlayState::Running, "the run goes on");
}

/// Escape is the game's key (owner, 2026-12-07): while the game has the input, Escape goes to
/// the run like any other key and neither stops the run nor takes the input back.
#[test]
fn escape_reaches_the_game_in_the_view_and_never_stops_it() {
    let (mut r, fake) = rig("game-input-escape");
    play_with_frame(&mut r, &fake);
    capture(&mut r);
    fake.borrow_mut().inputs.clear();
    r.key(PKey::Escape, &[]);
    assert_eq!(
        inputs(&fake),
        [
            key_input(PKey::Escape, true),
            key_input(PKey::Escape, false)
        ]
    );
    assert!(r.studio().game_has_input(), "Escape took the input back");
    assert_eq!(state(&r), PlayState::Running, "Escape stopped the run");
}

#[test]
fn studio_shortcuts_are_off_while_the_game_has_input() {
    let (mut r, fake) = rig("game-input-shortcuts");
    play_with_frame(&mut r, &fake);
    r.s.app_mut()
        .shared_mut()
        .run(
            "scene.entity.rename",
            obj(&[("id", text("ent_gamma")), ("name", text("Gamma2"))]),
        )
        .unwrap();
    r.settle();
    capture(&mut r);
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(
        r.names(),
        ["World", "Alpha", "Beta", "Gamma2"],
        "Ctrl+Z is the game's"
    );
    assert!(inputs(&fake).contains(&key_input(PKey::Char('Z'), true)));
    // F5 alone is the game's too (it is not Stop).
    r.key(PKey::F(5), &[]);
    assert_eq!(state(&r), PlayState::Running);
    assert!(r.studio().game_has_input());
    r.key(PKey::F(1), &[SHIFT]);
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(
        r.names(),
        ["World", "Alpha", "Beta", "Gamma"],
        "after the release Ctrl+Z is the Studio's again"
    );
}

#[test]
fn stop_and_pause_keys_still_work_during_capture() {
    let (mut r, fake) = rig("game-input-stop");
    play_with_frame(&mut r, &fake);
    capture(&mut r);
    fake.borrow_mut().inputs.clear();
    r.key(PKey::F(6), &[]);
    assert_eq!(state(&r), PlayState::Paused, "F6 pauses");
    assert!(fake.borrow().sent.iter().any(|l| l == "pause"));
    assert!(
        !inputs(&fake).contains(&key_input(PKey::F(6), true)),
        "F6 is not the game's"
    );
    r.key(PKey::F(6), &[]);
    assert_eq!(state(&r), PlayState::Running, "F6 again resumes");
    assert!(r.studio().game_has_input(), "pausing keeps the capture");
    fake.borrow_mut().stops_on_close = true;
    r.key(PKey::F(5), &[SHIFT]);
    r.settle();
    assert_eq!(state(&r), PlayState::Stopped, "Shift+F5 stops");
    assert!(
        !r.studio().game_has_input(),
        "a run that ended has no input"
    );
    // The Studio has its keys back without Shift+F1.
    r.key(PKey::F(5), &[]);
    assert_eq!(state(&r), PlayState::Starting, "F5 plays again");
}

#[test]
fn pointer_position_is_in_frame_pixels() {
    let (mut r, fake) = rig("game-input-pointer");
    play_with_frame(&mut r, &fake);
    let rect = game_rect(&r);
    click_at(&mut r, (f64::from(rect.x + 10), f64::from(rect.y + 20)));
    assert!(r.studio().game_has_input());
    let first = inputs(&fake);
    assert!(
        first.contains(&ViewInput::Move { x: 10.0, y: 20.0 }),
        "{first:?}"
    );
    fake.borrow_mut().inputs.clear();
    r.events(&[
        PlatformEvent::MouseMove {
            x: f64::from(rect.x + 31),
            y: f64::from(rect.y + 4),
        },
        PlatformEvent::MouseDelta { dx: 3.0, dy: -2.0 },
        PlatformEvent::Scroll { dx: 0.0, dy: 1.0 },
    ]);
    assert_eq!(
        inputs(&fake),
        [
            ViewInput::Move { x: 31.0, y: 4.0 },
            ViewInput::Delta { dx: 3.0, dy: -2.0 },
            ViewInput::Scroll { dx: 0.0, dy: 1.0 },
        ]
    );
}

#[test]
fn a_click_outside_the_picture_or_on_a_menu_does_not_capture() {
    let (mut r, fake) = rig("game-input-outside");
    play_with_frame(&mut r, &fake);
    let rect = game_rect(&r);
    // Beside the picture, under the hierarchy's rows (its top has buttons).
    let beside = (rect.x - 20, rect.y + rect.h / 2);
    click_at(&mut r, (f64::from(beside.0), f64::from(beside.1)));
    assert!(!r.studio().game_has_input());
    // The Run menu open over the picture takes its own click.
    let title = r.s.node(&["studio", "header", "menubar", "run"]).unwrap();
    r.click_node(title, &[]);
    let menu = shown_popup(&r, "run_menu");
    let (x0, y0) = (rect.x.max(menu.x), rect.y.max(menu.y));
    let (x1, y1) = (
        (rect.x + rect.w).min(menu.x + menu.w),
        (rect.y + rect.h).min(menu.y + menu.h),
    );
    assert!(x1 > x0 && y1 > y0, "the Run menu crosses the picture");
    click_at(&mut r, (f64::from(x0 + 4), f64::from(y1 - 4)));
    assert!(!r.studio().game_has_input(), "the menu took the click");
    assert!(inputs(&fake).is_empty(), "{:?}", inputs(&fake));
}

#[test]
fn the_pointer_reaches_the_chrome_while_the_game_holds_the_input() {
    let (mut r, fake) = rig("game-input-chrome");
    play_with_frame(&mut r, &fake);
    capture(&mut r);
    let rect = game_rect(&r);
    let button = |state| PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    };
    let stop =
        r.s.node(&["studio", "header", "runbar", "stop"])
            .expect("shown");
    let (x, y) = r.centre(stop);
    let over_stop = PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    };
    let over_game = PlatformEvent::MouseMove {
        x: f64::from(rect.x + 9),
        y: f64::from(rect.y + 9),
    };
    // A drag the game was given stays the game's over the chrome, with its release.
    let drag = [
        over_game.clone(),
        button(ButtonState::Pressed),
        over_stop.clone(),
        button(ButtonState::Released),
    ];
    fake.borrow_mut().inputs.clear();
    r.events(&drag);
    assert!(r.studio().game_has_input());
    assert_eq!(state(&r), PlayState::Running);
    assert_eq!(inputs(&fake).len(), 4, "{:?}", inputs(&fake));
    // The moves over the chrome are both's (its buttons answer), its wheel is the Studio's.
    let hot = |r: &Rig| {
        let flags = r.tree().flags(stop).expect("shown");
        flags.contains(atlas_ui_style::component::StateFlags::HOVER)
    };
    r.events(&[
        over_stop.clone(),
        PlatformEvent::Scroll { dx: 0.0, dy: 1.0 },
    ]);
    assert!(hot(&r));
    assert_eq!(inputs(&fake).len(), 5, "the move only: {:?}", inputs(&fake));
    // Back over the picture nothing of the chrome stays hovered.
    r.events(std::slice::from_ref(&over_game));
    assert!(!hot(&r));
    // A drag the game holds hovers nothing of the chrome, and a second button in it is the game's.
    let right = |state| PlatformEvent::MouseButton {
        button: MouseButton::Right,
        state,
    };
    r.events(&[
        over_game.clone(),
        button(ButtonState::Pressed),
        over_stop.clone(),
        right(ButtonState::Pressed),
    ]);
    assert!(!hot(&r));
    assert!(r.studio().game_has_input());
    r.events(&[right(ButtonState::Released), button(ButtonState::Released)]);
    assert!(r.studio().game_has_input());
    // A press there with no move since: the interface last saw the pointer over the picture.
    // A press on the chrome takes the input back and lands there, even when the interface never
    // saw the pointer arrive.
    r.events(&[button(ButtonState::Pressed), button(ButtonState::Released)]);
    assert!(!r.studio().game_has_input());
    assert_eq!(state(&r), PlayState::Stopping);
    assert_eq!(inputs(&fake).last(), Some(&ViewInput::Focus(false)));
}

/// The rectangle of the shown popup `name`.
fn shown_popup(r: &Rig, name: &str) -> PhysRect {
    let tree = r.tree();
    let mut stack: Vec<UiNode> = tree.root().into_iter().collect();
    while let Some(n) = stack.pop() {
        if tree.kind(n) == Some(NodeKind::Popup)
            && tree.local_key(n) == Some(LocalKey::named(name))
            && tree.is_visible(n) == Some(true)
        {
            return tree.physical_rect(n).unwrap();
        }
        stack.extend(tree.children(n));
    }
    panic!("no shown popup {name}")
}

#[test]
fn the_play_frame_shows_who_has_the_input() {
    let (mut r, fake) = rig("game-input-frame");
    play_with_frame(&mut r, &fake);
    let colour = |r: &Rig, role: ColorRole| {
        let c = r.studio().theme().theme().color(role);
        [c.r, c.g, c.b, 255]
    };
    let frame = |r: &Rig| r.studio().play_frame().expect("a run is live").color;
    assert_eq!(frame(&r), colour(&r, ColorRole::PlayFrame));
    capture(&mut r);
    assert_eq!(frame(&r), colour(&r, ColorRole::FocusRing));
    r.key(PKey::F(1), &[SHIFT]);
    assert_eq!(frame(&r), colour(&r, ColorRole::PlayFrame));
}

#[test]
fn loopback_view_sends_input_without_waiting_for_a_frame() {
    use crate::play::view::{FrameSource, LoopbackView};
    use atlas_runtime::{FrameChannel, TcpFrameChannel, ViewMessage, ViewTarget};
    use std::time::Instant;
    let (mut view, address) = LoopbackView::open().unwrap();
    let target = ViewTarget::parse(&address.addr, &address.token).unwrap();
    let mut channel = TcpFrameChannel::connect(&target).unwrap();
    let press = key_input(PKey::Char('W'), true);
    view.input(press.clone());
    // The run draws nothing: the input still arrives.
    let deadline = Instant::now() + HANG;
    let got = loop {
        if let Some(message) = channel.poll() {
            break message;
        }
        assert!(Instant::now() < deadline, "the input never arrived");
        std::thread::yield_now();
    };
    assert_eq!(got, ViewMessage::Input(press));
}

/// One real run of the `atlas` binary in the Game mode: its first frame reaches the Game view
/// and it keeps running while it reads input lines. Run by hand after `cargo studio`:
/// `cargo test -p atlas-studio --lib -- --ignored a_real_game_run`.
#[test]
#[ignore = "needs the atlas binary built in the same target folder and a graphics adapter"]
fn a_real_game_run_sends_frames_and_reads_input() {
    use crate::play::{Play, PlayEvent, PlayMode, GRACE};
    use std::time::{Duration, Instant};
    let exe = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("atlas{}", std::env::consts::EXE_SUFFIX));
    let dir = std::env::temp_dir().join(format!("atlas-studio-real-game-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    atlas_project::create_project(&dir).unwrap();
    let mut play = Play::new(GRACE);
    play.set_launcher(Box::new(crate::play::ProcessLauncher::new(exe)));
    play.set_mode(PlayMode::Game);
    let mut prepare = || Ok(dir.clone().into());
    play.request(PlayEvent::Play, &mut prepare);
    let step = Duration::from_millis(16);
    let deadline = Instant::now() + HANG;
    let mut lines = Vec::new();
    let mut frames = 0;
    while frames < 3 {
        for o in play.tick(step) {
            lines.push(format!("{o:?}"));
        }
        let before = play.game().generation();
        play.pump_view(step);
        if play.game().generation() != before {
            frames += 1;
            play.game_mut()
                .input(key_input(PKey::Char('W'), frames == 1));
            play.game_mut().input(ViewInput::Move { x: 5.0, y: 5.0 });
        }
        assert!(
            Instant::now() < deadline,
            "no frame arrived; state {:?}, lines {lines:?}",
            play.state()
        );
        std::thread::yield_now();
    }
    let frame = play.game().frame().unwrap();
    let (w, h, tick) = (frame.width, frame.height, frame.tick);
    assert_eq!((w, h), (1280, 720));
    assert_eq!(frame.pixels.len(), 1280 * 720 * 4);
    let lit = frame
        .pixels
        .chunks_exact(4)
        .filter(|p| p[..3] != [0, 0, 0])
        .count();
    assert!(lit > 0, "the frame has a picture");
    assert_eq!(play.state(), PlayState::Running, "{lines:?}");
    play.request(PlayEvent::Stop, &mut prepare);
    let deadline = Instant::now() + HANG;
    while play.state() != PlayState::Stopped {
        let _ = play.tick(step);
        assert!(Instant::now() < deadline, "the run did not stop");
        std::thread::yield_now();
    }
    let _ = std::fs::remove_dir_all(&dir);
    // api-style: allow(print) a run by hand prints what it saw
    eprintln!("real Game run: {frames} frames, last {w}x{h} tick {tick}, {lit} lit pixels");
}

#[test]
fn a_run_that_holds_the_pointer_has_it_held_only_while_the_game_has_the_input() {
    let (mut r, fake) = rig("game-input-hold");
    play_with_frame(&mut r, &fake);
    let held = |r: &mut Rig, fake: &FakeState, pointer: bool| {
        let (w, h) = *fake.borrow().sizes.last().expect("a size");
        let pixels = [10, 20, 30, 255].repeat(usize::try_from(w * h).unwrap());
        fake.borrow_mut().frames.push(Frame {
            width: w,
            height: h,
            tick: 2,
            pixels,
            pointer,
        });
        r.settle();
    };
    held(&mut r, &fake, true);
    assert!(!r.studio().wants_pointer(), "the Studio has the input");
    capture(&mut r);
    held(&mut r, &fake, true);
    assert!(
        r.studio().wants_pointer(),
        "the run asks and the game has the input"
    );
    held(&mut r, &fake, false);
    assert!(!r.studio().wants_pointer(), "the run let go");
    held(&mut r, &fake, true);
    assert!(r.studio().wants_pointer());
    r.key(PKey::F(1), &[SHIFT]);
    assert!(!r.studio().game_has_input());
    assert!(
        !r.studio().wants_pointer(),
        "Shift+F1 gives the pointer back"
    );
}
