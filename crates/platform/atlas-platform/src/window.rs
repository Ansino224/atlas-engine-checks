//! The real window backend (feature `window`): the only place that names the windowing library.

use std::sync::Arc;
use std::time::Instant;

use atlas_core::{err, Result};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{DeviceEvent, DeviceId, ElementState, Ime, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use winit::window::{
    CursorGrabMode, CursorIcon, Window as NativeWindow, WindowAttributes, WindowId,
};

use crate::errors::{EVENT_LOOP_FAILED, WINDOW_FAILED};
use crate::{
    App, ButtonState, Capabilities, CursorShape, Demand, Flow, FrameDriver, FramePacer, Key,
    MouseButton, NextFrame, PlatformEvent, SystemClock,
};

/// Pixels that count as one scrolled line when a device reports pixel deltas (trackpads).
// tunable: input.scroll_pixels_per_line (planned)
const PIXELS_PER_LINE: f64 = 40.0;

/// How long the loop waits for a redraw it asked for before it asks again.
const REDRAW_WAIT: std::time::Duration = std::time::Duration::from_millis(100); // fixed: far above a redraw that comes at once

/// How the swapchain presents frames; applied when a surface is created by the graphics layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VsyncMode {
    /// Present as fast as possible (may tear).
    Off,
    /// Wait for the display refresh.
    On,
    /// Wait for the refresh, but tear instead of stalling when a frame is late.
    Adaptive,
    /// Wait for the refresh without blocking the renderer (newest frame wins).
    Mailbox,
}

/// How to open the window.
#[derive(Clone, Debug)]
pub struct WindowConfig {
    /// Window title.
    pub title: String,
    /// Initial size in logical pixels.
    pub size: (u32, u32),
    /// Whether the user can resize the window.
    pub resizable: bool,
    /// Frame cap in frames per second; `None` runs uncapped.
    pub target_fps: Option<f64>,
    /// Presentation mode requested from the graphics layer.
    pub vsync: VsyncMode,
    /// Whether the window is shown. A hidden window still owns a swapchain and gets frames.
    pub visible: bool,
    /// Whether the window takes the focus when it is shown.
    pub active: bool,
    /// Initial position of the window in physical pixels; `None` lets the system choose.
    pub position: Option<(i32, i32)>,
}

impl WindowConfig {
    /// The same configuration with a window that is never shown and never takes the focus.
    #[must_use]
    pub fn hidden(self) -> Self {
        Self {
            visible: false,
            active: false,
            ..self
        }
    }
}

/// The attributes the windowing library gets for a configuration.
fn attributes(config: &WindowConfig) -> WindowAttributes {
    let mut attributes = WindowAttributes::default()
        .with_title(config.title.clone())
        .with_inner_size(LogicalSize::new(config.size.0, config.size.1))
        .with_resizable(config.resizable)
        .with_visible(config.visible)
        .with_active(config.active);
    if let Some((x, y)) = config.position {
        attributes = attributes.with_position(PhysicalPosition::new(x, y));
    }
    attributes
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            title: "Atlas".to_owned(),
            size: (1280, 720),
            resizable: true,
            target_fps: None,
            vsync: VsyncMode::On,
            visible: true,
            active: true,
            position: None,
        }
    }
}

/// A window. Cheap to clone; it hands its native handles to the graphics layer.
#[derive(Clone)]
pub struct Window {
    native: Arc<NativeWindow>,
    waker: Waker,
}

/// Ends the rest of a window's loop from any thread ([`NextFrame::After`]): the loop runs a frame
/// soon. Cheap to clone; after the loop ended it does nothing.
#[derive(Clone, Debug)]
pub struct Waker(EventLoopProxy<()>);

impl Waker {
    /// Asks for a frame.
    pub fn wake(&self) {
        // A loop that ended has nothing to wake.
        let _ = self.0.send_event(());
    }
}

impl Window {
    /// Returns the drawable size in physical pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        let size = self.native.inner_size();
        (size.width, size.height)
    }

    /// Wakes this window's loop from any thread.
    #[must_use]
    pub fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// Returns the display scale factor.
    #[must_use]
    pub fn scale_factor(&self) -> f64 {
        self.native.scale_factor()
    }

    /// Asks for a new drawable size in physical pixels. The system may refuse or adjust it; the
    /// size that results arrives as a `Resized` event.
    pub fn request_size(&self, width: u32, height: u32) {
        let _ = self
            .native
            .request_inner_size(winit::dpi::PhysicalSize::new(width, height));
    }

    /// Minimises or restores the window. A minimised window reports a zero size.
    pub fn set_minimized(&self, minimized: bool) {
        self.native.set_minimized(minimized);
    }

    /// Shows the mouse pointer as `shape` while it is over the window.
    pub fn set_cursor(&self, shape: CursorShape) {
        self.native.set_cursor(cursor_icon(shape));
    }

    /// Hides the pointer and holds it where it is (its motion still arrives as
    /// [`PlatformEvent::MouseDelta`]), or shows it and lets it go. Gives whether it is held: a
    /// system that can neither hold it nor keep it in the window leaves it shown and free.
    pub fn hold_pointer(&self, hold: bool) -> bool {
        let grab = |mode| self.native.set_cursor_grab(mode).is_ok();
        let caught = hold && (grab(CursorGrabMode::Locked) || grab(CursorGrabMode::Confined));
        if !caught {
            grab(CursorGrabMode::None);
        }
        self.native.set_cursor_visible(!caught);
        caught
    }

    /// Changes the title.
    pub fn set_title(&self, title: &str) {
        self.native.set_title(title);
    }
}

impl std::fmt::Debug for Window {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Window")
            .field("size", &self.size())
            .finish()
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, HandleError> {
        self.native.window_handle()
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> std::result::Result<DisplayHandle<'_>, HandleError> {
        self.native.display_handle()
    }
}

/// What this backend supports.
#[must_use]
pub fn capabilities() -> Capabilities {
    Capabilities::WINDOWS
        | Capabilities::MULTI_WINDOW
        | Capabilities::CLIPBOARD
        | Capabilities::IME
        | Capabilities::RAW_MOUSE
        | Capabilities::HIGH_DPI
}

/// An app that also needs the window itself (to create a graphics surface, for example).
pub trait WindowApp: App {
    /// Called once, when the window exists and before the first frame.
    fn window_ready(&mut self, window: &Window);

    /// After each frame: when the next one runs. A game answers [`NextFrame::Now`].
    fn next_frame(&mut self) -> NextFrame;
}

/// Opens a window and runs the app until it asks to exit or the window is closed by the app.
///
/// Frames run on redraw requests, paced by [`WindowConfig::target_fps`], when the app asks for one
/// ([`WindowApp::next_frame`]), an event arrives or a [`Waker`] wakes the loop; between them the
/// thread sleeps. A minimised window reports a zero size; apps should skip rendering then.
///
/// # Errors
/// `ATL-PLATFORM-0001` if the event loop cannot be created or fails, `ATL-PLATFORM-0002` if the
/// window cannot be created.
pub fn run_window<A: WindowApp>(config: &WindowConfig, app: A) -> Result<()> {
    let event_loop = EventLoop::new().map_err(|e| err!(EVENT_LOOP_FAILED, reason = e))?;
    let mut runner = Runner {
        config: config.clone(),
        app,
        window: None,
        driver: FrameDriver::new((0, 0), 1.0),
        pacer: FramePacer::new(SystemClock::new(), config.target_fps),
        demand: Demand::default(),
        waker: Waker(event_loop.create_proxy()),
        failure: None,
        // Controllers are optional: a machine whose controller service cannot be opened
        // simply has none.
        #[cfg(feature = "gamepad")]
        pads: crate::GamepadBackend::new().ok(),
    };
    event_loop
        .run_app(&mut runner)
        .map_err(|e| err!(EVENT_LOOP_FAILED, reason = e))?;
    match runner.failure {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

struct Runner<A: WindowApp> {
    config: WindowConfig,
    app: A,
    window: Option<Window>,
    driver: FrameDriver,
    pacer: FramePacer<SystemClock>,
    demand: Demand,
    waker: Waker,
    failure: Option<atlas_core::AtlasError>,
    #[cfg(feature = "gamepad")]
    pads: Option<crate::GamepadBackend>,
}

impl<A: WindowApp> Runner<A> {
    fn create_window(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let native = event_loop
            .create_window(attributes(&self.config))
            .map_err(|e| err!(WINDOW_FAILED, reason = e))?;
        let window = Window {
            native: Arc::new(native),
            waker: self.waker.clone(),
        };
        let (width, height) = window.size();
        self.driver.push(PlatformEvent::Resized { width, height });
        self.driver
            .push(PlatformEvent::ScaleChanged(window.scale_factor()));
        self.app.window_ready(&window);
        self.window = Some(window);
        Ok(())
    }

    fn run_frame(&mut self, event_loop: &ActiveEventLoop) {
        let delta = self.pacer.wait();
        if self.driver.step(&mut self.app, delta) == Flow::Exit {
            event_loop.exit();
        }
        self.demand.ran(Instant::now(), self.app.next_frame());
    }

    /// The system sends no redraw requests to a window that is not shown or is minimised: its
    /// frames are driven from the loop itself.
    fn driven(&self) -> bool {
        let (w, h) = self.driver.size();
        !self.config.visible || w == 0 || h == 0
    }

    /// The thread sleeps until the demand's end, or the next event or wake.
    fn flow(&self) -> ControlFlow {
        self.demand
            .until()
            .map_or(ControlFlow::Poll, ControlFlow::WaitUntil)
    }
}

impl<A: WindowApp> ApplicationHandler for Runner<A> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            if let Err(error) = self.create_window(event_loop) {
                self.failure = Some(error);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => self.run_frame(event_loop),
            other => {
                for translated in translate(&other) {
                    self.driver.push(translated);
                }
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, (): ()) {
        self.demand.wake();
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            self.driver.push(PlatformEvent::MouseDelta { dx, dy });
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(feature = "gamepad")]
        if let Some(pads) = &mut self.pads {
            let mut events = Vec::new();
            pads.poll(&mut events);
            for event in events {
                self.driver.push(event);
            }
        }
        if self.window.is_none() {
            return;
        }
        if self.demand.due(Instant::now(), self.driver.has_events()) {
            if self.driven() {
                self.run_frame(event_loop);
            } else if let Some(window) = &self.window {
                window.native.request_redraw();
                // The frame comes with the redraw, asked for once.
                event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + REDRAW_WAIT));
                return;
            }
        }
        event_loop.set_control_flow(self.flow());
    }
}

/// Converts one window event into zero or more platform events.
fn translate(event: &WindowEvent) -> Vec<PlatformEvent> {
    match event {
        WindowEvent::CloseRequested => vec![PlatformEvent::CloseRequested],
        WindowEvent::Focused(true) => vec![PlatformEvent::FocusGained],
        WindowEvent::Focused(false) => vec![PlatformEvent::FocusLost],
        WindowEvent::Resized(size) => vec![PlatformEvent::Resized {
            width: size.width,
            height: size.height,
        }],
        WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
            vec![PlatformEvent::ScaleChanged(*scale_factor)]
        }
        WindowEvent::CursorMoved { position, .. } => vec![PlatformEvent::MouseMove {
            x: position.x,
            y: position.y,
        }],
        WindowEvent::MouseInput { state, button, .. } => vec![PlatformEvent::MouseButton {
            button: map_mouse_button(*button),
            state: map_state(*state),
        }],
        WindowEvent::MouseWheel { delta, .. } => {
            let (dx, dy) = scroll_lines(delta);
            vec![PlatformEvent::Scroll { dx, dy }]
        }
        WindowEvent::Ime(Ime::Commit(text)) => vec![PlatformEvent::Text(text.clone())],
        WindowEvent::KeyboardInput { event, .. } => {
            let mut out = vec![PlatformEvent::Key {
                key: map_physical_key(event.physical_key),
                state: map_state(event.state),
                repeat: event.repeat,
            }];
            if event.state == ElementState::Pressed {
                if let Some(text) = &event.text {
                    out.push(PlatformEvent::Text(text.to_string()));
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// The windowing library's name of a pointer shape.
fn cursor_icon(shape: CursorShape) -> CursorIcon {
    match shape {
        CursorShape::Default => CursorIcon::Default,
        CursorShape::Pointer => CursorIcon::Pointer,
        CursorShape::Text => CursorIcon::Text,
        CursorShape::Move => CursorIcon::Move,
        CursorShape::ResizeColumn => CursorIcon::ColResize,
        CursorShape::ResizeRow => CursorIcon::RowResize,
    }
}

fn map_state(state: ElementState) -> ButtonState {
    match state {
        ElementState::Pressed => ButtonState::Pressed,
        ElementState::Released => ButtonState::Released,
    }
}

fn map_mouse_button(button: winit::event::MouseButton) -> MouseButton {
    match button {
        winit::event::MouseButton::Left => MouseButton::Left,
        winit::event::MouseButton::Right => MouseButton::Right,
        winit::event::MouseButton::Middle => MouseButton::Middle,
        winit::event::MouseButton::Back => MouseButton::Back,
        winit::event::MouseButton::Forward => MouseButton::Forward,
        winit::event::MouseButton::Other(code) => MouseButton::Other(code),
    }
}

fn scroll_lines(delta: &MouseScrollDelta) -> (f64, f64) {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => (f64::from(*x), f64::from(*y)),
        MouseScrollDelta::PixelDelta(p) => (p.x / PIXELS_PER_LINE, p.y / PIXELS_PER_LINE),
    }
}

fn map_physical_key(key: PhysicalKey) -> Key {
    match key {
        PhysicalKey::Code(code) => map_key_code(code),
        PhysicalKey::Unidentified(_) => Key::Other(0),
    }
}

/// Maps a physical key position to an Atlas key; unknown keys get a stable code derived from
/// their name so they can still be bound.
fn map_key_code(code: KeyCode) -> Key {
    use KeyCode as K;
    let letter = |c: char| Key::Char(c);
    match code {
        K::KeyA => letter('A'),
        K::KeyB => letter('B'),
        K::KeyC => letter('C'),
        K::KeyD => letter('D'),
        K::KeyE => letter('E'),
        K::KeyF => letter('F'),
        K::KeyG => letter('G'),
        K::KeyH => letter('H'),
        K::KeyI => letter('I'),
        K::KeyJ => letter('J'),
        K::KeyK => letter('K'),
        K::KeyL => letter('L'),
        K::KeyM => letter('M'),
        K::KeyN => letter('N'),
        K::KeyO => letter('O'),
        K::KeyP => letter('P'),
        K::KeyQ => letter('Q'),
        K::KeyR => letter('R'),
        K::KeyS => letter('S'),
        K::KeyT => letter('T'),
        K::KeyU => letter('U'),
        K::KeyV => letter('V'),
        K::KeyW => letter('W'),
        K::KeyX => letter('X'),
        K::KeyY => letter('Y'),
        K::KeyZ => letter('Z'),
        K::Digit0 => letter('0'),
        K::Digit1 => letter('1'),
        K::Digit2 => letter('2'),
        K::Digit3 => letter('3'),
        K::Digit4 => letter('4'),
        K::Digit5 => letter('5'),
        K::Digit6 => letter('6'),
        K::Digit7 => letter('7'),
        K::Digit8 => letter('8'),
        K::Digit9 => letter('9'),
        K::Space => Key::Space,
        K::Enter | K::NumpadEnter => Key::Enter,
        K::Escape => Key::Escape,
        K::Tab => Key::Tab,
        K::Backspace => Key::Backspace,
        K::Delete => Key::Delete,
        K::Insert => Key::Insert,
        K::Home => Key::Home,
        K::End => Key::End,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        K::ArrowLeft => Key::Left,
        K::ArrowRight => Key::Right,
        K::ArrowUp => Key::Up,
        K::ArrowDown => Key::Down,
        K::ShiftLeft | K::ShiftRight => Key::Shift,
        K::ControlLeft | K::ControlRight => Key::Control,
        K::AltLeft | K::AltRight => Key::Alt,
        K::SuperLeft | K::SuperRight => Key::Super,
        K::F1 => Key::F(1),
        K::F2 => Key::F(2),
        K::F3 => Key::F(3),
        K::F4 => Key::F(4),
        K::F5 => Key::F(5),
        K::F6 => Key::F(6),
        K::F7 => Key::F(7),
        K::F8 => Key::F(8),
        K::F9 => Key::F(9),
        K::F10 => Key::F(10),
        K::F11 => Key::F(11),
        K::F12 => Key::F(12),
        other => Key::named(&format!("{other:?}")),
    }
}

#[cfg(test)]
#[path = "window_attr_tests.rs"]
mod attr_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_and_named_keys_map_to_atlas_keys() {
        assert_eq!(map_key_code(KeyCode::KeyA), Key::Char('A'));
        assert_eq!(map_key_code(KeyCode::Digit7), Key::Char('7'));
        assert_eq!(map_key_code(KeyCode::Space), Key::Space);
        assert_eq!(map_key_code(KeyCode::ArrowLeft), Key::Left);
        assert_eq!(map_key_code(KeyCode::F5), Key::F(5));
        assert_eq!(
            map_key_code(KeyCode::ShiftLeft),
            map_key_code(KeyCode::ShiftRight)
        );
        assert_eq!(
            map_key_code(KeyCode::Enter),
            map_key_code(KeyCode::NumpadEnter)
        );
    }

    #[test]
    fn unknown_keys_get_stable_distinct_codes() {
        let a = map_key_code(KeyCode::AudioVolumeUp);
        let b = map_key_code(KeyCode::AudioVolumeDown);
        assert!(matches!(a, Key::Other(_)) && matches!(b, Key::Other(_)));
        assert_ne!(a, b);
        assert_eq!(a, map_key_code(KeyCode::AudioVolumeUp));
        // A key without its own variant is found again by its name.
        assert_eq!(a, Key::named("AudioVolumeUp"));
        assert_eq!(map_key_code(KeyCode::Period), Key::named("Period"));
        assert_eq!(map_key_code(KeyCode::Numpad7), Key::named("Numpad7"));
    }

    #[test]
    fn pointer_shapes_map_one_to_one() {
        let all = [
            (CursorShape::Default, CursorIcon::Default),
            (CursorShape::Pointer, CursorIcon::Pointer),
            (CursorShape::Text, CursorIcon::Text),
            (CursorShape::Move, CursorIcon::Move),
            (CursorShape::ResizeColumn, CursorIcon::ColResize),
            (CursorShape::ResizeRow, CursorIcon::RowResize),
        ];
        for (shape, icon) in all {
            assert_eq!(cursor_icon(shape), icon);
        }
    }

    #[test]
    fn mouse_buttons_map_one_to_one() {
        use winit::event::MouseButton as M;
        assert_eq!(map_mouse_button(M::Left), MouseButton::Left);
        assert_eq!(map_mouse_button(M::Forward), MouseButton::Forward);
        assert_eq!(map_mouse_button(M::Other(9)), MouseButton::Other(9));
    }

    #[test]
    fn line_deltas_pass_through_and_pixel_deltas_become_lines() {
        assert_eq!(
            scroll_lines(&MouseScrollDelta::LineDelta(1.0, -2.0)),
            (1.0, -2.0)
        );
        let pixels = MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(80.0, -40.0));
        assert_eq!(scroll_lines(&pixels), (2.0, -1.0));
    }

    #[test]
    fn window_level_events_translate() {
        assert_eq!(
            translate(&WindowEvent::CloseRequested),
            vec![PlatformEvent::CloseRequested]
        );
        assert_eq!(
            translate(&WindowEvent::Focused(false)),
            vec![PlatformEvent::FocusLost]
        );
        assert_eq!(
            translate(&WindowEvent::Resized(winit::dpi::PhysicalSize::new(
                640, 480
            ))),
            vec![PlatformEvent::Resized {
                width: 640,
                height: 480
            }]
        );
        assert!(translate(&WindowEvent::Destroyed).is_empty());
    }

    #[test]
    fn this_backend_reports_window_capabilities() {
        let caps = capabilities();
        assert!(caps.contains(Capabilities::WINDOWS | Capabilities::RAW_MOUSE));
        assert!(!caps.contains(Capabilities::TOUCH));
    }
}
