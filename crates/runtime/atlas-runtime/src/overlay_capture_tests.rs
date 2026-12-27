//! The open console keeps the keys (CN-6a, console-commands section 7.4 "Capture"): while the
//! debug overlay is shown, the run and its game interface get an idle input, so no action, no
//! interface move or click and no script read sees what is typed; keys held at open are
//! released for the game, a key held through close stays away from it until pressed again, and
//! the text of the opening frame never lands in the line. The run is the interface fixture of
//! `tests/ui_project`, driven frame by frame as the window drives it.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(clippy::float_cmp, reason = "the places are whole metres")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use atlas_input::Binding;
use atlas_platform::{ButtonState, InputState, Key, MouseButton, PlatformEvent};
use atlas_ui::layout::PhysRect;

use crate::game_ui_share::{UiPaint, UiSide};
use crate::project::run_project;
use crate::{ProjectSource, ViewSource as _};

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

/// A modal screen over the menu: focus starts on `quit`; Left moves it to `resume`; the back
/// action (Escape) hides it.
const PAUSE: &str = "//! atlas ui 1\n{ name: \"pause\", reference: [320, 180], modal: true, \
     first_focus: \"card/quit\", elements: [\n\
     { kind: \"panel\", key: \"card\", anchor: { left: 10, top: 10 }, direction: \"row\", gap: 8, \
     children: [\n\
     { kind: \"button\", key: \"resume\", text: \"Resume\", width: 60, height: 20, event: \"resume\" },\n\
     { kind: \"button\", key: \"quit\", text: \"Quit\", width: 60, height: 20, event: \"quit\" } ] } ] }\n";

/// A frame a hair over 1/60 s: exactly one tick each.
const DT: Duration = Duration::from_nanos(16_666_667);

/// A copy of the fixture project (with the pause screen when asked), removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(pause: bool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-console-keys-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in PROJECT {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        if pause {
            std::fs::write(dir.join("ui/pause.atl"), PAUSE).unwrap();
            let scene = PROJECT[2].1.replace(
                "  ],",
                "    { id: \"ent_pausescreen\", UiScreen: { document: \"ui/pause.atl\", visible: true } },\n  ],",
            );
            std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        }
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A run with its interface, driven as the window drives it: the interface side around the
/// source's frame, then the picture side.
struct Window {
    _folder: Folder,
    source: ProjectSource,
    side: UiSide,
    paint: UiPaint,
    raw: InputState,
}

impl Window {
    fn new(pause: bool) -> Self {
        let folder = Folder::new(pause);
        let run = run_project(&folder.0, |_| {}).unwrap();
        let view = run.ui_view().unwrap().unwrap();
        let (side, paint) = crate::game_ui_share::split(Some(view));
        let mut window = Self {
            _folder: folder,
            source: ProjectSource::new(run).unwrap(),
            side,
            paint,
            raw: InputState::default(),
        };
        window.frame(&[]);
        window
    }

    /// One frame with `events`.
    fn frame(&mut self, events: &[PlatformEvent]) {
        self.raw.begin_frame();
        for event in events {
            self.raw.apply(event);
        }
        let raw = &self.raw;
        let view = self
            .side
            .around(&mut self.source, raw, |s| s.next_view(DT, raw))
            .unwrap()
            .unwrap();
        assert_eq!(view.ticks, 1);
        self.paint.paint((640, 360)).unwrap();
    }

    /// `n` frames with no new event.
    fn idle(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(&[]);
        }
    }

    fn shown(&self) -> bool {
        self.source.overlay().shown()
    }

    /// The overlay's command line as drawn.
    fn line(&self) -> String {
        self.source.overlay().rows().last().unwrap().text.clone()
    }

    /// F3 pressed and released over two frames: the console opens or closes.
    fn toggle(&mut self) {
        let before = self.shown();
        self.frame(&[press(Key::F(3))]);
        assert_ne!(self.shown(), before);
        self.frame(&[release(Key::F(3))]);
    }

    /// `key` pressed in one frame and released in the next.
    fn tap(&mut self, key: Key) {
        self.frame(&[press(key)]);
        self.frame(&[release(key)]);
    }

    /// The place of the moved entity, `ent_player1`.
    fn place(&mut self) -> [f64; 3] {
        self.source
            .run_mut()
            .places()
            .unwrap()
            .into_iter()
            .find(|(name, _)| name == "ent_player1")
            .unwrap()
            .1
    }

    /// Whether the game's input holds `action`.
    fn holds(&mut self, action: &str) -> bool {
        let input = self.source.run_mut().input_mut().unwrap();
        let id = input.id(action).unwrap();
        input.down(id)
    }

    fn visible(&self, screen: &str) -> bool {
        self.source.run().ui_state().unwrap().visible(screen)
    }

    fn focused(&self) -> Option<(String, String)> {
        self.paint.view().unwrap().focused()
    }

    fn rect(&self, screen: &str, path: &[&str]) -> PhysRect {
        self.paint.view().unwrap().rect(screen, path).unwrap()
    }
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

fn button(state: ButtonState) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    }
}

/// The pointer moved to the centre of `r`.
fn over(r: PhysRect) -> PlatformEvent {
    PlatformEvent::MouseMove {
        x: f64::from(r.x) + f64::from(r.w) / 2.0,
        y: f64::from(r.y) + f64::from(r.h) / 2.0,
    }
}

#[test]
fn open_console_hides_keys_from_actions() {
    let mut w = Window::new(false);
    w.toggle();
    assert!(w.shown());
    // Space is `jump`; the script moves the entity along x on each press of it.
    w.frame(&[press(Key::Space), PlatformEvent::Text(" ".into())]);
    assert!(!w.holds("jump"), "the action map saw the typed key");
    w.frame(&[release(Key::Space)]);
    w.idle(2);
    assert_eq!(w.place(), [0.0, 0.0, 0.0], "the script read the typed key");
    assert_eq!(w.line(), ">  _", "the key went to the line");
    // Closed, the same key reaches the game.
    w.toggle();
    w.tap(Key::Space);
    w.idle(1);
    assert_eq!(w.place(), [1.0, 0.0, 0.0]);
}

#[test]
fn open_console_hides_keys_from_the_game_interface() {
    let mut w = Window::new(true);
    w.idle(1);
    let pause = |path: &str| Some(("pause".to_owned(), path.to_owned()));
    assert_eq!(w.focused(), pause("card/quit"));
    w.toggle();
    w.tap(Key::Left);
    w.idle(2);
    assert_eq!(
        w.focused(),
        pause("card/quit"),
        "focus moved under the console"
    );
    w.toggle();
    w.tap(Key::Left);
    w.idle(2);
    assert_eq!(w.focused(), pause("card/resume"));
}

#[test]
fn open_console_hides_clicks_from_the_game() {
    let mut w = Window::new(false);
    let start = w.rect("menu", &["card", "start"]);
    w.toggle();
    w.frame(&[over(start), button(ButtonState::Pressed)]);
    w.frame(&[button(ButtonState::Released)]);
    w.idle(2);
    assert!(w.visible("menu"), "the click reached the menu");
    assert_eq!(w.place(), [0.0, 0.0, 0.0]);
    // Closed, a click on the button reaches it.
    w.toggle();
    w.frame(&[over(start), button(ButtonState::Pressed)]);
    w.frame(&[button(ButtonState::Released)]);
    w.idle(2);
    assert!(!w.visible("menu"));
    assert_eq!(w.place(), [0.0, 1.0, 0.0]);
}

#[test]
fn the_toggle_key_is_not_typed_into_the_line() {
    let mut w = Window::new(false);
    // The key left of 1 (a physical key) types a character on most layouts.
    let backquote = Key::named("Backquote");
    w.source.overlay_mut().rebind(vec![Binding::Key(backquote)]);
    w.frame(&[press(backquote), PlatformEvent::Text("`".into())]);
    assert!(w.shown());
    assert_eq!(w.line(), "> _", "the toggle's text landed in the line");
    w.frame(&[release(backquote), PlatformEvent::Text("m".into())]);
    assert_eq!(w.line(), "> m_");
}

#[test]
fn the_toggle_press_never_reaches_the_game() {
    let mut w = Window::new(false);
    // Two toggles, one of them a game key (Space is `jump`): the press that opens the console
    // and the one that closes it never move the entity, whichever key each is.
    w.source
        .overlay_mut()
        .rebind(vec![Binding::Key(Key::F(3)), Binding::Key(Key::Space)]);
    w.tap(Key::F(3));
    assert!(w.shown());
    w.tap(Key::Space);
    assert!(!w.shown());
    w.tap(Key::Space);
    assert!(w.shown());
    w.tap(Key::F(3));
    assert!(!w.shown());
    w.idle(2);
    assert_eq!(
        w.place(),
        [0.0, 0.0, 0.0],
        "a toggle press reached the game"
    );
}

#[test]
fn keys_held_at_open_are_released_for_the_game() {
    let mut w = Window::new(false);
    w.frame(&[press(Key::Space)]);
    assert!(w.holds("jump"));
    // Space still held: the frame that opens the console releases it for the game.
    w.frame(&[press(Key::F(3))]);
    assert!(w.shown());
    assert!(!w.holds("jump"), "a held key stayed held for the game");
    w.idle(2);
    assert!(!w.holds("jump"));
}

#[test]
fn a_key_held_through_close_is_not_pressed_for_the_game() {
    let mut w = Window::new(false);
    w.toggle();
    w.frame(&[press(Key::Space)]);
    // Closed while Space is still held: the game does not see it go down.
    w.toggle();
    assert!(!w.shown());
    w.idle(2);
    assert!(!w.holds("jump"), "the held key was pressed for the game");
    assert_eq!(w.place(), [0.0, 0.0, 0.0]);
    // Released and pressed again, it is the game's.
    w.frame(&[release(Key::Space)]);
    w.frame(&[press(Key::Space)]);
    assert!(w.holds("jump"));
    w.idle(1);
    assert_eq!(w.place(), [1.0, 0.0, 0.0]);
    // A click held through close does not reach the interface either.
    let start = w.rect("menu", &["card", "start"]);
    w.frame(&[release(Key::Space)]);
    w.toggle();
    w.frame(&[over(start), button(ButtonState::Pressed)]);
    w.toggle();
    w.frame(&[button(ButtonState::Released)]);
    w.idle(2);
    assert!(
        w.visible("menu"),
        "a click held through close reached the menu"
    );
}

#[test]
fn escape_in_the_console_does_not_reach_the_game() {
    let mut w = Window::new(true);
    w.idle(1);
    assert!(w.visible("pause"));
    w.toggle();
    w.tap(Key::Escape);
    w.idle(2);
    assert!(
        w.visible("pause"),
        "Escape in the console closed the game's screen"
    );
    w.toggle();
    w.tap(Key::Escape);
    w.idle(2);
    assert!(!w.visible("pause"));
}

#[test]
fn a_held_pointer_is_freed_while_the_console_is_open() {
    let mut w = Window::new(false);
    let share = w.source.run().pointer();
    // The window's gate after each frame of the source, as the window host runs them.
    let mut gate = crate::pointer::PointerGate::new(true, true);
    let mut frame = |w: &mut Window, events: &[PlatformEvent]| {
        w.frame(events);
        gate.frame(events, false, &share)
    };
    share.ask(true);
    assert!(frame(&mut w, &[]), "a script's hold is given");
    assert!(
        !frame(&mut w, &[press(Key::F(3))]),
        "held while the console opens"
    );
    assert!(!frame(&mut w, &[release(Key::F(3))]));
    // Escape typed in the console is the console's: it does not let the game's hold go.
    assert!(!frame(&mut w, &[press(Key::Escape)]));
    assert!(!frame(&mut w, &[release(Key::Escape)]));
    assert!(share.wished(), "the script's wish is kept");
    frame(&mut w, &[press(Key::F(3))]);
    assert!(!w.shown());
    assert!(
        frame(&mut w, &[release(Key::F(3))]),
        "held again after the console"
    );
}
