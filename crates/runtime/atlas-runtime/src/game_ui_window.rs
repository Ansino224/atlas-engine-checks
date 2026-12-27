//! The game interface in the window (features `window` and `game-ui`), composed as the Studio
//! composes its viewport: the scene is rendered into a texture of the window's size, and the
//! interface image is drawn over it by the `atlas-ui-host` presenter, which shows the scene
//! where the image is transparent and blends a translucent pixel by the painter's rule, as the
//! Studio's view lays the same picture over its frames. A scene without an interface is drawn
//! into the window itself.
//!
//! The source and the presenter of the window loop share the exchange of `game_ui_share`, the
//! one the Studio's view uses too: the source gives the run the clicks and the window's pointer
//! events, the presenter draws the run's interface state at the window's size.

use std::time::Duration;

use atlas_core::Result;
use atlas_platform::InputState;
use atlas_render::Renderer;
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};
use atlas_ui_runtime::{GameUiView, Layer, PhysRect, Presenter};

use crate::game_ui_share::{UiPaint, UiSide};
use crate::{ProjectSource, Snapshot, View, ViewSource};

/// A project run with its interface side, as the source of the window loop.
pub(crate) struct UiSource {
    inner: ProjectSource,
    side: UiSide,
}

impl UiSource {
    /// The project source under the interface.
    pub(crate) fn source_mut(&mut self) -> &mut ProjectSource {
        &mut self.inner
    }
}

impl ViewSource for UiSource {
    fn next_view(&mut self, dt: Duration, input: &InputState) -> Result<Option<View>> {
        self.side
            .around(&mut self.inner, input, |inner| inner.next_view(dt, input))
    }

    fn paused_view(
        &mut self,
        dt: Duration,
        steps: u32,
        input: &InputState,
    ) -> Result<Option<View>> {
        self.side.around(&mut self.inner, input, |inner| {
            inner.paused_view(dt, steps, input)
        })
    }

    fn quit_at(&self) -> Option<u64> {
        self.inner.quit_at()
    }

    fn between_frames(&self) {
        self.inner.between_frames();
    }
}

/// The interface part of the window's presenter.
pub(crate) struct UiLayer {
    paint: UiPaint,
    presenter: Option<Presenter>,
    /// The scene, under the interface.
    target: Option<Texture>,
}

/// The source and the layer of a run whose interface, when its scene has one, `view` draws.
pub(crate) fn split(source: ProjectSource, view: Option<GameUiView>) -> (UiSource, UiLayer) {
    let (side, paint) = crate::game_ui_share::split(view);
    (
        UiSource {
            inner: source,
            side,
        },
        UiLayer {
            paint,
            presenter: None,
            target: None,
        },
    )
}

impl UiLayer {
    /// Creates the interface presenter for frames of `format` (again after a lost device: the
    /// layer texture of the old device goes too).
    pub(crate) fn init(&mut self, gpu: &Gpu, format: TextureFormat) -> Result<()> {
        self.target = None;
        self.presenter = match self.paint.view() {
            Some(_) => Some(Presenter::for_format(gpu, format)?),
            // Made for the first scene that has one.
            None => None,
        };
        Ok(())
    }

    /// Renders the scene into the layer texture and draws the interface state over it into
    /// `dest` at its size, by the painter's rule (the Studio's view lays it the same way).
    pub(crate) fn draw(
        &mut self,
        gpu: &Gpu,
        (renderer, objects): (&mut Renderer, &atlas_scene_render::GpuObjects),
        (s, items): (&Snapshot, &mut crate::seen::SeenItems),
        dest: &Texture,
    ) -> Result<()> {
        let size = (dest.width(), dest.height());
        let Some(damage) = self.paint.paint(size)? else {
            self.target = None;
            items.fill(gpu, (renderer, objects), s, size);
            return crate::frames::draw_mapped(gpu, (renderer, objects), dest, (s, items), &[]);
        };
        if self.presenter.is_none() {
            self.presenter = Some(Presenter::for_format(gpu, dest.format())?);
        }
        let fits = self.target.as_ref().is_some_and(|t| {
            (t.width(), t.height(), t.format()) == (size.0, size.1, dest.format())
        });
        if !fits {
            self.target = Some(gpu.create_texture(
                "game view",
                size.0,
                size.1,
                dest.format(),
                TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED,
            )?);
        }
        let (Some(target), Some(presenter), Some(view)) = (
            self.target.as_ref(),
            self.presenter.as_mut(),
            self.paint.view(),
        ) else {
            return Ok(());
        };
        let shown = self.paint.shown();
        items.fill(gpu, (renderer, objects), s, size);
        let renderer = (renderer, objects);
        crate::frames::draw_mapped(gpu, renderer, target, (s, items), &shown)?;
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
        presenter.draw_into(gpu, dest, view.surface(), &damage, &[layer])?;
        Ok(())
    }
}
