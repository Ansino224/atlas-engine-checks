//! The pipelines of a run's materials made where no frame waits for them (SH-6). The thread that
//! loads a material makes its pipelines before the material can be drawn, once a presenter has
//! opened its device ([`Ahead`]); what loaded before that, the renderer asks its own worker for
//! (`atlas_render::Renderer::make_pipelines_behind`) and draws as `render.shader.pending` says.
//! A window and the Studio's view do so; a capture, a test and a headless run make them in
//! place, so their pictures never depend on timing.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use atlas_render::PipelineMaker;
#[cfg(any(feature = "window", feature = "capture"))]
use atlas_render::{Gpu, Renderer};
#[cfg(feature = "project")]
use {
    crate::content::{read_text_or_missing, ContentSource},
    atlas_render::{WarmUp, WARM_UP_FILE},
    atlas_scene_render::{Hook, Loads, ModelLoader, Step},
};

/// Where the presenter of a run says what makes pipelines for its renderer, and the loads take
/// it. Clones share it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ahead(Arc<Mutex<Option<Arc<PipelineMaker>>>>);

impl Ahead {
    fn maker(&self) -> MutexGuard<'_, Option<Arc<PipelineMaker>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the loads of the run do with a material they read, on their thread.
    #[cfg(feature = "project")]
    fn hook(&self) -> Hook {
        let ahead = self.clone();
        Arc::new(move |step: Step<'_>| {
            let Step::Surface(surface, options) = step else {
                return;
            };
            // Out of the lock first: the presenter must not wait for a pipeline.
            let maker = ahead.maker().clone();
            if let Some(maker) = maker {
                // One the device refuses is asked for again by the renderer, which tells.
                let _ = maker.make(surface, options);
            }
        })
    }
}

/// The side of a presenter; the default one makes every pipeline in place.
#[cfg(any(feature = "window", feature = "capture"))]
#[derive(Clone, Debug, Default)]
pub(crate) struct Behind {
    ahead: Ahead,
    on: bool,
}

#[cfg(any(feature = "window", feature = "capture"))]
impl Behind {
    /// Before anything is uploaded to `renderer`: no pipeline of a material is made in a frame.
    pub(crate) fn begin(&self, renderer: &mut Renderer, gpu: &Gpu, pending: atlas_render::Pending) {
        if self.on {
            renderer.make_pipelines_behind(gpu, pending);
        }
    }

    /// The presenter draws with `renderer` on `gpu` from now on. It is told last, with the
    /// interface and the overlay made: their pipelines come first.
    pub(crate) fn open(&self, renderer: &Renderer, gpu: &Gpu) {
        if self.on {
            *self.ahead.maker() = Some(Arc::new(renderer.pipeline_maker(gpu)));
        }
    }

    /// The device is lost: nothing is made with it any more.
    pub(crate) fn close(&self) {
        *self.ahead.maker() = None;
    }
}

/// The side of the loaded scene.
#[cfg(feature = "project")]
#[derive(Clone, Debug, Default)]
pub(crate) struct ScenePipelines {
    ahead: Ahead,
    /// The presenters make no pipeline on the thread that draws.
    #[cfg(any(feature = "window", feature = "capture"))]
    behind: bool,
    /// The variants to make ready once the entry scene is loaded ([`WARM_UP_FILE`]).
    warm_up: WarmUp,
}

#[cfg(feature = "project")]
impl ScenePipelines {
    /// The materials `loads` reads from now on have their pipelines made as they load.
    pub(crate) fn follow(&self, loads: &mut Loads) {
        loads.set_hook(Some(self.ahead.hook()));
    }

    /// The presenters from now on make no pipeline of a material on the thread that draws.
    #[cfg(any(feature = "window", feature = "capture"))]
    pub(crate) fn make_behind(&mut self) {
        self.behind = true;
    }

    /// What a presenter of the run takes.
    #[cfg(any(feature = "window", feature = "capture"))]
    pub(crate) fn presenter(&self) -> Behind {
        Behind {
            ahead: self.ahead.clone(),
            on: self.behind,
        }
    }

    /// How many variants of the list the worker was not told of yet.
    #[cfg(all(test, feature = "window"))]
    pub(crate) fn listed(&self) -> usize {
        self.warm_up.len()
    }

    /// Reads the list of the project ([`WARM_UP_FILE`]); without the file there is none.
    ///
    /// # Errors
    /// The reading error, or `ATL-MATERIAL-0001` for a damaged list: the run has none.
    pub(crate) fn read_list(&mut self, source: &dyn ContentSource) -> atlas_core::Result<()> {
        if let Some(text) = read_text_or_missing(source, WARM_UP_FILE)? {
            self.warm_up = WarmUp::read(WARM_UP_FILE, &text)?;
        }
        Ok(())
    }

    /// Has the worker make ready what the project lists, once and only for a presenter that is
    /// open; called when the files of the entry scene are loaded.
    pub(crate) fn warm_up(&mut self, loads: &mut Loads, loader: &ModelLoader) {
        if self.warm_up.is_empty() || self.ahead.maker().is_none() {
            return;
        }
        for (ty, options) in std::mem::take(&mut self.warm_up).iter() {
            // A hint: a line that names nothing of the project is passed over.
            let _ = loads.warm(loader, ty, options);
        }
    }
}
