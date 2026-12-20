//! The game interface in the window (features `window` and `game-ui`), composed as the Studio
//! composes its viewport: the scene is rendered into a texture of the window's size, and the
//! interface image is drawn over it by the `atlas-ui-host` presenter, which shows the scene
//! where the image is transparent.
//!
//! The source and the presenter of the window loop share an exchange: each frame the source
//! hands the window's pointer events over and gives the run the clicks of the last frame (they
//! join the next tick), then publishes the run's interface state and the focus moves of its
//! ticks; the presenter applies the moves, draws that state at the window's size and leaves the
//! clicks it raised (a focused button's accept among them).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use atlas_core::{AtlasError, Result};
use atlas_platform::{InputState, PlatformEvent};
use atlas_render::Renderer;
use atlas_rhi::{Gpu, Surface, Texture, TextureUsage};
use atlas_ui_runtime::{pointer_events, GameUiView, Layer, PhysRect, Presenter, UiNav, UiState};

use crate::{ProjectSource, Snapshot, View, ViewSource};

/// What the source and the presenter pass each other.
#[derive(Default)]
struct Exchange {
    state: Option<UiState>,
    events: Vec<PlatformEvent>,
    clicks: Vec<String>,
    /// The interface moves of the ticks run since the last frame.
    nav: Vec<UiNav>,
}

type Shared = Arc<Mutex<Exchange>>;

fn lock(shared: &Shared) -> MutexGuard<'_, Exchange> {
    // The exchange holds plain values: a panic elsewhere cannot leave it half-written.
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A project run with an interface, as the source of the window loop.
pub(crate) struct UiSource {
    inner: ProjectSource,
    shared: Shared,
    pointer: Option<(f64, f64)>,
}

impl UiSource {
    /// The interface exchange around a frame of the inner source drawn by `frame`.
    fn exchange(
        &mut self,
        input: &InputState,
        frame: impl FnOnce(&mut ProjectSource) -> Result<Option<View>>,
    ) -> Result<Option<View>> {
        let clicks = {
            let mut x = lock(&self.shared);
            x.events.extend(pointer_events(input, &mut self.pointer));
            std::mem::take(&mut x.clicks)
        };
        self.inner.run_mut().ui_press(&clicks);
        let view = frame(&mut self.inner)?;
        let nav = self.inner.run_mut().ui_take_nav();
        let mut x = lock(&self.shared);
        x.state = self.inner.run().ui_state();
        x.nav.extend(nav);
        Ok(view)
    }
}

impl ViewSource for UiSource {
    fn next_view(&mut self, dt: Duration, input: &InputState) -> Result<Option<View>> {
        self.exchange(input, |inner| inner.next_view(dt, input))
    }

    fn paused_view(
        &mut self,
        dt: Duration,
        steps: u32,
        input: &InputState,
    ) -> Result<Option<View>> {
        self.exchange(input, |inner| inner.paused_view(dt, steps, input))
    }
}

/// The interface part of the window's presenter.
pub(crate) struct UiLayer {
    view: GameUiView,
    shared: Shared,
    presenter: Option<Presenter>,
    target: Option<Texture>,
    /// The debug overlay rows to draw over the interface this frame (`None`: hidden).
    #[cfg(feature = "debug-overlay")]
    overlay: Option<Vec<crate::overlay::OverlayRow>>,
}

/// The source and the layer of a run with an interface drawn by `view`.
pub(crate) fn split(source: ProjectSource, view: GameUiView) -> (UiSource, UiLayer) {
    let shared = Shared::default();
    (
        UiSource {
            inner: source,
            shared: Arc::clone(&shared),
            pointer: None,
        },
        UiLayer {
            view,
            shared,
            presenter: None,
            target: None,
            #[cfg(feature = "debug-overlay")]
            overlay: None,
        },
    )
}

impl UiLayer {
    /// The debug overlay rows to draw over the interface in the next frame.
    #[cfg(feature = "debug-overlay")]
    pub(crate) fn set_overlay(&mut self, rows: Option<Vec<crate::overlay::OverlayRow>>) {
        self.overlay = rows;
    }

    /// Creates the interface presenter for the window's surface.
    pub(crate) fn init(&mut self, gpu: &Gpu, surface: &Surface) -> Result<()> {
        self.presenter = Some(Presenter::new(gpu, surface)?);
        Ok(())
    }

    /// Renders the scene into the layer texture, draws the interface state at `size` and shows
    /// both; returns whether a frame went to the display.
    pub(crate) fn present(
        &mut self,
        gpu: &Gpu,
        surface: &mut Surface,
        renderer: &mut Renderer,
        s: &Snapshot,
        size: (u32, u32),
    ) -> Result<bool> {
        let fits = self
            .target
            .as_ref()
            .is_some_and(|t| (t.width(), t.height()) == size);
        if !fits {
            self.target = Some(gpu.create_texture(
                "game view",
                size.0,
                size.1,
                surface.format(),
                TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED,
            )?);
        }
        let (Some(target), Some(presenter)) = (self.target.as_ref(), self.presenter.as_mut())
        else {
            return Ok(false);
        };
        renderer.render(gpu, target, &s.camera, &s.light, &s.draw_items(), s.clear)?;
        let (state, events, nav) = {
            let mut x = lock(&self.shared);
            (
                x.state.clone(),
                std::mem::take(&mut x.events),
                std::mem::take(&mut x.nav),
            )
        };
        let state = state.unwrap_or_default();
        self.view.navigate(&nav);
        let out = self.view.frame(&state, size, &events);
        if let Some(error) = out.error {
            return Err(AtlasError::Internal(format!(
                "the game interface could not be built: {error}"
            )));
        }
        lock(&self.shared).clicks.extend(out.clicks);
        let whole = PhysRect {
            x: 0,
            y: 0,
            w: i32::try_from(size.0).unwrap_or(i32::MAX),
            h: i32::try_from(size.1).unwrap_or(i32::MAX),
        };
        let layer = Layer {
            texture: target,
            rect: whole,
        };
        #[cfg(feature = "debug-overlay")]
        if let Some(rows) = &self.overlay {
            // Shown: the interface picture with the overlay over it, uploaded whole.
            let image = crate::overlay_window::over(self.view.surface(), rows);
            let damage = [crate::overlay_window::whole(size)];
            let shown = presenter.present_layers(gpu, surface, &image, &damage, true, &[layer])?;
            return Ok(shown.presented);
        }
        let shown = presenter.present_layers(
            gpu,
            surface,
            self.view.surface(),
            &out.damage,
            true,
            &[layer],
        )?;
        Ok(shown.presented)
    }
}
