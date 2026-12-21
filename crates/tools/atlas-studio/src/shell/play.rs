//! The shell's part of the Game panel (studio-ux-v2 sections 3.2 and 3.3, PT-3): Play in the
//! Game mode brings the panel to the front beside the viewport (and, with *Maximise on play*,
//! fills the dock until the run ends); the panel's picture size goes to the run; the play frame
//! and the picture the window and the screenshot put under the interface.

use std::time::Duration;

use atlas_platform::{ButtonState, GamepadAxis, GamepadId, Key, MouseButton, PlatformEvent};
use atlas_runtime::camera::CameraAt;
use atlas_runtime::ViewInput;
use atlas_ui::layout::PhysRect;
use atlas_ui::paint::Surface;
use atlas_ui::{UiNode, UiTree};
use atlas_ui_style::ColorRole;

use super::Studio;
use crate::panel::Diagnostic;
use crate::panels::game;
use crate::play::{Frame, PlayMode, PlayState};
use crate::viewport::composite::{self, PlayFrame};

/// What the shell keeps about runs between frames.
#[derive(Debug, Default)]
pub(super) struct PlayShell {
    /// The layout before a maximised run, given back when it ends.
    restore: Option<String>,
    /// The layout before a run brought the Game panel to the front, and right after.
    before: Option<(String, String)>,
    /// The run time the chip shows, in whole seconds.
    chip_second: Option<u64>,
    /// The progress of the copy the status bar shows.
    copying: Option<u8>,
    /// The game has the keyboard and mouse (PT-4).
    capture: bool,
    /// The pointer in physical pixels of the window, from its last move.
    pointer: (f64, f64),
    /// Shift is held.
    shift: bool,
    /// The mouse buttons the game was given down: their drag and release are the game's wherever
    /// the pointer goes.
    held: Vec<MouseButton>,
    /// The pointer was over the Studio's own controls at its last move.
    outside: bool,
    /// The controller axes the game was last told are away from rest: they are brought back when
    /// the input goes back to the Studio (L-studio-124).
    moved: Vec<(GamepadId, GamepadAxis)>,
}

impl PlayShell {
    /// A run fills the dock, and the layout before it is kept to give back.
    pub(super) fn maximised(&self) -> bool {
        self.restore.is_some()
    }
}

/// Where an event goes while the game has the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    /// The Studio's (stop, pause, the window's own events).
    Studio,
    /// The game's.
    Game,
    /// Both: a modifier, so the Studio still reads `Shift+F5` and the game its own chords.
    Both,
    /// `Shift+F1`: the input goes back to the Studio.
    Release,
}

/// The route of `event` while the game has the input, with `shift` held or not.
fn route(event: &PlatformEvent, shift: bool) -> Route {
    match event {
        PlatformEvent::Key { key, state, .. } => match key {
            Key::F(1) if shift && *state == ButtonState::Pressed => Route::Release,
            Key::F(5) if shift => Route::Studio,
            Key::F(6) => Route::Studio,
            Key::Shift | Key::Control | Key::Alt | Key::Super => Route::Both,
            _ => Route::Game,
        },
        PlatformEvent::Text(_)
        | PlatformEvent::MouseMove { .. }
        | PlatformEvent::MouseDelta { .. }
        | PlatformEvent::MouseButton { .. }
        | PlatformEvent::Scroll { .. }
        | PlatformEvent::GamepadConnected(_)
        | PlatformEvent::GamepadDisconnected(_)
        | PlatformEvent::GamepadButton { .. }
        | PlatformEvent::GamepadAxis { .. } => Route::Game,
        _ => Route::Studio,
    }
}

fn inside(r: PhysRect, (x, y): (f64, f64)) -> bool {
    x >= f64::from(r.x)
        && y >= f64::from(r.y)
        && x < f64::from(r.x) + f64::from(r.w)
        && y < f64::from(r.y) + f64::from(r.h)
}

/// The rectangle of `node` in physical pixels when it has an area: a tab behind another is
/// laid out with none (a hand mutation that dropped a visibility walk here survived, so the
/// walk was redundant and is gone).
pub(super) fn shown_rect(tree: &UiTree, node: UiNode) -> Option<PhysRect> {
    tree.physical_rect(node).filter(|r| r.w > 0 && r.h > 0)
}

impl Studio {
    /// Sets *Maximise on play* (`None` switches it) and saves it in the open project's user
    /// layer; a failed write is a console line.
    pub(crate) fn set_play_maximise(&mut self, on: Option<bool>) {
        self.redeclare.dirty = true;
        let on = on.unwrap_or(!self.shared.play.maximise());
        self.shared.play.set_maximise(on);
        let root = self.shared.project.as_ref().and_then(|p| p.root());
        if let Some(root) = root.map(std::path::Path::to_path_buf) {
            if let Err(e) = crate::play::save_maximise(&root, on) {
                self.shared.report(Diagnostic::of(&e, None));
            }
        }
    }

    /// Sets *Pause on error* (`None` switches it), tells a live run, and saves it in the open
    /// project's user layer; a failed write is a console line.
    pub(crate) fn set_play_pause_on_error(&mut self, on: Option<bool>) {
        self.redeclare.dirty = true;
        let on = on.unwrap_or(!self.shared.play.pause_on_error());
        self.shared.play.set_pause_on_error(on);
        let root = self.shared.project.as_ref().and_then(|p| p.root());
        if let Some(root) = root.map(std::path::Path::to_path_buf) {
            if let Err(e) = crate::play::save_pause_on_error(&root, on) {
                self.shared.report(Diagnostic::of(&e, None));
            }
        }
    }

    /// After a run was launched: one in the Game mode brings the Game panel to the
    /// front beside the viewport and, with *Maximise on play*, closes the other panels until it
    /// ends (the layout is kept to give back).
    pub(super) fn after_play_request(&mut self) {
        let launched = self.shared.play_op(crate::play::Play::take_launched);
        if !launched || self.shared.play.shown() != Some(PlayMode::Game) {
            return;
        }
        let before = self.panels.layout_text();
        if let Err(e) = self.panels.show_tab(game::ID, crate::viewport::panel::ID) {
            self.shared.report(Diagnostic::of(&e, None));
            return;
        }
        if self.play.before.is_none() {
            self.play.before = Some((before, self.panels.layout_text()));
        }
        if self.shared.play.maximise() && self.play.restore.is_none() {
            self.play.restore = Some(self.panels.layout_text());
            for id in self.panels.ids() {
                if id != game::ID && self.panels.is_open(id) {
                    let _ = self.panels.toggle(id);
                }
            }
        }
    }

    /// *Play from here* (studio-ux-v2 PT-5): Play with the scene's first camera at the editor
    /// camera.
    pub(crate) fn play_from_here(&mut self) {
        let camera = *self.shared.view.camera();
        let at = CameraAt::new(camera.eye(), camera.target);
        match at {
            Ok(at) => self.play_with(|play, prepare| play.request_from_here(at, prepare)),
            Err(e) => self.shared.report(Diagnostic::of(&e, None)),
        }
    }

    /// Restart: the live run stops, and once it has ended plays again as it was launched.
    pub(crate) fn play_restart(&mut self) {
        self.play_with(crate::play::Play::request_restart);
    }

    /// Sets the time scale of the runs (percent).
    pub(crate) fn set_play_scale(&mut self, percent: u16) {
        self.redeclare.dirty = true;
        self.shared.play.set_scale(percent);
    }

    /// Every frame: the newest frame of the run and its time; the layout comes back when a
    /// maximised run has ended, and a restart plays once its run has ended. Marks the frame to
    /// declare when the panel or the chip changes.
    pub(super) fn play_frame_work(&mut self, dt: Duration) {
        if self.shared.play.restart_due() {
            self.play_with(crate::play::Play::resume_restart);
        }
        self.shared.play_op(|play| play.pump_view(dt));
        self.after_play_request();
        let play = &self.shared.play;
        if play.copying() != self.play.copying {
            self.play.copying = play.copying();
            self.redeclare.dirty = true;
        }
        let second = play.state().is_live().then(|| play.run_time().as_secs());
        if second != self.play.chip_second {
            self.play.chip_second = second;
            self.redeclare.dirty = true;
        }
        if !play.state().is_live() {
            if let Some(layout) = self.play.restore.take() {
                if let Err(e) = self.panels.load_layout(&layout) {
                    self.shared.report(Diagnostic::of(&e, None));
                }
                self.redeclare.dirty = true;
            }
            self.give_scene_back();
        }
    }

    /// A run ended: the layout is what it was before the run brought the Game panel to the front;
    /// one the person changed meanwhile only loses the Game tab the run opened.
    fn give_scene_back(&mut self) {
        let Some((before, after)) = self.play.before.take() else {
            return;
        };
        self.redeclare.dirty = true;
        let now = self.panels.layout_text();
        if now == before {
            return;
        }
        let given = self.panels.give_back(&before, &after, game::ID);
        if let Err(e) = given {
            self.shared.report(Diagnostic::of(&e, None));
        }
        self.panels.focus(crate::viewport::panel::ID);
        // A layout saved during the run has the tab; one never saved stays the built-in one.
        let root = self.shared.project.as_ref().and_then(|p| p.root());
        if root.is_some_and(|r| r.join(super::LAYOUT_FILE).exists()) {
            self.keep_layout();
        }
    }

    /// Asks the run for frames of the Game panel's picture size (physical pixels), after a
    /// layout; for none while the picture is not shown.
    pub(super) fn ask_game_size(&mut self, tree: &UiTree) {
        if let Some(r) = self.game_rect(tree) {
            let size = (
                u32::try_from(r.w).unwrap_or(0),
                u32::try_from(r.h).unwrap_or(0),
            );
            self.shared.play_op(|p| p.game_mut().set_size(size));
        } else {
            self.shared.play_op(|p| p.game_mut().hide());
        }
    }

    /// The window is minimised, or shown again.
    pub fn set_minimised(&mut self, on: bool) {
        self.shared.play_op(|p| p.game_mut().set_minimised(on));
    }

    /// The rectangle of the Game panel's picture in physical pixels of `tree`, when a project is
    /// open and the panel is shown in front.
    #[must_use]
    pub fn game_rect(&self, tree: &UiTree) -> Option<PhysRect> {
        self.shared.project.as_ref()?;
        let content = Self::panels_content(tree, game::ID)?;
        shown_rect(tree, game::view_node(tree, content)?)
    }

    /// The Game panel's picture and the run's last frame, when both exist.
    #[must_use]
    pub fn game_picture(&self, tree: &UiTree) -> Option<(PhysRect, &Frame)> {
        let rect = self.game_rect(tree)?;
        Some((rect, self.shared.play.game().frame()?))
    }

    /// The interface `surface` with the run's last frame under the Game panel's picture (top
    /// left, clipped to it) and the play frame, when the panel is shown in front: the
    /// screenshot's and the tests' path, the window's is the GPU layer.
    #[must_use]
    pub fn game_composed(&self, surface: &Surface, tree: &UiTree) -> Option<Surface> {
        let rect = self.game_rect(tree)?;
        let Some(f) = self.shared.play.game().frame() else {
            // No frame yet: no hole, the panel's background with the play frame.
            let mut out = surface.clone();
            if let Some(frame) = self.play_frame() {
                let bounds = out.bounds();
                let keep = composite::overlay_rects(tree);
                composite::paint_frame(&mut out, rect, frame, &keep, bounds);
            }
            return Some(out);
        };
        let mut out = composite::ui_image_framed(surface, tree, rect, self.play_frame());
        composite::under(&mut out, rect, &f.pixels, f.width, f.height);
        Some(out)
    }

    /// Whether the game has the keyboard and mouse (a click in the Game panel, until `Shift+F1`
    /// or the end of the run).
    #[must_use]
    pub fn game_has_input(&self) -> bool {
        self.play.capture
    }

    /// Whether the window reads the controllers: only while a run's game has the input, so a
    /// Studio with nothing playing polls none (L-studio-124).
    #[must_use]
    pub fn reads_pads(&self) -> bool {
        let live = matches!(
            self.shared.play.state(),
            PlayState::Running | PlayState::Paused
        );
        self.play.capture && live
    }

    /// Notes what the game is told of a controller axis, so it is brought back to rest when the
    /// input goes back.
    fn note_axis(&mut self, input: &ViewInput) {
        match input {
            ViewInput::PadAxis { id, axis, value } => {
                self.play.moved.retain(|m| *m != (*id, *axis));
                if value.abs() > 0.0 {
                    self.play.moved.push((*id, *axis));
                }
            }
            ViewInput::PadOff(id) => self.play.moved.retain(|(pad, _)| pad != id),
            _ => {}
        }
    }

    /// The Game panel's picture while it can take the input: a Game run running or paused, its
    /// frames read, the panel in front.
    fn capture_rect(&self, tree: &UiTree) -> Option<PhysRect> {
        let play = &self.shared.play;
        let live = matches!(play.state(), PlayState::Running | PlayState::Paused);
        if !live || !play.game().attached() {
            return None;
        }
        self.game_rect(tree)
    }

    /// Gives the input back to the Studio: the game is told it lost the focus, so it releases
    /// what it held.
    fn release_game(&mut self) {
        self.play.capture = false;
        self.play.held.clear();
        self.redeclare.dirty = true;
        let moved = std::mem::take(&mut self.play.moved);
        self.shared.play_op(|p| {
            let game = p.game_mut();
            game.input(ViewInput::Focus(false));
            // The focus lets go of the buttons; the axes come back to rest here.
            for (id, axis) in moved {
                game.input(ViewInput::PadAxis {
                    id,
                    axis,
                    value: 0.0,
                });
            }
        });
    }

    /// Gives the input back to the Studio when the game has it.
    pub(super) fn give_input_back(&mut self) {
        if self.play.capture {
            self.release_game();
        }
    }

    /// The session's look at a frame's window events (studio-ux-v2 3.2, PT-4): a left press on
    /// the Game panel's picture (not on a menu over it) gives the game the input; while it has
    /// it, every event goes to the run (the pointer in frame pixels) except the window's own,
    /// `Shift+F5` and `F6`, which stay the Studio's, and the modifiers, which go to both;
    /// `Shift+F1` gives the input back. The pointer always reaches the Studio's own controls: off
    /// the picture, with no button the game holds, its moves go to both, its wheel is the
    /// Studio's and a press takes the input back and lands where it was made. Returns the events
    /// the interface gets (`None`: all).
    pub fn game_input(
        &mut self,
        tree: &UiTree,
        events: &[PlatformEvent],
    ) -> Option<Vec<PlatformEvent>> {
        let rect = self.capture_rect(tree);
        if self.play.capture && rect.is_none() {
            self.release_game();
        }
        let Some(rect) = rect else {
            self.track(events);
            return None;
        };
        let mut kept: Option<Vec<PlatformEvent>> = None;
        for (i, event) in events.iter().enumerate() {
            let before = self.play.shift;
            self.track(std::slice::from_ref(event));
            if !self.play.capture {
                let press = matches!(
                    event,
                    PlatformEvent::MouseButton {
                        button: MouseButton::Left,
                        state: ButtonState::Pressed,
                    }
                );
                let pointer = self.play.pointer;
                if press && Self::over_picture(tree, rect, pointer) {
                    self.play.capture = true;
                    self.play.held = vec![MouseButton::Left];
                    self.play.outside = false;
                    self.redeclare.dirty = true;
                    self.panels.focus(game::ID);
                    let game = self.shared.play.game_mut();
                    game.input(ViewInput::Focus(true));
                    game.input(Self::in_frame(rect, pointer));
                    game.input(ViewInput::Button {
                        button: MouseButton::Left,
                        state: ButtonState::Pressed,
                    });
                    kept.get_or_insert_with(|| events[..i].to_vec());
                } else if let Some(k) = kept.as_mut() {
                    k.push(event.clone());
                }
                continue;
            }
            let k = kept.get_or_insert_with(|| events[..i].to_vec());
            let pointer = self.play.pointer;
            let off = self.play.held.is_empty() && !Self::over_picture(tree, rect, pointer);
            let to = match event {
                // A press on the Studio's own controls takes the input back; the interface last
                // saw the pointer where it was over them.
                PlatformEvent::MouseButton {
                    state: ButtonState::Pressed,
                    ..
                } if off => {
                    k.push(PlatformEvent::MouseMove {
                        x: pointer.0,
                        y: pointer.1,
                    });
                    k.push(event.clone());
                    self.release_game();
                    continue;
                }
                PlatformEvent::MouseMove { .. } => {
                    let was = std::mem::replace(&mut self.play.outside, off);
                    // The first move back over the picture too, so nothing stays hovered.
                    if off || was {
                        Route::Both
                    } else {
                        Route::Game
                    }
                }
                PlatformEvent::Scroll { .. } if off => Route::Studio,
                other => route(other, before),
            };
            if let PlatformEvent::MouseButton { button, state } = event {
                self.play.held.retain(|b| b != button);
                if *state == ButtonState::Pressed {
                    self.play.held.push(*button);
                }
            }
            if matches!(to, Route::Studio | Route::Both) {
                k.push(event.clone());
            }
            if matches!(to, Route::Game | Route::Both) {
                let input = match event {
                    PlatformEvent::MouseMove { .. } => {
                        Some(Self::in_frame(rect, self.play.pointer))
                    }
                    other => ViewInput::from_event(other),
                };
                if let Some(input) = input {
                    self.note_axis(&input);
                    self.shared.play_op(|p| p.game_mut().input(input));
                }
            }
            // The window losing the focus gives the input back too.
            if to == Route::Release || *event == PlatformEvent::FocusLost {
                self.release_game();
            }
        }
        kept
    }

    /// Whether the pointer at `at` (window pixels) is over the picture in `rect`, not over a menu
    /// or a popup above it.
    fn over_picture(tree: &UiTree, rect: PhysRect, at: (f64, f64)) -> bool {
        let mut over = composite::overlay_rects(tree).into_iter();
        inside(rect, at) && !over.any(|r| inside(r, at))
    }

    /// The pointer at `at` (window pixels) as a move in pixels of the frame, which is drawn from
    /// the picture's top-left corner.
    fn in_frame(rect: PhysRect, at: (f64, f64)) -> ViewInput {
        ViewInput::Move {
            x: at.0 - f64::from(rect.x),
            y: at.1 - f64::from(rect.y),
        }
    }

    /// Follows the pointer and Shift through `events`.
    fn track(&mut self, events: &[PlatformEvent]) {
        for event in events {
            match event {
                PlatformEvent::MouseMove { x, y } => self.play.pointer = (*x, *y),
                PlatformEvent::Key {
                    key: Key::Shift,
                    state,
                    ..
                } => self.play.shift = *state == ButtonState::Pressed,
                PlatformEvent::FocusLost => self.play.shift = false,
                _ => {}
            }
        }
    }

    /// Moves with every new frame of the run (the window uploads a frame once).
    #[must_use]
    pub fn game_generation(&self) -> u64 {
        self.shared.play.game().generation()
    }

    /// The play frame around the picture while a run is live: solid, dashed while paused; in
    /// the focus colour while the game has the keyboard and mouse.
    #[must_use]
    pub fn play_frame(&self) -> Option<PlayFrame> {
        let state = self.shared.play.state();
        if !state.is_live() {
            return None;
        }
        let role = if self.play.capture {
            ColorRole::FocusRing
        } else {
            ColorRole::PlayFrame
        };
        let c = self.look.color(role);
        Some(PlayFrame {
            color: [c.r, c.g, c.b, 255],
            dashed: state == PlayState::Paused,
        })
    }
}
