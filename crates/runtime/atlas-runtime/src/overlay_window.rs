//! The debug overlay in the window (features `window` and `debug-overlay`): while it is shown,
//! the scene is rendered into a texture of the window's size and the overlay picture (painted
//! on the CPU by [`paint`](crate::overlay::paint)) is drawn over it by the `atlas-ui-host`
//! presenter, the way the game interface is composed. While it is hidden the window draws as
//! it does without the feature. A run with a game interface draws the overlay over the
//! interface's picture instead (see `game_ui_window`).

use atlas_core::Result;
use atlas_render::Renderer;
use atlas_rhi::{Gpu, Surface, Texture, TextureUsage};
use atlas_ui::layout::PhysRect;
use atlas_ui_host::{Layer, Presenter};

use crate::overlay::{layout, lock_rows, paint, OverlayRow, SharedRows};
use crate::Snapshot;

/// The whole of a target of `size`.
pub(crate) fn whole(size: (u32, u32)) -> PhysRect {
    PhysRect {
        x: 0,
        y: 0,
        w: i32::try_from(size.0).unwrap_or(i32::MAX),
        h: i32::try_from(size.1).unwrap_or(i32::MAX),
    }
}

/// `image` with the overlay `rows` painted over it (the game interface picture).
#[cfg(feature = "game-ui")]
pub(crate) fn over(
    image: &atlas_ui::paint::Surface,
    rows: &[OverlayRow],
) -> atlas_ui::paint::Surface {
    let mut out = image.clone();
    paint(&layout(rows, (image.width, image.height)), &mut out);
    out
}

/// The overlay part of the window's presenter.
pub(crate) struct OverlayLayer {
    shared: SharedRows,
    presenter: Option<Presenter>,
    target: Option<Texture>,
    /// The overlay picture, kept across frames.
    image: atlas_ui::paint::Surface,
}

impl OverlayLayer {
    /// A layer drawing the rows the source publishes in `shared`.
    pub(crate) fn new(shared: SharedRows) -> Self {
        Self {
            shared,
            presenter: None,
            target: None,
            image: atlas_ui::paint::Surface::new(0, 0, 1.0),
        }
    }

    /// Creates the presenter for the window's surface.
    pub(crate) fn init(&mut self, gpu: &Gpu, surface: &Surface) -> Result<()> {
        self.presenter = Some(Presenter::new(gpu, surface)?);
        Ok(())
    }

    /// The rows to draw this frame; `None` while the overlay is hidden.
    pub(crate) fn rows(&self) -> Option<Vec<OverlayRow>> {
        lock_rows(&self.shared).clone()
    }

    /// Renders the scene into the layer texture and shows it with `rows` over it; returns
    /// whether a frame went to the display.
    pub(crate) fn present(
        &mut self,
        (gpu, surface, renderer): (&Gpu, &mut Surface, &mut Renderer),
        s: &Snapshot,
        size: (u32, u32),
        rows: &[OverlayRow],
    ) -> Result<bool> {
        let fits = self
            .target
            .as_ref()
            .is_some_and(|t| (t.width(), t.height()) == size);
        if !fits {
            self.target = Some(gpu.create_texture(
                "overlay scene",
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
        if (self.image.width, self.image.height) == size {
            self.image.clear();
        } else {
            self.image = atlas_ui::paint::Surface::new(size.0, size.1, 1.0);
        }
        paint(&layout(rows, size), &mut self.image);
        let layer = Layer {
            texture: target,
            rect: whole(size),
        };
        let shown =
            presenter.present_layers(gpu, surface, &self.image, &[whole(size)], true, &[layer])?;
        Ok(shown.presented)
    }
}
