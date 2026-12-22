//! The viewport's renderer warmed on a thread of its own while the start screen shows
//! (L-studio-123): its first pass, which makes what the device makes the first time it draws,
//! does not hold the interface. The window waits for it only when it draws the view first, and
//! closing the window does not wait for it.

use std::thread::{Builder, JoinHandle};

use atlas_core::{AtlasError, Result};
use atlas_rhi::Gpu;

use super::render::ViewportRenderer;
use super::state::ViewState;

/// A viewport renderer, ready or drawing its warm pass on a thread of its own.
pub struct Warming {
    ready: Option<Box<ViewportRenderer>>,
    busy: Option<JoinHandle<Box<ViewportRenderer>>>,
}

impl std::fmt::Debug for Warming {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Warming")
            .field("busy", &self.busy.is_some())
            .finish_non_exhaustive()
    }
}

impl Warming {
    /// Draws the warm pass of `renderer` ([`ViewportRenderer::warm`]) on a thread of its own, on
    /// a value of `gpu`'s device for it. A pass the device refuses leaves the renderer as it was:
    /// the view's own first pass reports it.
    ///
    /// # Errors
    /// The thread cannot start, and a renderer to replace the one it took cannot be made.
    pub fn start(gpu: &Gpu, renderer: ViewportRenderer) -> Result<Self> {
        let worker = gpu.for_worker();
        let mut renderer = Box::new(renderer);
        let thread = Builder::new()
            .name("atlas-studio viewport warm".to_owned())
            .spawn(move || {
                let _ = renderer.warm(&worker, &ViewState::default());
                renderer
            });
        Ok(match thread {
            Ok(busy) => Self {
                ready: None,
                busy: Some(busy),
            },
            // The renderer went with the closure: a new one, drawn cold.
            Err(_) => Self {
                ready: Some(Box::new(ViewportRenderer::new(gpu)?)),
                busy: None,
            },
        })
    }

    /// The renderer, once its warm pass ended: waits for it if it still runs. One whose thread
    /// panicked is made again on `gpu`.
    ///
    /// # Errors
    /// The renderer made again is refused by the graphics layer.
    pub fn get(&mut self, gpu: &Gpu) -> Result<&mut ViewportRenderer> {
        if let Some(busy) = self.busy.take() {
            self.ready = Some(match busy.join() {
                Ok(renderer) => renderer,
                Err(_) => Box::new(ViewportRenderer::new(gpu)?),
            });
        }
        self.ready
            .as_deref_mut()
            .ok_or_else(|| AtlasError::Internal("the viewport has no renderer".into()))
    }

    /// The renderer if it was waited for ([`Warming::get`]); never waits.
    pub fn ready_mut(&mut self) -> Option<&mut ViewportRenderer> {
        self.ready.as_deref_mut()
    }

    /// The picture of the last pass of the view; none before the renderer was waited for.
    #[must_use]
    pub fn texture(&self) -> Option<&atlas_rhi::Texture> {
        self.ready.as_deref().and_then(ViewportRenderer::texture)
    }
}
