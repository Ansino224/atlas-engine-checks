//! The debug overlay in the window (features `window` and `debug-overlay`): while it is shown,
//! the frame below it (the scene, with the game interface over it in a run that has one) is
//! drawn into a texture of the window's size and the overlay picture (painted on the CPU by
//! [`paint`](crate::overlay::paint)) is drawn over it by the `atlas-ui-host` presenter, the way
//! the game interface is composed and the order in which the Studio's view lays them. While it
//! is hidden the window draws as it does without the feature.

use atlas_core::Result;
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};
use atlas_ui::layout::PhysRect;
use atlas_ui_host::{Layer, Presenter};

use crate::overlay::{layout, lock_rows, paint, OverlayRow, SharedRows};

/// The whole of a target of `size`.
pub(crate) fn whole(size: (u32, u32)) -> PhysRect {
    PhysRect {
        x: 0,
        y: 0,
        w: i32::try_from(size.0).unwrap_or(i32::MAX),
        h: i32::try_from(size.1).unwrap_or(i32::MAX),
    }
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

    /// Creates the presenter for frames of `format` (again after a lost device: the layer
    /// texture of the old device goes too).
    pub(crate) fn init(&mut self, gpu: &Gpu, format: TextureFormat) -> Result<()> {
        self.target = None;
        self.presenter = Some(Presenter::for_format(gpu, format)?);
        Ok(())
    }

    /// The rows to draw this frame; `None` while the overlay is hidden.
    pub(crate) fn rows(&self) -> Option<Vec<OverlayRow>> {
        lock_rows(&self.shared).clone()
    }

    /// Draws the frame below the overlay with `below` into the layer texture (the scene, or the
    /// scene with the game interface over it), then the overlay `rows` over it into `dest` at
    /// its size, by the painter's rule: the Studio's view lays the overlay over its frame the
    /// same way, last.
    pub(crate) fn draw(
        &mut self,
        gpu: &Gpu,
        dest: &Texture,
        rows: &[OverlayRow],
        below: impl FnOnce(&Texture) -> Result<()>,
    ) -> Result<()> {
        let size = (dest.width(), dest.height());
        let fits = self.target.as_ref().is_some_and(|t| {
            (t.width(), t.height(), t.format()) == (size.0, size.1, dest.format())
        });
        if !fits {
            self.target = Some(gpu.create_texture(
                "overlay below",
                size.0,
                size.1,
                dest.format(),
                TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED,
            )?);
        }
        let (Some(target), Some(presenter)) = (self.target.as_ref(), self.presenter.as_mut())
        else {
            return Ok(());
        };
        below(target)?;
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
        presenter.draw_into(gpu, dest, &self.image, &[whole(size)], &[layer])?;
        Ok(())
    }
}
