//! The key of a pipeline (materials-and-shaders 6.3): three words of fixed fields. Equal keys are
//! the same pipeline in a run and across runs, so it is also what a warm-up manifest and a cache
//! name one by.

use atlas_core::{AtlasError, Result};

/// The version of the composer and of `naga`, which decide the text a pipeline is made from. A
/// test holds it to `Cargo.lock`.
pub const COMPILER: &str = "composer 2, naga 30.0.1"; // fixed: raised when the composer writes other text

/// What a pipeline is made from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct PipelineKey {
    /// The hash of the composed shader: the type, the engine's template and the choices of the
    /// `static` options.
    pub shader: u64,
    /// The bits of the `specialize` options, the others at 0.
    pub options: u32,
    /// The hash of [`COMPILER`].
    pub compiler: u32,
    /// The vertex attributes, a bit per shader location.
    pub vertex: u16,
    /// The pass: 0 is the lit one.
    pub pass: u8,
    /// 0 is opaque or masked, 1 blended.
    pub blend: u8,
    /// The faces left out: 0 back, 1 front, 2 none.
    pub cull: u8,
    /// The features of the frame.
    pub frame: u8,
    /// The code of the colour format.
    pub color: u8,
    /// The code of the depth format.
    pub depth: u8,
    /// Samples per pixel.
    pub samples: u8,
}

impl PipelineKey {
    /// The three words, no field over another.
    ///
    /// # Errors
    /// An internal error naming a field with a value its bits do not hold; no pipeline of the
    /// engine has one.
    pub fn words(&self) -> Result<[u64; 3]> {
        let mut last = 0_u64;
        let mut shift = 0_u32;
        // The width of each field is part of the key: a change makes another key.
        for (name, value, width) in [
            ("vertex", u64::from(self.vertex), 16_u32),
            ("pass", u64::from(self.pass), 4),
            ("blend", u64::from(self.blend), 2),
            ("cull", u64::from(self.cull), 2),
            ("frame", u64::from(self.frame), 6),
            ("color", u64::from(self.color), 8),
            ("depth", u64::from(self.depth), 8),
            ("samples", u64::from(self.samples), 5),
        ] {
            if value >> width != 0 {
                return Err(AtlasError::Internal(format!(
                    "the field `{name}` of a pipeline key is {value}, over its {width} bits"
                )));
            }
            last |= value << shift;
            shift += width;
        }
        let options = u64::from(self.options) | (u64::from(self.compiler) << 32);
        Ok([self.shader, options, last])
    }
}
