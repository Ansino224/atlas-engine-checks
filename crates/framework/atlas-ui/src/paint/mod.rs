//! Painting (slice UI-R4): the draw list, the paint pass, damage, batching and the software
//! painter, the reference renderer of golden images. No GPU, no window, no text shaping.
//!
//! - [`list`]: [`DrawList`] and [`DrawCmd`], plain data in physical pixels.
//! - [`geom`]: rectangle helpers and the snapping rules.
//! - [`pass`]: [`PaintState`], [`PaintHooks`] and [`crate::UiTree::paint_pass`]: the incremental
//!   walk that emits the list and the damage.
//! - [`damage`]: the damage merge rule.
//! - [`shift`]: [`Shift`], the drawn pixels a scroll moves instead of painting them again.
//! - [`bands`]: [`Band`] and [`BandRunner`], a software paint split into rows over threads.
//! - [`batch`]: the batching rules, a pure function over a list.
//! - [`surface`]: [`Surface`], [`UiPainter`], [`GlyphSource`] and [`ImageSource`].
//! - [`soft`]: [`SoftPainter`], the deterministic software implementation of [`UiPainter`].
//! - [`stamp`]: [`Stamp`], the drawing of a node that is not in the tree, for a canvas.
//! - [`profile`]: [`PaintProfile`], where the time of a software paint goes.
//! - [`png`]: a dependency-free PNG writer for golden images.
//!
//! Colour pipeline: inputs are 8-bit sRGB with straight alpha; blending is premultiplied
//! "over" **in sRGB space** on RGBA8 with integer arithmetic only (see [`soft`]).

pub mod bands;
pub mod batch;
pub mod damage;
pub mod geom;
pub mod list;
pub mod pass;
pub mod png;
pub mod profile;
pub mod shift;
pub mod soft;
pub mod stamp;
pub mod surface;

mod emit;
mod raster;
mod sample;
mod span;

pub use bands::{Band, BandRunner};
pub use batch::{plan_batches, Batch, BatchKind, BatchPlan, ClipEntry, PlanItem};
pub use damage::{add_damage, MAX_DAMAGE_RECTS};
pub use list::{
    DrawCmd, DrawList, Fill, Filter, Fit, GlyphRunId, Gradient, GradientStop, ImageHandle, Radii,
    STOP_ONE,
};
pub use pass::{
    ImageRef, NoHooks, PaintFrame, PaintHooks, PaintPassStats, PaintState, TextPlacement,
};
pub use profile::{PaintProfile, Phase, PHASES};
pub use shift::Shift;
pub use soft::SoftPainter;
pub use stamp::Stamp;
pub use surface::{
    GlyphBitmap, GlyphSource, ImageSource, ImageView, PaintStats, Surface, UiPainter,
};

#[cfg(test)]
pub(crate) mod golden;
#[cfg(test)]
mod testfont;
#[cfg(test)]
mod tests_bands;
#[cfg(test)]
mod tests_batch;
#[cfg(test)]
mod tests_fast;
#[cfg(test)]
mod tests_golden;
#[cfg(test)]
mod tests_icons;
#[cfg(test)]
mod tests_layers;
#[cfg(test)]
mod tests_pass;
#[cfg(test)]
mod tests_props;
#[cfg(test)]
mod tests_shift;
#[cfg(test)]
mod tests_soft;
#[cfg(test)]
mod tests_stamp;
