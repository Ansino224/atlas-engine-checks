//! The frame driver: turns queued events into one app call per frame. It does not know about
//! windows, so it is shared by the real window backend and by windowless tests and tools.

use std::time::Duration;

use crate::{Applied, EventQueue, FakeDisplay, InputState, Monitor, PlatformEvent, WindowMode};

/// Whether the loop continues after a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// Run another frame.
    Continue,
    /// Stop the loop.
    Exit,
}

/// What an app sees about the current frame.
#[derive(Debug)]
pub struct FrameContext<'a> {
    /// Index of this frame, starting at 0.
    pub frame: u64,
    /// Real time since the previous frame.
    pub delta: Duration,
    /// Drawable size in physical pixels.
    pub size: (u32, u32),
    /// Display scale factor.
    pub scale_factor: f64,
    /// The events of this frame in order (high-rate events already coalesced).
    pub events: &'a [PlatformEvent],
}

/// An application driven by the platform loop.
pub trait App {
    /// Runs one frame. `input` already includes this frame's events.
    fn frame(&mut self, ctx: &FrameContext<'_>, input: &InputState) -> Flow;
}

/// Collects events and runs frames.
#[derive(Debug)]
pub struct FrameDriver {
    queue: EventQueue,
    input: InputState,
    frame: u64,
    size: (u32, u32),
    scale_factor: f64,
}

impl FrameDriver {
    /// Creates a driver for a drawable of `size` physical pixels and the given scale factor.
    #[must_use]
    pub fn new(size: (u32, u32), scale_factor: f64) -> Self {
        Self {
            queue: EventQueue::default(),
            input: InputState::default(),
            frame: 0,
            size,
            scale_factor,
        }
    }

    /// Queues an event for the next frame.
    pub fn push(&mut self, event: PlatformEvent) {
        self.queue.push(event);
    }

    /// Whether events wait for the next frame.
    #[must_use]
    pub fn has_events(&self) -> bool {
        !self.queue.is_empty()
    }

    /// The drawable size in physical pixels, as the events so far say.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Runs one frame: updates the input state and the window facts from the queued events, then
    /// calls the app.
    pub fn step(&mut self, app: &mut impl App, delta: Duration) -> Flow {
        let events = self.queue.take();
        self.input.begin_frame();
        for event in &events {
            self.input.apply(event);
            match event {
                PlatformEvent::Resized { width, height } => self.size = (*width, *height),
                PlatformEvent::ScaleChanged(scale) => self.scale_factor = *scale,
                _ => {}
            }
        }
        let ctx = FrameContext {
            frame: self.frame,
            delta,
            size: self.size,
            scale_factor: self.scale_factor,
            events: &events,
        };
        let flow = app.frame(&ctx, &self.input);
        self.frame += 1;
        flow
    }
}

/// Runs an app over scripted frames of events with no window, for tests and tools. Returns how
/// many frames ran; stops early when the app asks to exit.
pub fn run_scripted(size: (u32, u32), frames: Vec<Vec<PlatformEvent>>, app: &mut impl App) -> u64 {
    let mut driver = FrameDriver::new(size, 1.0);
    let mut ran = 0;
    for events in frames {
        for event in events {
            driver.push(event);
        }
        ran += 1;
        if driver.step(app, Duration::ZERO) == Flow::Exit {
            break;
        }
    }
    ran
}

/// One scripted frame: what the display does before the app runs, then the events.
#[derive(Clone, Debug, Default)]
pub struct ScriptedFrame {
    /// A new monitor list (hot-plug), applied first.
    pub monitors: Option<Vec<Monitor>>,
    /// A mode the app asks for, applied after the monitors.
    pub request: Option<WindowMode>,
    /// Events of the frame.
    pub events: Vec<PlatformEvent>,
}

/// What a scripted run with a fake display produced.
#[derive(Debug)]
pub struct ScriptedRun {
    /// Frames that ran.
    pub frames: u64,
    /// Every mode change reported, in order: answers to requests and changes forced by monitors.
    pub reports: Vec<Applied>,
    /// The display at the end.
    pub display: FakeDisplay,
}

/// Like [`run_scripted`], with a fake display whose monitors and mode requests are scripted per
/// frame, so apps and tests can run hot-plug sequences with no screen.
pub fn run_scripted_display(
    size: (u32, u32),
    display: FakeDisplay,
    frames: Vec<ScriptedFrame>,
    app: &mut impl App,
) -> ScriptedRun {
    let mut display = display;
    let mut driver = FrameDriver::new(size, 1.0);
    let mut reports = Vec::new();
    let mut ran = 0;
    for frame in frames {
        if let Some(monitors) = frame.monitors {
            reports.extend(display.plug(monitors));
        }
        if let Some(mode) = frame.request {
            reports.push(display.request(mode));
        }
        for event in frame.events {
            driver.push(event);
        }
        ran += 1;
        if driver.step(app, Duration::ZERO) == Flow::Exit {
            break;
        }
    }
    ScriptedRun {
        frames: ran,
        reports,
        display,
    }
}
