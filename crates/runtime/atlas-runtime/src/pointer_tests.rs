//! The pointer a script asks to hold (`pointer_hold`): the gate of a window or a view gives it
//! only while the game has the focus, is not paused and was not let go with a key of the
//! project's `pointer_release` action (none by default: Escape is a plain key), and the frames
//! of a view tell the Studio to hold it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use atlas_core::Result;
use atlas_math::Vec3;
use atlas_platform::{ButtonState, InputState, Key, MouseButton, PlatformEvent};
use atlas_render::{Camera, Light};

use crate::pointer::{PointerGate, PointerShare};
use crate::view_channel::{FrameChannel, FrameHeader, ViewInput, ViewMessage};
use crate::view_run::{run_view, FrameRenderer, ViewOptions, ViewPresenter};
use crate::{Snapshot, View, ViewSource};

fn escape() -> PlatformEvent {
    PlatformEvent::Key {
        key: Key::Escape,
        state: ButtonState::Pressed,
        repeat: false,
    }
}

fn click() -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state: ButtonState::Pressed,
    }
}

#[test]
fn the_gate_holds_what_a_script_wants_only_while_the_game_has_the_focus() {
    let share = PointerShare::default();
    let mut gate = PointerGate::new(true, true);
    assert!(!gate.frame(&[], false, &share), "nothing asked");
    assert!(share.grants(), "a focused window can hold it");
    share.ask(true);
    assert!(gate.frame(&[], false, &share));
    assert!(share.held());
    // Focus lost: let go; focus back: held again, as the script still wants it.
    assert!(!gate.frame(&[PlatformEvent::FocusLost], false, &share));
    assert!(!share.grants() && !share.held());
    assert!(!gate.frame(&[], false, &share), "still away");
    assert!(gate.frame(&[PlatformEvent::FocusGained], false, &share));
    // Paused: let go; resumed: held again.
    assert!(!gate.frame(&[], true, &share));
    assert!(gate.frame(&[], false, &share));
    // The script lets go.
    share.ask(false);
    assert!(!gate.frame(&[], false, &share));
    assert!(share.grants() && !share.held());
}

fn tap(key: Key) -> PlatformEvent {
    PlatformEvent::Key {
        key,
        state: ButtonState::Pressed,
        repeat: false,
    }
}

/// A share whose `pointer_release` action has `bindings` (binding text).
#[cfg(feature = "project")]
fn releasing(bindings: &[&str]) -> PointerShare {
    let bindings: Vec<atlas_input::Binding> = bindings
        .iter()
        .map(|t| atlas_input::Binding::parse(t).unwrap())
        .collect();
    PointerShare::releasing(&bindings)
}

#[test]
fn escape_does_not_free_the_pointer_by_default() {
    let share = PointerShare::default();
    let mut gate = PointerGate::new(true, true);
    share.ask(true);
    assert!(gate.frame(&[], false, &share));
    assert!(
        gate.frame(&[escape()], false, &share),
        "Escape is a plain key"
    );
    assert!(share.grants() && share.held());
    assert!(gate.frame(&[escape(), click()], false, &share));
}

/// The default project's map: Escape is only `ui_back`, so the gate keeps the pointer.
#[cfg(feature = "project")]
#[test]
fn escape_does_not_free_the_pointer_in_a_default_project() {
    let map = atlas_project::with_engine_actions(
        atlas_project::with_ui_actions(atlas_input::InputMap::defaults()).unwrap(),
    )
    .unwrap();
    let share = PointerShare::releasing(&crate::pointer::release_keys(&map));
    let mut gate = PointerGate::new(true, true);
    share.ask(true);
    for key in [Key::Escape, Key::F(3), Key::F(11), Key::Char('P')] {
        assert!(gate.frame(&[tap(key)], false, &share), "{key:?}");
    }
}

#[cfg(feature = "project")]
#[test]
fn pointer_release_follows_the_input_map() {
    let share = releasing(&["key:P", "mouse:Right", "pad:Start"]);
    let mut gate = PointerGate::new(true, true);
    share.ask(true);
    assert!(gate.frame(&[], false, &share));
    assert!(gate.frame(&[escape()], false, &share), "not a release key");
    assert!(!gate.frame(&[tap(Key::Char('P'))], false, &share));
    assert!(!share.grants(), "a script asking now is told no");
    assert!(
        !gate.frame(&[], false, &share),
        "the old wish does not take it back"
    );
    let repeat = PlatformEvent::Key {
        key: Key::Char('P'),
        state: ButtonState::Pressed,
        repeat: true,
    };
    assert!(gate.frame(&[click()], false, &share), "a click does");
    assert!(gate.frame(&[repeat], false, &share), "a repeat is no press");
    let released = PlatformEvent::Key {
        key: Key::Char('P'),
        state: ButtonState::Released,
        repeat: false,
    };
    assert!(gate.frame(&[released], false, &share), "nor a release");
    let right = PlatformEvent::MouseButton {
        button: MouseButton::Right,
        state: ButtonState::Pressed,
    };
    assert!(!gate.frame(&[right], false, &share));
    share.ask(true);
    assert!(gate.frame(&[], false, &share), "a new ask does");
    let start = PlatformEvent::GamepadButton {
        id: atlas_platform::GamepadId(1),
        button: atlas_platform::GamepadButton::Start,
        state: ButtonState::Pressed,
    };
    assert!(!gate.frame(&[start], false, &share));
    assert!(gate.frame(&[click()], false, &share));
    // A click away from the game (no focus) gives nothing back.
    let mut away = PointerGate::new(false, true);
    assert!(!away.frame(&[tap(Key::Char('P')), click()], false, &share));
    // A release bound to the left button frees it: the release wins over the click.
    let left = releasing(&["mouse:Left"]);
    let mut gate = PointerGate::new(true, true);
    left.ask(true);
    assert!(gate.frame(&[], false, &left));
    assert!(!gate.frame(&[click()], false, &left));
    // Axes cannot release.
    let axis = releasing(&["pad_axis:LeftX", "keys:A/D"]);
    let mut gate = PointerGate::new(true, true);
    axis.ask(true);
    assert!(gate.frame(&[tap(Key::Char('A'))], false, &axis));
}

/// A release key typed in the open console is the console's (CN-6a): it lets nothing go.
#[cfg(feature = "project")]
#[test]
fn a_release_key_typed_in_the_console_keeps_the_pointer() {
    let share = releasing(&["key:P"]);
    let mut gate = PointerGate::new(true, true);
    share.ask(true);
    assert!(gate.frame(&[], false, &share));
    share.set_console(true);
    assert!(
        !gate.frame(&[tap(Key::Char('P'))], false, &share),
        "freed while open"
    );
    share.set_console(false);
    assert!(
        gate.frame(&[], false, &share),
        "held again after the console"
    );
}

#[test]
fn focus_loss_frees_the_pointer_without_a_release_key() {
    let share = PointerShare::default();
    let mut gate = PointerGate::new(true, true);
    share.ask(true);
    assert!(gate.frame(&[], false, &share));
    // Alt+Tab or the Windows key: the system takes the focus.
    let alt_tab = [tap(Key::Alt), tap(Key::Tab), PlatformEvent::FocusLost];
    assert!(!gate.frame(&alt_tab, false, &share));
    assert!(!share.grants() && !share.held());
    assert!(!gate.frame(&[tap(Key::Super)], false, &share));
    assert!(gate.frame(&[PlatformEvent::FocusGained], false, &share));
}

#[test]
fn a_run_pause_frees_the_pointer() {
    let share = PointerShare::default();
    let mut gate = PointerGate::new(true, true);
    share.ask(true);
    assert!(gate.frame(&[], false, &share));
    assert!(!gate.frame(&[], true, &share), "paused");
    assert!(!share.grants() && !share.held());
    assert!(gate.frame(&[], false, &share), "held again on resume");
}

#[test]
fn a_hidden_window_and_the_end_of_the_run_never_hold() {
    let share = PointerShare::default();
    share.ask(true);
    let mut hidden = PointerGate::new(true, false);
    assert!(!hidden.frame(&[PlatformEvent::FocusGained], false, &share));
    assert!(!share.grants());
    let mut gate = PointerGate::new(true, true);
    assert!(gate.frame(&[], false, &share));
    gate.end(&share);
    assert!(!share.held() && !share.grants());
    assert!(!gate.frame(&[], false, &share), "an ended gate stays open");
}

#[test]
fn a_run_without_a_window_answers_no_and_keeps_the_wish() {
    let share = PointerShare::default();
    assert!(!share.grants() && !share.held());
    share.ask(true);
    assert!(share.wished());
    assert_eq!(share.asks(), 1);
    assert!(!share.grants(), "nothing gave it");
}

/// A channel that gives one batch of messages a frame and keeps the headers it was sent.
struct Batches {
    queued: VecDeque<Vec<ViewMessage>>,
    waiting: VecDeque<ViewMessage>,
    open: bool,
    sent: Arc<Mutex<Vec<FrameHeader>>>,
}

impl FrameChannel for Batches {
    fn send(&mut self, header: FrameHeader, _pixels: Vec<u8>) -> Result<()> {
        self.sent.lock().unwrap().push(header);
        Ok(())
    }

    fn poll(&mut self) -> Option<ViewMessage> {
        // The first poll of a frame opens its batch; its end closes it.
        if !self.open {
            self.waiting = self.queued.pop_front().unwrap_or_default().into();
        }
        let next = self.waiting.pop_front();
        self.open = next.is_some();
        next
    }
}

struct Flat;

impl FrameRenderer for Flat {
    fn render(&mut self, _view: &View, (w, h): (u32, u32)) -> Result<Vec<u8>> {
        Ok([1, 2, 3, 255].repeat(w as usize * h as usize))
    }
}

struct Still(u64);

impl ViewSource for Still {
    fn next_view(&mut self, _dt: Duration, _input: &InputState) -> Result<Option<View>> {
        self.0 += 1;
        let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        let light = Light {
            direction: Vec3::new(0.0, 0.0, -1.0),
            ambient: 0.2,
        };
        Ok(Some(View {
            ticks: 1,
            alpha: 1.0,
            snapshot: Snapshot::new(self.0, camera, light, [0.0; 4]),
        }))
    }

    fn quit_at(&self) -> Option<u64> {
        None
    }
}

#[test]
fn the_frames_of_a_view_tell_the_studio_to_hold_the_pointer() {
    let input = |e: &PlatformEvent| ViewMessage::Input(ViewInput::from_event(e).unwrap());
    let batches = vec![
        vec![ViewMessage::Size(4, 2)],
        vec![input(&PlatformEvent::FocusGained)],
        vec![],
        vec![input(&escape())],
        vec![],
        vec![input(&click())],
        vec![input(&PlatformEvent::FocusLost)],
    ];
    let frames = batches.len() as u64;
    let sent = Arc::new(Mutex::new(Vec::new()));
    let channel = Batches {
        queued: batches.into(),
        waiting: VecDeque::new(),
        open: false,
        sent: Arc::clone(&sent),
    };
    let share = Arc::new(PointerShare::default());
    share.ask(true);
    let presenter = ViewPresenter::new(Flat, Box::new(channel)).with_pointer(Arc::clone(&share));
    let options = ViewOptions {
        max_frames: Some(frames),
        fps: None,
    };
    run_view(Still(0), presenter, options, None).unwrap();
    let held: Vec<bool> = sent.lock().unwrap().iter().map(|h| h.pointer).collect();
    // A view starts without the focus: the Studio gives it with the first click. Escape is the
    // game's key and lets nothing go; losing the focus does.
    assert_eq!(held, [false, true, true, true, true, true, false]);
    assert!(!share.held(), "the end of the run lets go");
}

#[test]
fn a_header_carries_the_pointer_both_ways() {
    for pointer in [false, true] {
        let header = FrameHeader {
            width: 3,
            height: 2,
            tick: 7,
            pointer,
        };
        assert_eq!(FrameHeader::decode(&header.encode()).unwrap(), header);
    }
}
