//! The game interface in the Studio's view (L-runtime-38): a view run of the `tests/ui_project`
//! fixture sends frames that carry the menu and the HUD over the scene, drawn at the view's size
//! as the window draws them, and a click sent as view input reaches the interface.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atlas_platform::{ButtonState, MouseButton};
use atlas_ui::layout::PhysRect;
use atlas_ui::paint::Surface;

use crate::game_ui_tests::Game;
use crate::view_channel::{FrameHeader, ViewMessage};
use crate::view_input::ViewInput;
use crate::FrameChannel;

/// The size the test asks the view for: twice the documents' reference size.
const SIZE: (u32, u32) = (640, 360);

/// The frames a view run sent, in order.
type Frames = Arc<Mutex<Vec<(FrameHeader, Vec<u8>)>>>;

/// A frame test that says when the run may end.
type Done = Box<dyn Fn(&[(FrameHeader, Vec<u8>)]) -> bool + Send>;

/// The Studio's side of a view: sends each message once its frame count is reached, keeps the
/// frames, and closes the view once `done` holds or the hang guard passed.
struct Studio {
    frames: Frames,
    script: VecDeque<(usize, ViewMessage)>,
    done: Done,
    deadline: Instant,
}

impl FrameChannel for Studio {
    fn send(&mut self, header: FrameHeader, pixels: Vec<u8>) -> atlas_core::Result<()> {
        self.frames.lock().unwrap().push((header, pixels));
        Ok(())
    }

    fn poll(&mut self) -> Option<ViewMessage> {
        let frames = self.frames.lock().unwrap();
        if (self.done)(&frames) || Instant::now() > self.deadline {
            return Some(ViewMessage::Closed);
        }
        let count = frames.len();
        drop(frames);
        if self
            .script
            .front()
            .is_some_and(|(after, _)| *after <= count)
        {
            return self.script.pop_front().map(|(_, message)| message);
        }
        None
    }
}

/// Runs the fixture in a view with `script` until `done` (or the five-minute hang guard); the frames sent, or `None`
/// when the machine has no graphics adapter at all.
fn view_run(game: &Game, script: Vec<(usize, ViewMessage)>, done: Done) -> Option<Frames> {
    let frames = Frames::default();
    let studio = Studio {
        frames: Arc::clone(&frames),
        script: script.into(),
        done,
        deadline: Instant::now() + Duration::from_mins(5),
    };
    let options = crate::ViewOptions {
        max_frames: None,
        fps: Some(60.0),
    };
    match crate::run_project_view(game.run(), Box::new(studio), options, None) {
        Err(e) if e.to_string().contains("ATL-RHI-0001") => {
            eprintln!("skipping GPU test: {e}");
            None
        }
        result => {
            result.unwrap();
            Some(frames)
        }
    }
}

/// The interface picture of a fresh run of `game` at [`SIZE`], and the menu card's rectangle.
fn interface(game: &Game) -> (Surface, PhysRect, PhysRect) {
    let run = game.run();
    let mut view = run.ui_view().unwrap().unwrap();
    let out = view.frame(&run.ui_state().unwrap(), SIZE, &[]);
    assert_eq!(out.error, None);
    let card = view.rect("menu", &["card"]).unwrap();
    let start = view.rect("menu", &["card", "start"]).unwrap();
    (view.surface().clone(), card, start)
}

/// The opaque pixels of `ui` inside `r` and how many of them `frame` shows unchanged.
fn matching(ui: &Surface, r: PhysRect, frame: &[u8]) -> (usize, usize) {
    let (mut opaque, mut same) = (0, 0);
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            let at = usize::try_from(y).unwrap() * ui.stride + usize::try_from(x).unwrap() * 4;
            let over = &ui.data[at..at + 4];
            if over[3] == 255 {
                opaque += 1;
                let shown = usize::try_from(y).unwrap() * SIZE.0 as usize * 4
                    + usize::try_from(x).unwrap() * 4;
                if frame[shown..shown + 4] == *over {
                    same += 1;
                }
            }
        }
    }
    (opaque, same)
}

fn size() -> (usize, ViewMessage) {
    (0, ViewMessage::Size(SIZE.0, SIZE.1))
}

#[test]
fn the_interface_lays_over_the_scene_premultiplied() {
    // Two rows of three pixels, the picture's rows 16 bytes apart (4 bytes of padding).
    let row = [10, 20, 30, 255, 0, 0, 0, 0, 50, 0, 0, 128, 9, 9, 9, 9];
    let over: Vec<u8> = [row, row].concat();
    let mut scene = [200, 100, 40, 255].repeat(6);
    crate::view_run::blend_over(&over, 16, &mut scene, 3);
    let expected = [
        [10, 20, 30, 255],   // opaque: the interface
        [200, 100, 40, 255], // transparent: the scene
        [150, 50, 20, 255],  // half: 50 + 200 * 127 / 255, ...
    ]
    .concat()
    .repeat(2);
    assert_eq!(scene, expected);
}

#[test]
fn view_frames_carry_the_game_interface() {
    let game = Game::new();
    let (ui, card, _) = interface(&game);
    let Some(frames) = view_run(&game, vec![size()], Box::new(|f| f.len() >= 3)) else {
        return;
    };
    let frames = frames.lock().unwrap();
    let (header, pixels) = frames.last().unwrap();
    assert_eq!((header.width, header.height), SIZE);
    let (opaque, same) = matching(&ui, card, pixels);
    assert!(
        opaque > 1000,
        "the menu card is drawn: {opaque} opaque pixels"
    );
    assert_eq!(
        same, opaque,
        "the view frame shows the menu card as the window does"
    );
}

#[test]
fn a_click_in_the_view_reaches_the_game_interface() {
    let game = Game::new();
    let (ui, card, start) = interface(&game);
    let (x, y) = (
        f64::from(start.x) + f64::from(start.w) / 2.0,
        f64::from(start.y) + f64::from(start.h) / 2.0,
    );
    let button = |state| {
        ViewMessage::Input(ViewInput::Button {
            button: MouseButton::Left,
            state,
        })
    };
    let script = vec![
        size(),
        (2, ViewMessage::Input(ViewInput::Move { x, y })),
        (3, button(ButtonState::Pressed)),
        (4, button(ButtonState::Released)),
    ];
    // The run ends once the menu is gone from a frame after the click.
    let hidden = move |f: &[(FrameHeader, Vec<u8>)]| {
        f.len() > 5 && f.last().is_some_and(|(_, p)| matching(&ui, card, p).1 == 0)
    };
    let Some(frames) = view_run(&game, script, Box::new(hidden)) else {
        return;
    };
    let frames = frames.lock().unwrap();
    let (ui, card, _) = interface(&game);
    let first = matching(&ui, card, &frames[1].1);
    assert_eq!(first.1, first.0, "the menu shows before the click");
    let last = matching(&ui, card, &frames.last().unwrap().1);
    assert_eq!(
        last.1,
        0,
        "the click hid the menu ({} frames)",
        frames.len()
    );
}
