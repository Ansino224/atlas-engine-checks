//! The run's side of a view (studio-ux-v2 section 3.1): [`run_view`] drives a [`WindowLoop`]
//! without a window; a [`FrameRenderer`] draws each view off screen (the GPU one is
//! `run_project_view`, feature `window`, with the game interface laid over the scene as the
//! window lays it: `UiFrames`, feature `game-ui`), and [`ViewPresenter`] lays the debug overlay
//! over it (feature `debug-overlay`, while the Studio asks for it), sends it through a
//! [`FrameChannel`] and applies the Studio's messages ([`ViewMessage`]): the input of the Game
//! view goes into the loop's input state as window events (PT-4). Control lines act as in a
//! window run. The mouse pointer a script holds goes with each frame
//! ([`ViewPresenter::with_pointer`]), and the Studio holds it over the view. The transport and the formats are in [`view_channel`](crate::view_channel).
//! While the entry scene of a run that loads in the background loads, a frame draws the run as
//! it is and runs no tick ([`loading_frame`], BL-2).

#[cfg(feature = "debug-overlay")]
use std::sync::{Arc, Mutex};
#[cfg(feature = "project")]
use std::time::Duration;

use atlas_core::{AtlasError, Result};
use atlas_platform::{
    App, Flow, FrameContext, FrameDriver, FramePacer, InputState, PlatformEvent, SystemClock,
};

use crate::pointer::{PointerGate, PointerShare};
#[cfg(feature = "debug-overlay")]
use crate::view_channel::lock;
use crate::view_channel::{frame_fits, FrameChannel, FrameHeader, ViewMessage, DEFAULT_VIEW_SIZE};
use crate::view_input::INPUT_PER_FRAME;
use crate::{Controls, LoopOptions, LoopStats, Presenter, View, ViewSource, WindowLoop};

/// Draws a view off screen.
pub trait FrameRenderer {
    /// The pixels of `view` at `size`: RGBA8, rows top to bottom, `size.0 * size.1 * 4` bytes;
    /// no pixels for a frame skipped (its device was lost and is being made again).
    ///
    /// # Errors
    /// A failure of the graphics layer; it ends the run.
    fn render(&mut self, view: &View, size: (u32, u32)) -> Result<Vec<u8>>;

    /// Where the interface laid over the next frame shows view textures: it is transparent in
    /// those rectangles, and the renderer lays the textures there.
    fn show_views(&mut self, _shown: Vec<atlas_render::ViewRect>) {}

    /// The messages the graphics layer collected, which a clean run leaves empty.
    fn take_errors(&self) -> Vec<String> {
        Vec::new()
    }

    /// Fails when the graphics layer collected messages, as the end of a run does.
    ///
    /// # Errors
    /// The messages of [`FrameRenderer::take_errors`], with the graphics layer's own code where
    /// the renderer has one.
    fn check(&self) -> Result<()> {
        let errors = self.take_errors();
        if errors.is_empty() {
            return Ok(());
        }
        Err(AtlasError::Internal(errors.join("; ")))
    }
}

/// What the presenter and the source of a view run share about the overlay.
#[cfg(feature = "debug-overlay")]
#[derive(Debug, Default)]
pub(crate) struct OverlayShare {
    /// The state the Studio asked for last, not applied yet.
    asked: Option<bool>,
    /// The rows to draw, while the overlay is shown.
    rows: Option<Vec<crate::overlay::OverlayRow>>,
}

/// Draws each view with a [`FrameRenderer`], lays the overlay over it and sends it through a
/// [`FrameChannel`]; it applies the Studio's messages ([`ViewPresenter::take_messages`]).
pub struct ViewPresenter<R> {
    renderer: R,
    channel: Box<dyn FrameChannel>,
    size: (u32, u32),
    sent: u64,
    closed: bool,
    /// The Studio's input events not given to the loop yet.
    input: Vec<PlatformEvent>,
    /// The pointer the run's scripts hold and the gate that decides it for this view.
    pointer: Option<(std::sync::Arc<PointerShare>, PointerGate)>,
    /// The frames say the pointer is held.
    holding: bool,
    #[cfg(feature = "debug-overlay")]
    overlay: Arc<Mutex<OverlayShare>>,
    /// The overlay picture, kept across frames.
    #[cfg(feature = "debug-overlay")]
    image: atlas_ui::paint::Surface,
}

impl<R: FrameRenderer> ViewPresenter<R> {
    /// A presenter drawing with `renderer` into `channel`, at [`DEFAULT_VIEW_SIZE`] until the
    /// Studio asks for a size.
    #[must_use]
    pub fn new(renderer: R, channel: Box<dyn FrameChannel>) -> Self {
        Self {
            renderer,
            channel,
            size: DEFAULT_VIEW_SIZE,
            sent: 0,
            closed: false,
            input: Vec::new(),
            pointer: None,
            holding: false,
            #[cfg(feature = "debug-overlay")]
            overlay: Arc::default(),
            #[cfg(feature = "debug-overlay")]
            image: atlas_ui::paint::Surface::new(0, 0, 1.0),
        }
    }

    /// The presenter telling the Studio, with each frame, whether the run holds the pointer the
    /// scripts sharing `share` ask for ([`crate::pointer`]): the view starts without the focus,
    /// so nothing is held before the Studio gives the game its input.
    #[must_use]
    pub fn with_pointer(mut self, share: std::sync::Arc<PointerShare>) -> Self {
        self.pointer = Some((share, PointerGate::new(false, true)));
        self
    }

    /// Decides whether the frames of this frame say the pointer is held.
    fn pointer_frame(&mut self, events: &[PlatformEvent], paused: bool) {
        if let Some((share, gate)) = self.pointer.as_mut() {
            self.holding = gate.frame(events, paused, share);
        }
    }

    /// The run ended: the pointer is let go.
    fn pointer_end(&mut self) {
        if let Some((share, gate)) = self.pointer.as_mut() {
            gate.end(share);
        }
        self.holding = false;
    }

    /// The size the Studio asked for last.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Frames handed to the channel.
    #[must_use]
    pub fn sent(&self) -> u64 {
        self.sent
    }

    /// Whether the Studio closed the view.
    #[must_use]
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// The renderer.
    #[must_use]
    pub fn renderer(&self) -> &R {
        &self.renderer
    }

    /// The input events the Studio sent since the last call, in order, as window events.
    pub fn take_input(&mut self) -> Vec<PlatformEvent> {
        std::mem::take(&mut self.input)
    }

    /// Applies the Studio's waiting messages, at most [`INPUT_PER_FRAME`] (the rest wait for the
    /// next frame, so a flood never stalls a frame and no event is lost); returns the new size
    /// when it changed. The input events wait in [`ViewPresenter::take_input`].
    pub fn take_messages(&mut self) -> Option<(u32, u32)> {
        let mut resized = None;
        for _ in 0..INPUT_PER_FRAME {
            let Some(message) = self.channel.poll() else {
                break;
            };
            match message {
                ViewMessage::Input(input) => self.input.push(input.event()),
                ViewMessage::Size(w, h) if (w, h) != self.size => {
                    self.size = (w, h);
                    resized = Some(self.size);
                }
                ViewMessage::Size(..) => {}
                #[cfg(feature = "debug-overlay")]
                ViewMessage::Overlay(on) => lock(&self.overlay).asked = Some(on),
                #[cfg(not(feature = "debug-overlay"))]
                ViewMessage::Overlay(_) => {}
                ViewMessage::Closed => self.closed = true,
            }
        }
        resized
    }

    /// Lays the overlay rows the source published over `pixels`.
    #[cfg(feature = "debug-overlay")]
    fn overlay_over(&mut self, pixels: &mut [u8], size: (u32, u32)) {
        let share = lock(&self.overlay);
        let Some(rows) = share.rows.as_ref() else {
            return;
        };
        if (self.image.width, self.image.height) == size {
            self.image.clear();
        } else {
            self.image = atlas_ui::paint::Surface::new(size.0, size.1, 1.0);
        }
        crate::overlay::paint(&crate::overlay::layout(rows, size), &mut self.image);
        drop(share);
        blend_over(&self.image.data, self.image.stride, pixels, size.0);
    }
}

/// Lays a premultiplied RGBA picture (`over`, rows `stride` bytes apart) over `pixels` (RGBA8,
/// rows of `width` pixels), both sRGB values: `out = over + out * (1 - over alpha)`, so a
/// transparent pixel keeps the one below and an opaque one replaces it.
#[cfg(any(
    feature = "debug-overlay",
    all(feature = "game-ui", any(feature = "window", feature = "capture"))
))]
pub(crate) fn blend_over(over: &[u8], stride: usize, pixels: &mut [u8], width: u32) {
    let row = width as usize * 4;
    if row == 0 || stride < row {
        return;
    }
    for (over, out) in over.chunks(stride).zip(pixels.chunks_exact_mut(row)) {
        for (s, d) in over.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
            let keep = 255 - u16::from(s[3]);
            for c in 0..4 {
                let under = (u16::from(d[c]) * keep + 127) / 255;
                d[c] = (u16::from(s[c]) + under).min(255) as u8;
            }
        }
    }
}

/// A [`FrameRenderer`] whose frames carry the game interface: the scene drawn by the inner
/// renderer, then the run's interface state drawn at the frame's size (as the window draws it,
/// so a view of any size scales it as a window of that size would) and laid over it.
#[cfg(all(feature = "game-ui", feature = "window"))]
pub(crate) struct UiFrames<R> {
    inner: R,
    paint: crate::game_ui_share::UiPaint,
}

#[cfg(all(feature = "game-ui", feature = "window"))]
impl<R> UiFrames<R> {
    /// `inner` with the interface of `paint` over its frames.
    pub(crate) fn new(inner: R, paint: crate::game_ui_share::UiPaint) -> Self {
        Self { inner, paint }
    }
}

#[cfg(all(feature = "game-ui", feature = "window"))]
impl<R: FrameRenderer> FrameRenderer for UiFrames<R> {
    fn render(&mut self, view: &View, size: (u32, u32)) -> Result<Vec<u8>> {
        self.paint.paint(size)?;
        self.inner.show_views(self.paint.shown());
        let mut pixels = self.inner.render(view, size)?;
        if pixels.is_empty() {
            return Ok(pixels);
        }
        self.paint.over(&mut pixels, size.0);
        Ok(pixels)
    }

    fn take_errors(&self) -> Vec<String> {
        self.inner.take_errors()
    }

    fn check(&self) -> Result<()> {
        self.inner.check()
    }
}

impl<R: FrameRenderer> Presenter for ViewPresenter<R> {
    fn present(&mut self, view: &View, size: (u32, u32)) -> Result<bool> {
        if self.closed || !frame_fits(size) {
            return Ok(false);
        }
        let picture = view.snapshot.fit.picture(size);
        #[cfg_attr(
            not(feature = "debug-overlay"),
            expect(unused_mut, reason = "the overlay is laid over the pixels")
        )]
        let mut pixels = self.renderer.render(view, picture.size())?;
        if pixels.is_empty() {
            // A frame skipped while a lost device is made again (L-rhi-08).
            return Ok(false);
        }
        let header = FrameHeader {
            width: size.0,
            height: size.1,
            tick: view.snapshot.tick,
            pointer: self.holding,
        };
        let (width, height) = picture.size();
        if pixels.len() != width as usize * height as usize * 4 {
            return Err(AtlasError::Internal(format!(
                "the renderer gave {} bytes for a frame of {width} by {height}",
                pixels.len()
            )));
        }
        #[cfg(feature = "debug-overlay")]
        self.overlay_over(&mut pixels, (width, height));
        let pixels = crate::bars::padded(pixels, picture, size);
        if self.channel.send(header, pixels).is_err() {
            self.closed = true;
            return Ok(false);
        }
        self.sent += 1;
        Ok(true)
    }
}

/// How a view run ends and paces itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct ViewOptions {
    /// End after this many frames.
    pub max_frames: Option<u64>,
    /// Frames drawn a second at most (`None`: as fast as it can).
    pub fps: Option<f64>,
}

/// What a view run did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewStats {
    /// The frames of the loop (its size is the last frame's).
    pub frames: LoopStats,
    /// Frames handed to the channel (the writer may skip one the Studio was too slow for).
    pub sent: u64,
    /// Whether the run ended because the Studio closed the view.
    pub closed: bool,
}

/// Borrows the loop and the control lines for the frame driver.
struct Host<'a, 'c, S: ViewSource, R: FrameRenderer>(
    &'a mut WindowLoop<S, ViewPresenter<R>>,
    Option<Controls<'c>>,
);

impl<S: ViewSource, R: FrameRenderer> App for Host<'_, '_, S, R> {
    fn frame(&mut self, ctx: &FrameContext<'_>, input: &InputState) -> Flow {
        let paused = self.0.paused();
        self.0.presenter_mut().pointer_frame(ctx.events, paused);
        match self.1.as_mut() {
            Some(controls) => self.0.frame_controlled(ctx, input, controls),
            None => self.0.frame(ctx, input),
        }
    }
}

/// Runs `source` off screen, each drawn frame sent by `presenter`, until `options.max_frames`
/// frames, a `stop` control line (with `controls`, which act as in a window run), the Studio
/// closing the view, or a failed tick or render. A `size` message resizes the frames (the game
/// sees a resize, as from a window).
///
/// # Errors
/// The error of a failed tick or render, or the messages the graphics layer collected.
pub fn run_view<S: ViewSource, R: FrameRenderer>(
    source: S,
    presenter: ViewPresenter<R>,
    options: ViewOptions,
    controls: Option<Controls<'_>>,
) -> Result<ViewStats> {
    let size = presenter.size();
    let loop_options = LoopOptions {
        max_frames: options.max_frames,
    };
    let mut window_loop = WindowLoop::new(source, presenter, loop_options);
    let mut driver = FrameDriver::new(size, 1.0);
    let mut pacer = FramePacer::new(SystemClock::new(), options.fps);
    let mut host = Host(&mut window_loop, controls);
    loop {
        if let Some((width, height)) = host.0.presenter_mut().take_messages() {
            driver.push(PlatformEvent::Resized { width, height });
        }
        // The Studio's input is this run's window input: the loop's input state reads it.
        for event in host.0.presenter_mut().take_input() {
            driver.push(event);
        }
        if host.0.presenter().closed() {
            break;
        }
        let delta = pacer.wait();
        if driver.step(&mut host, delta) == Flow::Exit {
            break;
        }
    }
    window_loop.presenter_mut().pointer_end();
    if let Some(error) = window_loop.take_failure() {
        return Err(error);
    }
    let presenter = window_loop.presenter();
    presenter.renderer().check()?;
    Ok(ViewStats {
        frames: window_loop.stats(),
        sent: presenter.sent(),
        closed: presenter.closed(),
    })
}

/// A project run as the source of a view: the overlay follows the Studio's `overlay` messages
/// and its rows go to the presenter.
#[cfg(feature = "project")]
pub struct ViewProject {
    source: crate::ProjectSource,
    #[cfg(feature = "debug-overlay")]
    overlay: Arc<Mutex<OverlayShare>>,
    /// The game interface's side of the source, for a run with one.
    #[cfg(all(feature = "game-ui", feature = "window"))]
    ui: Option<crate::game_ui_share::UiSide>,
    /// Hands the scene again to frames whose device was lost (L-rhi-08).
    #[cfg(any(feature = "window", feature = "capture"))]
    reload: Option<crate::window_recovery::Reload>,
}

#[cfg(feature = "project")]
impl ViewProject {
    /// `source` sharing the overlay with `presenter`.
    #[must_use]
    #[cfg_attr(
        not(feature = "debug-overlay"),
        expect(unused_variables, reason = "the overlay is shared with the presenter")
    )]
    pub fn new<R>(source: crate::ProjectSource, presenter: &ViewPresenter<R>) -> Self {
        Self {
            source,
            #[cfg(feature = "debug-overlay")]
            overlay: Arc::clone(&presenter.overlay),
            #[cfg(all(feature = "game-ui", feature = "window"))]
            ui: None,
            #[cfg(any(feature = "window", feature = "capture"))]
            reload: None,
        }
    }

    /// The source handing its scene again through `reload` when the frames lost their device,
    /// and printing their warning lines with the run's own.
    #[cfg(feature = "window")]
    #[must_use]
    pub(crate) fn with_reload(mut self, reload: crate::window_recovery::Reload) -> Self {
        self.reload = Some(reload);
        self
    }

    /// The source giving the run's interface state and clicks to `side` (the other side draws
    /// the interface into the frames: [`UiFrames`]).
    #[cfg(all(feature = "game-ui", feature = "window"))]
    #[must_use]
    pub(crate) fn with_ui(mut self, side: crate::game_ui_share::UiSide) -> Self {
        self.ui = Some(side);
        self
    }

    /// The source.
    #[must_use]
    pub fn source(&self) -> &crate::ProjectSource {
        &self.source
    }

    /// One frame of the source with the frame's `input`: before it the overlay is shown or
    /// hidden as the Studio asked last, around it the game interface takes the clicks and the
    /// pointer and publishes its state, after it the overlay rows to draw are published while it
    /// is shown.
    #[cfg_attr(
        not(all(feature = "game-ui", feature = "window")),
        expect(unused_variables, reason = "the interface reads the pointer")
    )]
    fn framed(
        &mut self,
        input: &InputState,
        frame: impl FnOnce(&mut crate::ProjectSource) -> Result<Option<View>>,
    ) -> Result<Option<View>> {
        #[cfg(any(feature = "window", feature = "capture"))]
        if let Some(reload) = &self.reload {
            reload.serve_run(self.source.run_mut());
        }
        #[cfg(feature = "debug-overlay")]
        if let Some(on) = lock(&self.overlay).asked.take() {
            switch(self.source.overlay_mut(), on);
        }
        #[cfg(all(feature = "game-ui", feature = "window"))]
        let view = match self.ui.as_mut() {
            Some(side) => side.around(&mut self.source, input, frame),
            None => frame(&mut self.source),
        };
        #[cfg(not(all(feature = "game-ui", feature = "window")))]
        let view = frame(&mut self.source);
        #[cfg(feature = "debug-overlay")]
        {
            let overlay = self.source.overlay();
            lock(&self.overlay).rows = overlay.shown().then(|| overlay.rows());
        }
        view
    }
}

/// Shows (`on`) or hides the overlay with one press of a known toggle, given to the overlay
/// alone: the game's input never sees it, and the project's own toggles stay as they were.
#[cfg(feature = "debug-overlay")]
fn switch(overlay: &mut crate::overlay::DebugOverlay, on: bool) {
    use atlas_platform::{ButtonState, MemoryClipboard};
    if overlay.shown() == on {
        return;
    }
    let toggles = overlay.toggles().to_vec();
    let key = crate::overlay::DEFAULT_TOGGLE;
    overlay.rebind(vec![atlas_input::Binding::Key(key)]);
    let mut press = InputState::default();
    press.begin_frame();
    press.apply(&PlatformEvent::Key {
        key,
        state: ButtonState::Pressed,
        repeat: false,
    });
    overlay.frame(&press, &mut MemoryClipboard::default());
    overlay.rebind(toggles);
}

/// A frame of `source` while an entity of the entry scene of its run still waits for its files
/// (BL-2, a run that loads in the background): the finished loads are joined and the run is
/// drawn as it is, with no tick, so the window or view answers, draws and closes while the scene
/// loads; the `steps` asked meanwhile are kept for the first frame after it (L-runtime-72).
/// `None` once nothing of the entry scene waits: the frame goes on as usual, and its ticks are
/// the first, so tick 0 sees the whole scene and when the files ended changes nothing.
///
/// # Errors
/// As [`ProjectSource::paused_view`](crate::ProjectSource).
#[cfg(feature = "project")]
pub(crate) fn loading_frame(
    source: &mut crate::ProjectSource,
    steps: u32,
    input: &InputState,
) -> Option<Result<Option<View>>> {
    if !source.run().scene_loading() {
        return None;
    }
    source.run_mut().begin_frame();
    if let Err(error) = source.run_mut().resolve_looks() {
        return Some(Err(error));
    }
    if !source.run().scene_loading() {
        return None;
    }
    source.hold(steps);
    Some(source.paused_view(Duration::ZERO, 0, input))
}

#[cfg(feature = "project")]
impl ViewSource for ViewProject {
    fn next_view(&mut self, dt: Duration, input: &InputState) -> Result<Option<View>> {
        self.framed(input, |source| {
            loading_frame(source, 0, input).unwrap_or_else(|| source.next_view(dt, input))
        })
    }

    fn paused_view(
        &mut self,
        dt: Duration,
        steps: u32,
        input: &InputState,
    ) -> Result<Option<View>> {
        self.framed(input, |source| {
            loading_frame(source, steps, input)
                .unwrap_or_else(|| source.paused_view(dt, steps, input))
        })
    }

    fn quit_at(&self) -> Option<u64> {
        self.source.quit_at()
    }

    fn between_frames(&self) {
        self.source.between_frames();
    }
}
