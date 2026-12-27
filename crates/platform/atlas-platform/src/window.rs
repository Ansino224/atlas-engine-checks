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

mod mode;
mod monitors;
mod resize;

use mode::FrameCap;
pub use resize::ResizeCount;
use resize::{LiveResize, SharedCount};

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
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent switches of the native window, one per windowing attribute"
)]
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
    /// Whether the window has a taskbar button (Windows; elsewhere it changes nothing).
    pub taskbar: bool,
    /// The icon of the window and its taskbar button; `None` leaves the system's own.
    pub icon: Option<WindowIcon>,
    /// Whether the window opens hidden and its app shows it with [`Window::set_visible`] (a
    /// game, once its first picture is drawn, so no empty window is ever seen: L-runtime-58).
    /// Only a `visible` window is ever shown, so [`Self::hidden`] still wins.
    pub shown_by_app: bool,
}

/// A square picture of an icon: RGBA bytes, row by row, `side` by `side` pixels.
#[derive(Clone, PartialEq, Eq)]
pub struct IconPicture {
    side: u32,
    rgba: Vec<u8>,
}

impl IconPicture {
    /// The picture of `side` by `side` pixels in `rgba`.
    ///
    /// # Errors
    /// `ATL-PLATFORM-0002` when `side` is 0 or `rgba` does not hold `side * side` pixels.
    pub fn new(side: u32, rgba: Vec<u8>) -> Result<Self> {
        let pixels = u64::from(side) * u64::from(side);
        if side == 0 || rgba.len() as u64 != pixels * 4 {
            return Err(err!(
                WINDOW_FAILED,
                reason = format!(
                    "an icon picture of side {side} holds {} bytes, not {}",
                    pixels * 4,
                    rgba.len()
                )
            ));
        }
        Ok(Self { side, rgba })
    }

    /// The side in pixels.
    #[must_use]
    pub fn side(&self) -> u32 {
        self.side
    }

    /// The RGBA bytes, row by row.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

impl std::fmt::Debug for IconPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IconPicture")
            .field("side", &self.side)
            .finish_non_exhaustive()
    }
}

/// The icon of a window: the small picture of its title bar and the large one of its taskbar
/// button (Windows; elsewhere the small one is used).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowIcon {
    /// The picture of the title bar, [`WindowIcon::SMALL`] pixels wide.
    pub small: IconPicture,
    /// The picture of the taskbar button, [`WindowIcon::LARGE`] pixels wide.
    pub large: IconPicture,
}

impl WindowIcon {
    /// The side of the small picture.
    pub const SMALL: u32 = 32; // fixed: the title bar icon at up to 200 percent scale
    /// The side of the large picture.
    pub const LARGE: u32 = 256; // fixed: the largest icon the taskbar and Alt+Tab show
}

/// Where a hidden window is placed: outside every monitor, so even a window the system shows
/// for a moment is never seen.
pub const OFF_SCREEN: (i32, i32) = (-32000, -32000); // fixed: the coordinate Windows itself gives minimised windows

/// The variable the test tooling sets (`atlas-ci`, `scripts/res.py`): with the value `1` every
/// window the process opens is the hidden one ([`WindowConfig::hidden`]). Test tooling only: a
/// project build or an exported game never sets it.
pub const HEADLESS_WINDOWS_VAR: &str = "ATLAS_HEADLESS_WINDOWS";

impl WindowConfig {
    /// The same configuration with a window that is never shown, never takes the focus, sits
    /// outside every monitor and has no taskbar button.
    #[must_use]
    pub fn hidden(self) -> Self {
        Self {
            visible: false,
            active: false,
            position: Some(OFF_SCREEN),
            taskbar: false,
            ..self
        }
    }

    /// The configuration an automated run gets: [`Self::hidden`] when `headless` (the value of
    /// [`HEADLESS_WINDOWS_VAR`]) is `1`, otherwise unchanged.
    #[must_use]
    pub fn automated(self, headless: Option<&std::ffi::OsStr>) -> Self {
        if headless == Some(std::ffi::OsStr::new("1")) {
            self.hidden()
        } else {
            self
        }
    }
}

/// The attributes the windowing library gets for a configuration.
fn attributes(config: &WindowConfig) -> WindowAttributes {
    let mut attributes = WindowAttributes::default()
        .with_title(config.title.clone())
        .with_inner_size(LogicalSize::new(config.size.0, config.size.1))
        .with_resizable(config.resizable)
        .with_visible(config.visible && !config.shown_by_app)
        .with_active(config.active);
    if let Some((x, y)) = config.position {
        attributes = attributes.with_position(PhysicalPosition::new(x, y));
    }
    if let Some(icon) = &config.icon {
        attributes = attributes.with_window_icon(native_icon(&icon.small));
    }
    #[cfg(windows)]
    {
        use winit::platform::windows::WindowAttributesExtWindows;
        attributes = attributes.with_skip_taskbar(!config.taskbar);
        if let Some(icon) = &config.icon {
            attributes = attributes.with_taskbar_icon(native_icon(&icon.large));
        }
    }
    attributes
}

/// Sets the title of a just-made window again when it shows an icon in the taskbar. On Windows
/// the windowing library adds the taskbar button before it sends the icon, and the taskbar reads
/// the icon again only when it redraws the button, which a title change does; a window whose
/// title never changes (the Studio's start screen) kept the system's icon (owner bug, 2026-12-05).
fn refresh_taskbar_button(config: &WindowConfig, set_title: impl FnOnce(&str)) {
    if config.icon.is_some() && config.taskbar && config.visible && !config.shown_by_app {
        set_title(&config.title);
    }
}

/// The windowing library's icon of a picture. An [`IconPicture`] is always of the right size, so
/// the library refuses none.
fn native_icon(picture: &IconPicture) -> Option<winit::window::Icon> {
    winit::window::Icon::from_rgba(picture.rgba.clone(), picture.side, picture.side).ok()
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
            taskbar: true,
            icon: None,
            shown_by_app: false,
        }
    }
}

/// Whether the window of `config` may be shown: a window configured hidden (an automated run)
/// stays hidden whatever its app asks.
fn may_show(config: &WindowConfig) -> bool {
    config.visible
}

/// Whether the loop drives a window's frames itself: the system sends no redraw requests to a
/// window that is not shown or has no area (minimised).
fn driven(shown: bool, (width, height): (u32, u32)) -> bool {
    !shown || width == 0 || height == 0
}

/// A window. Cheap to clone; it hands its native handles to the graphics layer.
#[derive(Clone)]
pub struct Window {
    native: Arc<NativeWindow>,
    waker: Waker,
    /// Whether [`Window::set_visible`] may show it ([`may_show`]).
    may_show: bool,
    /// The window shows an icon in the taskbar: its button is redrawn when it shows.
    retitle: bool,
    cap: FrameCap,
    resizes: SharedCount,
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

    /// Shows or hides the window. A window configured hidden (an automated run,
    /// [`WindowConfig::hidden`]) is never shown. A shown window with an icon in the taskbar has
    /// its title set again, as when it is made ([`refresh_taskbar_button`]).
    pub fn set_visible(&self, visible: bool) {
        if visible && !self.may_show {
            return;
        }
        self.native.set_visible(visible);
        if visible && self.retitle {
            self.native.set_title(&self.native.title());
        }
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

    /// Whether the loop reads the controllers now (with the feature `gamepad`). A game always does;
    /// the Studio only while the game it shows has the input (L-studio-124). The controllers are
    /// opened when it becomes `true` and closed when it becomes `false`, so a window that reads
    /// none polls nothing.
    fn reads_pads(&self) -> bool {
        true
    }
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
    // An automated run (test tooling) gets the hidden window whatever the caller asked for.
    let config = &config
        .clone()
        .automated(std::env::var_os(HEADLESS_WINDOWS_VAR).as_deref());
    let event_loop = EventLoop::new().map_err(|e| err!(EVENT_LOOP_FAILED, reason = e))?;
    let mut runner = Runner {
        config: config.clone(),
        app,
        window: None,
        driver: FrameDriver::new((0, 0), 1.0),
        pacer: FramePacer::new(SystemClock::new(), config.target_fps),
        cap: FrameCap::of(config.target_fps),
        demand: Demand::default(),
        resize: LiveResize::default(),
        waker: Waker(event_loop.create_proxy()),
        failure: None,
        #[cfg(feature = "gamepad")]
        pads: None,
        #[cfg(feature = "gamepad")]
        pads_open: false,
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
    /// The frame cap, which the window changes ([`Window::set_target_fps`]).
    cap: FrameCap,
    demand: Demand,
    resize: LiveResize,
    waker: Waker,
    failure: Option<atlas_core::AtlasError>,
    /// The controllers while the app reads them ([`WindowApp::reads_pads`]); `None` too when the
    /// machine's controller service could not be opened (it simply has none).
    #[cfg(feature = "gamepad")]
    pads: Option<crate::GamepadBackend>,
    /// The service was opened (or tried) since the app began to read the controllers.
    #[cfg(feature = "gamepad")]
    pads_open: bool,
}

impl<A: WindowApp> Runner<A> {
    fn create_window(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let native = event_loop
            .create_window(attributes(&self.config))
            .map_err(|e| err!(WINDOW_FAILED, reason = e))?;
        refresh_taskbar_button(&self.config, |title| native.set_title(title));
        let window = Window {
            native: Arc::new(native),
            waker: self.waker.clone(),
            may_show: may_show(&self.config),
            retitle: self.config.icon.is_some() && self.config.taskbar,
            cap: self.cap.clone(),
            resizes: self.resize.shared(),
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
        self.pacer.set_target(self.cap.get());
        let delta = self.pacer.wait();
        self.draw_frame(event_loop, delta);
    }

    /// Runs the app's frame now, `delta` after the one before.
    fn draw_frame(&mut self, event_loop: &ActiveEventLoop, delta: std::time::Duration) {
        let started = Instant::now();
        if self.driver.step(&mut self.app, delta) == Flow::Exit {
            event_loop.exit();
        }
        let now = Instant::now();
        self.resize.ran(self.driver.size(), now - started);
        self.demand.ran(now, self.app.next_frame());
    }

    /// Reads the controllers while the app does, opening their service when it begins and closing
    /// it when it ends.
    #[cfg(feature = "gamepad")]
    fn poll_pads(&mut self) {
        if !self.app.reads_pads() {
            (self.pads, self.pads_open) = (None, false);
            return;
        }
        if !self.pads_open {
            (self.pads, self.pads_open) = (crate::GamepadBackend::new().ok(), true);
        }
        if let Some(pads) = &mut self.pads {
            let mut events = Vec::new();
            pads.poll(&mut events);
            for event in events {
                self.driver.push(event);
            }
        }
    }

    /// Whether the window is on a screen.
    fn shown(&self) -> bool {
        let opened_shown = self.config.visible && !self.config.shown_by_app;
        self.window
            .as_ref()
            .and_then(|w| w.native.is_visible())
            .unwrap_or(opened_shown)
    }

    /// Whether the loop drives the frames ([`driven`]); a window its app shows is driven until
    /// it shows.
    fn driven(&self) -> bool {
        driven(self.shown(), self.driver.size())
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
            WindowEvent::RedrawRequested => self.repaint(event_loop),
            other => {
                for translated in translate(&other) {
                    self.driver.push(translated);
                }
                match other {
                    WindowEvent::Resized(size) => {
                        self.resized(event_loop, (size.width, size.height));
                    }
                    // The size may stay the same on a monitor of another scale.
                    WindowEvent::ScaleFactorChanged { .. } => {
                        if let Some(window) = &self.window {
                            window.native.request_redraw();
                        }
                    }
                    _ => {}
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
        self.poll_pads();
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
        CursorShape::NotAllowed => CursorIcon::NotAllowed,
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
#[path = "window_map_tests.rs"]
mod map_tests;
