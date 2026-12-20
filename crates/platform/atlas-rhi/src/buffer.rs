//! GPU buffers.

use std::ops::BitOr;

use crate::Gpu;

/// Rounds `value` up to a multiple of `alignment` (a power of two).
pub(crate) fn align_up(value: u64, alignment: u64) -> u64 {
    (value + alignment - 1) & !(alignment - 1)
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

    fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub(crate) fn to_wgpu(self) -> wgpu::BufferUsages {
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
}

impl Gpu {
    /// Creates a buffer holding `data`. The allocation is padded to a multiple of 4 bytes; the
    /// padding is never visible through [`Buffer::size`] or [`Gpu::read_buffer`].
    #[must_use]
    pub fn create_buffer_with(&self, label: &str, usage: BufferUsage, data: &[u8]) -> Buffer {
        let size = data.len() as u64;
        let padded = align_up(size.max(1), wgpu::COPY_BUFFER_ALIGNMENT);
        let inner = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: padded,
            usage: usage.to_wgpu(),
            mapped_at_creation: false,
        });
        let mut contents = data.to_vec();
        contents.resize(usize::try_from(padded).unwrap_or(data.len()), 0);
        self.queue.write_buffer(&inner, 0, &contents);
        Buffer { inner, size }
    }

    /// Writes `data` at `offset`. Both must be multiples of 4 (a graphics API rule; a violation
    /// is reported through [`Gpu::take_errors`]).
    pub fn write_buffer(&self, buffer: &Buffer, offset: u64, data: &[u8]) {
        if !data.is_empty() {
            self.queue.write_buffer(&buffer.inner, offset, data);
        }
    }
}
