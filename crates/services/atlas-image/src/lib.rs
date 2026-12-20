//! Images for tests and tools: PNG and JPEG in, PNG out, image-difference metrics and reference
//! images.
//!
//! Rendering cannot be tested by comparing numbers alone: the question is "does this still look
//! the same?". This crate answers it the way the rest of Atlas answers questions about
//! correctness, with a number and a tolerance written down:
//!
//! - [`Image`] holds 8-bit RGBA pixels and reads and writes PNG (uncompressed PNG written by this
//!   crate; PNG files of every colour type and bit depth 1 to 16, with colour keys and Adam7
//!   interlacing, are read with the own [`inflate`] module and returned as RGBA8; anything else
//!   is rejected with a clear error, not misread). It also reads baseline and progressive JPEG
//!   through an adopted decoder; [`PictureDecoder`] puts both formats behind one trait.
//! - [`compare`] measures two images: largest channel difference, mean squared error, PSNR and
//!   SSIM.
//! - [`ReferenceSet`] keeps the reference images of a test suite in a directory: it compares a
//!   fresh image with its reference under a [`Tolerance`], and on failure writes the new image
//!   and a visual difference next to each other so the change can be looked at. A reference is
//!   created or replaced only when asked (`ATLAS_UPDATE_REFERENCES=1`), never by accident.
//! - [`deflate`] writes what [`inflate`] reads: the compressor of the zip an export sends.
//! - [`brand::app_icon`] draws the engine's app icon, the Meridian mark on its plate, at any side
//!   from 16 to 1024 pixels with the optical sizes of the visual language.
//!
//! ```
//! use atlas_image::{compare, Image};
//!
//! let a = Image::new(2, 1, vec![10, 20, 30, 255, 40, 50, 60, 255]).unwrap();
//! let b = a.clone();
//! let metrics = compare(&a, &b).unwrap();
//! assert_eq!(metrics.differing_pixels, 0);
//! assert!(metrics.psnr.is_infinite());
//! ```

pub mod brand;
mod compare;
mod decoder;
pub mod deflate;
pub mod errors;
mod image;
pub mod inflate;
mod jpeg;
mod jpeg_encode;
#[cfg(test)]
mod jpeg_encode_tests;
mod mips;
#[cfg(test)]
mod mips_tests;
mod png;
mod reference;

pub use compare::{compare, diff_image, Metrics};
pub use decoder::{decoder_for, Jpeg, PictureDecoder, Png};
pub use image::Image;
pub use mips::{mip_chain, mip_count, MipLevel};
pub use png::encode_png;
pub use reference::{Outcome, ReferenceSet, Tolerance};
#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod jpeg_tests;
