//! Row bands: one software paint split into rows, each painted on its own, on any thread.
//!
//! A pixel depends only on the list and on its own position, so a band is a paint clipped to its
//! rows and the bands together give the bytes of one paint, at any count and in any order. What
//! the painter asks of its sources is asked before the bands, on the calling thread, into a
//! table the bands only read: a [`super::GlyphSource`] answers through `&mut self`, and no
//! source has to be shared between threads.
//!
//! This crate starts no thread: a [`BandRunner`] does, and the host gives the painter one.

use std::marker::PhantomData;

/// The fewest damaged pixels worth a band of their own.
pub(super) const BAND_PIXELS: i64 = 128 * 1024; // fixed: below it waking a thread costs more than the pixels

/// Runs the bands of a paint, on one thread or on several.
pub trait BandRunner {
    /// How many bands may be painted at the same time; with 1 the paint is never split.
    fn threads(&self) -> usize;
    /// Calls [`Band::paint`] on every band, in any order, and returns when all are done. The
    /// painter paints on the calling thread a band this leaves out.
    fn run(&self, bands: &mut [Band<'_>]);
}

/// Some rows of the surface and what to paint in them.
#[derive(Debug)]
pub struct Band<'a> {
    frame: PhantomData<&'a [u8]>,
}

impl Band<'_> {
    /// Paints the band.
    pub fn paint(&mut self) {}

    /// Whether [`Band::paint`] ran.
    #[must_use]
    pub fn is_painted(&self) -> bool {
        false
    }
}
