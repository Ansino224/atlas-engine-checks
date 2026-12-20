//! The editing model of a text field, independent of any interface: [`TextEdit`] holds the
//! text, the caret, the selection, the composition of an input method and the undo history, and
//! every operation is an [`EditOp`] that reports what changed.
//!
//! - [`segments`]: [`Segments`], where a caret may stand (grapheme clusters, words and the
//!   visual order), read from a layout, and the [`Segmenter`] seam.
//! - [`model`]: [`TextEdit`] and its operations.
//! - [`history`]: the undo stack and the rule that joins typed runs.
//!
//! The clipboard is not here: copy and cut give the text as data and paste takes it, so the
//! host owns the platform call. Time is the input clock in milliseconds, a value of each call.

pub mod history;
pub mod model;
pub mod segments;

pub use model::{Change, EditOp, Motion, TextEdit, DEFAULT_COALESCE_MS};
pub use segments::{Caret, LayoutSegmenter, Segmenter, Segments};

#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod property_tests;
#[cfg(test)]
mod segments_tests;
#[cfg(test)]
mod test_support;
