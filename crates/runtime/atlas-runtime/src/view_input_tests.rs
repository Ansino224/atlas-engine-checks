//! Tests of the input the Studio's Game view sends a run (studio-ux-v2 3.2, PT-4): every input
//! line reads back as what was sent, a line the run does not know is ignored, the run applies a
//! bounded number of messages a frame, and an input reaches the run's input state as from a
//! window (over a real loopback socket).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_math::Vec3;
use atlas_platform::{
    ButtonState, GamepadAxis, GamepadButton, GamepadId, InputState, Key, MouseButton,
    PlatformEvent,
};
use atlas_render::{Camera, Light};
use proptest::prelude::*;

use crate::view_channel::{
    parse_view_message, FrameChannel, FrameHeader, TcpFrameChannel, ViewListener, ViewMessage,
    ViewTarget, ViewToken,
};
use crate::view_input::{ViewInput, COORD_MAX, INPUT_PER_FRAME, TEXT_MAX};
use crate::view_run::{run_view, FrameRenderer, ViewOptions, ViewPresenter};
use crate::{Snapshot, View, ViewSource};

/// How long a test waits for the other side at most (a condition, never a fixed sleep): a guard
/// against a hang only, never a speed claim (loaded builds stretched short guards, 2026-12-06).
const WAIT: Duration = Duration::from_mins(5);

fn round_trip(input: ViewInput) {
    let message = ViewMessage::Input(input);
    let line = message.line().expect("an input has a line");
    assert!(line.len() < 256, "{line}");
    assert_eq!(parse_view_message(&line), Some(message), "{line}");
}

fn key() -> impl Strategy<Value = Key> {
    prop_oneof![
        prop::char::range('A', 'Z').prop_map(Key::Char),
        prop::char::range('0', '9').prop_map(Key::Char),
        any::<char>().prop_map(Key::Char),
        (1u8..=24).prop_map(Key::F),
        any::<u32>().prop_map(Key::Other),
        Just(Key::Space),
        Just(Key::Enter),
        Just(Key::Escape),
        Just(Key::Tab),
        Just(Key::PageDown),
        Just(Key::Shift),
        Just(Key::Control),
        Just(Key::Alt),
        Just(Key::Super),
        Just(Key::Left),
    ]
}

fn coord() -> impl Strategy<Value = f64> {
    -COORD_MAX..=COORD_MAX
}

proptest! {
    #[test]
    fn input_lines_round_trip(
        k in key(),
        down in any::<bool>(),
        repeat in any::<bool>(),
        code in any::<u16>(),
        x in coord(),
        y in coord(),
        text in "\\PC{1,24}",
    ) {
        let state = if down { ButtonState::Pressed } else { ButtonState::Released };
        round_trip(ViewInput::Key { key: k, state, repeat: repeat && down });
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle,
            MouseButton::Back, MouseButton::Forward, MouseButton::Other(code)] {
            round_trip(ViewInput::Button { button, state });
        }
        round_trip(ViewInput::Move { x, y });
        round_trip(ViewInput::Delta { dx: x, dy: y });
        round_trip(ViewInput::Scroll { dx: y, dy: x });
        round_trip(ViewInput::Text(text));
    }
}

const PAD_BUTTONS: [GamepadButton; 15] = [
    GamepadButton::South,
    GamepadButton::East,
    GamepadButton::West,
    GamepadButton::North,
    GamepadButton::LeftBumper,
    GamepadButton::RightBumper,
    GamepadButton::Back,
    GamepadButton::Start,
    GamepadButton::Guide,
    GamepadButton::LeftStick,
    GamepadButton::RightStick,
    GamepadButton::DPadUp,
    GamepadButton::DPadDown,
    GamepadButton::DPadLeft,
    GamepadButton::DPadRight,
];
const PAD_AXES: [GamepadAxis; 6] = [
    GamepadAxis::LeftX,
    GamepadAxis::LeftY,
    GamepadAxis::RightX,
    GamepadAxis::RightY,
    GamepadAxis::LeftTrigger,
    GamepadAxis::RightTrigger,
];

#[test]
fn controller_lines_round_trip_and_are_the_events_of_a_window() {
    for id in [GamepadId(0), GamepadId(3), GamepadId(u32::MAX)] {
        round_trip(ViewInput::PadOn(id));
        round_trip(ViewInput::PadOff(id));
        for button in PAD_BUTTONS {
            for state in [ButtonState::Pressed, ButtonState::Released] {
                round_trip(ViewInput::PadButton { id, button, state });
            }
        }
        for axis in PAD_AXES {
            for value in [-1.0, -0.25, 0.0, 1.0 / 3.0, 1.0] {
                round_trip(ViewInput::PadAxis { id, axis, value });
            }
        }
    }
    let id = GamepadId(1);
    assert_eq!(
        parse_view_message("pad 1 button South down"),
        Some(ViewMessage::Input(ViewInput::PadButton {
            id,
            button: GamepadButton::South,
            state: ButtonState::Pressed,
        }))
    );
    assert_eq!(
        parse_view_message("pad 1 axis LeftX -0.5"),
        Some(ViewMessage::Input(ViewInput::PadAxis {
            id,
            axis: GamepadAxis::LeftX,
            value: -0.5,
        }))
    );
    assert_eq!(
        parse_view_message("pad 1 off"),
        Some(ViewMessage::Input(ViewInput::PadOff(id)))
    );
    for bad in [
        "pad",
        "pad 1",
        "pad x on",
        "pad -1 on",
        "pad 1 on 2",
        "pad 1 button",
        "pad 1 button Logo down",
        "pad 1 button South held",
        "pad 1 axis LeftX",
        "pad 1 axis Wheel 0",
        "pad 1 axis LeftX 1.5",
        "pad 1 axis LeftX NaN",
        "pad 1 axis LeftX inf",
    ] {
        assert_eq!(parse_view_message(bad), None, "{bad}");
    }
    // The three controller events of a window go to the run and come out the same.
    let events = [
        PlatformEvent::GamepadConnected(id),
        PlatformEvent::GamepadDisconnected(id),
        PlatformEvent::GamepadButton {
            id,
            button: GamepadButton::North,
            state: ButtonState::Released,
        },
        PlatformEvent::GamepadAxis {
            id,
            axis: GamepadAxis::RightTrigger,
            value: 0.75,
        },
    ];
    for event in events {
        let input = ViewInput::from_event(&event).expect("a controller event is input");
        assert_eq!(input.event(), event);
    }
    // A value out of the axis' range is its end, and one that is no number is the rest.
    let axis = |value| {
        ViewInput::from_event(&PlatformEvent::GamepadAxis {
            id,
            axis: GamepadAxis::LeftY,
            value,
        })
    };
    let at = |value| ViewInput::PadAxis {
        id,
        axis: GamepadAxis::LeftY,
        value,
    };
    assert_eq!(axis(2.0), Some(at(1.0)));
    assert_eq!(axis(f64::NAN), Some(at(0.0)));
}

#[test]
fn input_lines_are_read_exactly() {
    assert_eq!(
        parse_view_message("key W down"),
        Some(ViewMessage::Input(ViewInput::Key {
            key: Key::Char('W'),
            state: ButtonState::Pressed,
            repeat: false,
        }))
    );
    assert_eq!(
        parse_view_message("key F1 repeat"),
        Some(ViewMessage::Input(ViewInput::Key {
            key: Key::F(1),
            state: ButtonState::Pressed,
            repeat: true,
        }))
    );
    assert_eq!(
        parse_view_message("button Left up"),
        Some(ViewMessage::Input(ViewInput::Button {
            button: MouseButton::Left,
            state: ButtonState::Released,
        }))
    );
    assert_eq!(
        parse_view_message("move 10 20"),
        Some(ViewMessage::Input(ViewInput::Move { x: 10.0, y: 20.0 }))
    );
    assert_eq!(
        parse_view_message("focus off"),
        Some(ViewMessage::Input(ViewInput::Focus(false)))
    );
    assert_eq!(
        parse_view_message("text 6869"),
        Some(ViewMessage::Input(ViewInput::Text("hi".into())))
    );
    // The caps themselves are allowed.
    assert_eq!(
        parse_view_message(&format!("move -{COORD_MAX} {COORD_MAX}")),
        Some(ViewMessage::Input(ViewInput::Move {
            x: -COORD_MAX,
            y: COORD_MAX
        }))
    );
    let full = "61".repeat(TEXT_MAX);
    assert_eq!(
        parse_view_message(&format!("text {full}")),
        Some(ViewMessage::Input(ViewInput::Text("a".repeat(TEXT_MAX))))
    );
    let over = format!("move {} 0", COORD_MAX + 1.0);
    let long = format!("text {}", "61".repeat(TEXT_MAX + 1));
    for bad in [
        "key",
        "key W",
        "key W pressed",
        "key W down 1",
        "key F0 down",
        "key F25 down",
        "key Nope down",
        "key #x down",
        "button Left",
        "button Wheel down",
        "move 1",
        "move 1 2 3",
        "move NaN 0",
        "move inf 0",
        "move 0 -inf",
        over.as_str(),
        long.as_str(),
        "delta x 0",
        "scroll 0",
        "text",
        "text 6",
        "text zz",
        "text ff",
        "text 6869 6869",
        "focus",
        "focus maybe",
    ] {
        assert_eq!(parse_view_message(bad), None, "{bad}");
    }
    // Text over the cap is not sent whole: the Studio cuts it at a character boundary.
    let long = "é".repeat(TEXT_MAX); // lang-ignore
    let Some(ViewInput::Text(cut)) = ViewInput::from_event(&PlatformEvent::Text(long)) else {
        panic!("text is an input");
    };
    assert!(cut.len() <= TEXT_MAX && !cut.is_empty(), "{}", cut.len());
    round_trip(ViewInput::Text(cut));
}

#[test]
fn input_converts_to_and_from_platform_events() {
    let events = [
        PlatformEvent::Key {
            key: Key::Char('W'),
            state: ButtonState::Pressed,
            repeat: false,
        },
        PlatformEvent::MouseButton {
            button: MouseButton::Right,
            state: ButtonState::Released,
        },
        PlatformEvent::MouseMove { x: 3.5, y: 4.0 },
        PlatformEvent::MouseDelta { dx: -1.0, dy: 2.0 },
        PlatformEvent::Scroll { dx: 0.0, dy: -1.0 },
        PlatformEvent::Text("a".into()),
        PlatformEvent::FocusLost,
        PlatformEvent::FocusGained,
    ];
    for event in events {
        let input = ViewInput::from_event(&event).expect("an input event");
        assert_eq!(input.event(), event);
    }
    for other in [
        PlatformEvent::Resized {
            width: 2,
            height: 2,
        },
        PlatformEvent::CloseRequested,
        PlatformEvent::ScaleChanged(2.0),
        PlatformEvent::Text(String::new()),
    ] {
        assert_eq!(ViewInput::from_event(&other), None, "{other:?}");
    }
}

/// A channel the test fills with messages.
struct Queue(VecDeque<ViewMessage>);

impl FrameChannel for Queue {
    fn send(&mut self, _header: FrameHeader, _pixels: Vec<u8>) -> Result<()> {
        Ok(())
    }
    fn poll(&mut self) -> Option<ViewMessage> {
        self.0.pop_front()
    }
}

struct Flat;

impl FrameRenderer for Flat {
    fn render(&mut self, _view: &View, (w, h): (u32, u32)) -> Result<Vec<u8>> {
        Ok([9, 9, 9, 255].repeat(w as usize * h as usize))
    }
}

#[test]
fn input_messages_a_frame_are_bounded() {
    let press = ViewMessage::Input(ViewInput::Key {
        key: Key::Char('A'),
        state: ButtonState::Pressed,
        repeat: false,
    });
    let total = INPUT_PER_FRAME * 2 + 3;
    let queue = Queue(std::iter::repeat_n(press, total).collect());
    let mut presenter = ViewPresenter::new(Flat, Box::new(queue));
    let mut seen = Vec::new();
    for _ in 0..3 {
        presenter.take_messages();
        seen.push(presenter.take_input().len());
    }
    assert_eq!(seen, [INPUT_PER_FRAME, INPUT_PER_FRAME, 3]);
}

/// What the run's frames saw of the input.
#[derive(Clone, Debug, Default)]
struct Seen {
    w_down: bool,
    left_down: bool,
    position: (f64, f64),
    released_after: bool,
}

/// Draws a view each frame and records the input state the loop gave it.
struct Recording(Arc<Mutex<Seen>>, u64);

impl ViewSource for Recording {
    fn next_view(&mut self, _dt: Duration, input: &InputState) -> Result<Option<View>> {
        let mut seen = self.0.lock().unwrap();
        if input.key_down(Key::Char('W')) {
            seen.w_down = true;
        }
        if input.mouse_down(MouseButton::Left) {
            seen.left_down = true;
            seen.position = input.mouse_position();
        }
        if seen.w_down && !input.key_down(Key::Char('W')) {
            seen.released_after = true;
        }
        drop(seen);
        self.1 += 1;
        let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        let light = Light {
            direction: Vec3::new(0.0, 0.0, -1.0),
            ambient: 0.2,
        };
        Ok(Some(View {
            ticks: 1,
            alpha: 1.0,
            snapshot: Snapshot::new(self.1, camera, light, [0.0; 4]),
        }))
    }

    fn quit_at(&self) -> Option<u64> {
        None
    }
}

#[test]
fn view_input_reaches_the_run_as_window_input() {
    let token = ViewToken::from_bytes(vec![5; 16]).unwrap();
    let listener = ViewListener::bind(token.clone()).unwrap();
    let target = ViewTarget {
        addr: listener.addr().unwrap(),
        token,
    };
    let seen = Arc::new(Mutex::new(Seen::default()));
    let record = Arc::clone(&seen);
    let run = thread::spawn(move || {
        let channel = TcpFrameChannel::connect(&target)?;
        let presenter = ViewPresenter::new(Flat, Box::new(channel));
        let options = ViewOptions {
            max_frames: None,
            fps: Some(240.0),
        };
        run_view(Recording(record, 0), presenter, options, None)
    });
    let mut view = listener.accept(WAIT).unwrap();
    view.send(&ViewMessage::Size(64, 32)).unwrap();
    for input in [
        ViewInput::Focus(true),
        ViewInput::Move { x: 12.0, y: 7.0 },
        ViewInput::Button {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
        },
        ViewInput::Key {
            key: Key::Char('W'),
            state: ButtonState::Pressed,
            repeat: false,
        },
    ] {
        view.send(&ViewMessage::Input(input)).unwrap();
    }
    let deadline = Instant::now() + WAIT;
    while !(seen.lock().unwrap().w_down && seen.lock().unwrap().left_down) {
        let _ = view.read_frame().unwrap();
        assert!(Instant::now() < deadline, "the input never reached the run");
    }
    // Giving the input back to the Studio releases what the game held.
    view.send(&ViewMessage::Input(ViewInput::Focus(false)))
        .unwrap();
    while !seen.lock().unwrap().released_after {
        let _ = view.read_frame().unwrap();
        assert!(Instant::now() < deadline, "the key was never released");
    }
    drop(view);
    let stats = run.join().unwrap().unwrap();
    assert!(stats.closed);
    assert_eq!(seen.lock().unwrap().position, (12.0, 7.0));
}
