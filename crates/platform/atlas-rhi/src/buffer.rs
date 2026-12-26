//! GPU buffers.

use std::ops::{BitOr, Range};

use atlas_core::{err, Result};

use crate::errors::{INVALID_INDIRECT, UNSUPPORTED};
use crate::Gpu;

/// Alignment of the offset of indirect arguments.
// fixed: requirement of the graphics API
const INDIRECT_ALIGNMENT: u64 = 4;

/// Rounds `value` up to a multiple of `alignment` (a power of two).
pub(crate) fn align_up(value: u64, alignment: u64) -> u64 {
    (value + alignment - 1) & !(alignment - 1)
}

/// The bytes of `words` as the GPU reads them.
fn bytes_of<const WORDS: usize, const BYTES: usize>(words: [u32; WORDS]) -> [u8; BYTES] {
    let mut bytes = [0; BYTES];
    for (to, from) in bytes.chunks_exact_mut(4).zip(words) {
        to.copy_from_slice(&from.to_le_bytes());
    }
    bytes
}

/// How a buffer will be used (combine with `|`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferUsage(u8);

impl BufferUsage {
    /// Vertex data.
    pub const VERTEX: Self = Self(1);
    /// Index data (`u32` indices).
    pub const INDEX: Self = Self(2);
    /// Uniform data.
    pub const UNIFORM: Self = Self(4);
    /// Storage data readable and writable by shaders.
    pub const STORAGE: Self = Self(8);
    /// Source of copies (needed to read the buffer back).
    pub const COPY_SRC: Self = Self(16);
    /// Arguments of indirect dispatches and draws.
    pub const INDIRECT: Self = Self(32);

    fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The usages of the graphics library, without `INDIRECT`: a device may refuse that one
    /// ([`Gpu::indirect_or_plain`]).
    fn to_wgpu(self) -> wgpu::BufferUsages {
        let mut usage = wgpu::BufferUsages::COPY_DST;
        for (flag, wgpu_flag) in [
            (Self::VERTEX, wgpu::BufferUsages::VERTEX),
            (Self::INDEX, wgpu::BufferUsages::INDEX),
            (Self::UNIFORM, wgpu::BufferUsages::UNIFORM),
            (Self::STORAGE, wgpu::BufferUsages::STORAGE),
            (Self::COPY_SRC, wgpu::BufferUsages::COPY_SRC),
        ] {
            if self.contains(flag) {
                usage |= wgpu_flag;
            }
        }
        usage
    }
}

impl BitOr for BufferUsage {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// A GPU buffer.
pub struct Buffer {
    pub(crate) inner: wgpu::Buffer,
    size: u64,
    usage: BufferUsage,
    /// Why the device refused the [`BufferUsage::INDIRECT`] the buffer was asked with.
    pub(crate) refused: Option<String>,
}

impl Buffer {
    /// Returns the logical size in bytes.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Size of the allocation: the logical size rounded up to the copy alignment (4 bytes).
    pub(crate) fn padded_size(&self) -> u64 {
        align_up(self.size, wgpu::COPY_BUFFER_ALIGNMENT)
    }

    /// Checks that `bytes` bytes of arguments at `offset` can be read by an indirect `what`.
    pub(crate) fn check_indirect(&self, what: &str, offset: u64, bytes: u64) -> Result<()> {
        if let Some(reason) = &self.refused {
            return Err(err!(
                UNSUPPORTED,
                what = format!("indirect {what}"),
                detail = format!("this device refused a buffer of indirect arguments ({reason})")
            ));
        }
        let detail = if !self.usage.contains(BufferUsage::INDIRECT) {
            "the buffer was made without BufferUsage::INDIRECT".to_owned()
        } else if !offset.is_multiple_of(INDIRECT_ALIGNMENT) {
            format!("the offset {offset} is not a multiple of {INDIRECT_ALIGNMENT}")
        } else if self
            .size
            .checked_sub(bytes)
            .is_none_or(|last| offset > last)
        {
            format!(
                "{bytes} bytes of arguments at offset {offset} do not fit in the {} bytes of the buffer",
                self.size
            )
        } else {
            return Ok(());
        };
        Err(err!(INVALID_INDIRECT, what = what, detail = detail))
    }
}

impl Gpu {
    /// Creates a buffer holding `data`. The allocation is padded to a multiple of 4 bytes; the
    /// padding is never visible through [`Buffer::size`] or [`Gpu::read_buffer`]. On a device
    /// that cannot run indirect calls a [`BufferUsage::INDIRECT`] buffer keeps its other usages,
    /// and each indirect call that reads it is refused (`ATL-RHI-0009`).
    #[must_use]
    pub fn create_buffer_with(&self, label: &str, usage: BufferUsage, data: &[u8]) -> Buffer {
        let size = data.len() as u64;
        let padded = align_up(size.max(1), wgpu::COPY_BUFFER_ALIGNMENT);
        let make = |extra| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: padded,
                usage: usage.to_wgpu() | extra,
                mapped_at_creation: false,
            })
        };
        let (inner, refused) = if usage.contains(BufferUsage::INDIRECT) {
            self.indirect_or_plain(make)
        } else {
            (make(wgpu::BufferUsages::empty()), None)
        };
        let mut contents = data.to_vec();
        contents.resize(usize::try_from(padded).unwrap_or(data.len()), 0);
        self.queue.write_buffer(&inner, 0, &contents);
        Buffer {
            inner,
            size,
            usage,
            refused,
        }
    }

    /// The buffer `make` gives with the `INDIRECT` usage, or, when the device refuses that one,
    /// the buffer it gives without and the reason.
    pub(crate) fn indirect_or_plain(
        &self,
        make: impl Fn(wgpu::BufferUsages) -> wgpu::Buffer,
    ) -> (wgpu::Buffer, Option<String>) {
        let (inner, error) = self.caught(|| make(wgpu::BufferUsages::INDIRECT));
        match error {
            None => (inner, None),
            Some(error) => (make(wgpu::BufferUsages::empty()), Some(error.to_string())),
        }
    }

    /// Whether an indirect draw of this device may start at an instance other than 0. Where it
    /// may not, the graphics library skips a draw whose arguments say so.
    #[must_use]
    pub fn supports_indirect_first_instance(&self) -> bool {
        self.device
            .features()
            .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
    }

    /// The arguments of one [`crate::RenderPass::draw_indirect`], as the four `u32` a shader
    /// writes: vertex count, instance count, first vertex, first instance.
    ///
    /// # Errors
    /// `ATL-RHI-0009` for a first instance other than 0 where the device cannot start at it
    /// ([`Gpu::supports_indirect_first_instance`]).
    pub fn draw_args(&self, vertices: Range<u32>, instances: Range<u32>) -> Result<[u8; 16]> {
        self.check_first_instance(instances.start)?;
        Ok(bytes_of([
            vertices.end.saturating_sub(vertices.start),
            instances.end.saturating_sub(instances.start),
            vertices.start,
            instances.start,
        ]))
    }

    /// The arguments of one [`crate::RenderPass::draw_indexed_indirect`], as the five 32-bit
    /// words a shader writes: index count, instance count, first index, `base_vertex` (an `i32`
    /// added to each index), first instance.
    ///
    /// # Errors
    /// As [`Gpu::draw_args`].
    pub fn draw_indexed_args(
        &self,
        indices: Range<u32>,
        base_vertex: i32,
        instances: Range<u32>,
    ) -> Result<[u8; 20]> {
        self.check_first_instance(instances.start)?;
        Ok(bytes_of([
            indices.end.saturating_sub(indices.start),
            instances.end.saturating_sub(instances.start),
            indices.start,
            base_vertex.cast_unsigned(),
            instances.start,
        ]))
    }

    fn check_first_instance(&self, first: u32) -> Result<()> {
        if first == 0 || self.supports_indirect_first_instance() {
            return Ok(());
        }
        Err(err!(
            UNSUPPORTED,
            what = "indirect draw",
            detail = format!(
                "first instance {first} (this device starts indirect draws at instance 0 only)"
            )
        ))
    }

    /// Writes `data` at `offset`. Both must be multiples of 4 (a graphics API rule; a violation
    /// is reported through [`Gpu::take_errors`]).
    pub fn write_buffer(&self, buffer: &Buffer, offset: u64, data: &[u8]) {
        if !data.is_empty() {
            self.queue.write_buffer(&buffer.inner, offset, data);
        }
    }
}
