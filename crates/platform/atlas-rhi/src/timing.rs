//! GPU timestamps: how long each render or compute pass took on the GPU.
//!
//! A [`PassTimer`] holds a set of timestamp queries, two per pass (start and end). A pass is
//! recorded with [`Frame::render_pass_timed`] or [`Frame::compute_pass_timed`] and a [`PassTiming`] (one slot of the timer),
//! [`Frame::resolve_timer`] copies the timestamps into a buffer after the last pass, and
//! [`Gpu::read_timer`] waits for the GPU and returns the time of each slot in milliseconds. Reading
//! stalls until the frame has finished, so a timer is for measuring, not for every frame of a
//! shipped game. Not every adapter has timestamp queries ([`Gpu::supports_timestamps`]).

use atlas_core::{err, Result};

use crate::errors::{INVALID_SIZE, UNSUPPORTED};
use crate::frame::Frame;
use crate::{ComputePass, Gpu, PassDesc, RenderPass, RenderPassDesc};

/// Most passes one timer can hold.
// tunable: render.timing.max_passes (planned)
const MAX_PASSES: u32 = 2048;
/// Bytes of one timestamp.
// fixed: bytes per timestamp
const STAMP: u64 = 8;
/// Alignment of the buffer that queries are resolved into.
// fixed: requirement of the graphics API
const RESOLVE_ALIGNMENT: u64 = 256;

/// A set of timestamp queries for up to `capacity` passes.
pub struct PassTimer {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    staging: wgpu::Buffer,
    capacity: u32,
    /// Nanoseconds per timestamp tick.
    period: f32,
}

/// One slot of a [`PassTimer`]: where the start and end of one pass are written.
pub struct PassTiming<'a> {
    timer: &'a PassTimer,
    slot: u32,
}

impl PassTimer {
    /// How many passes the timer can time.
    #[must_use]
    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    /// The slot with this index, or `None` if it is outside the timer.
    #[must_use]
    pub fn slot(&self, index: u32) -> Option<PassTiming<'_>> {
        (index < self.capacity).then_some(PassTiming {
            timer: self,
            slot: index,
        })
    }
}

impl Gpu {
    /// Whether the adapter has timestamp queries (needed for [`Gpu::create_timer`]).
    #[must_use]
    pub fn supports_timestamps(&self) -> bool {
        self.timestamps
    }

    /// Creates a timer for up to `passes` passes.
    ///
    /// # Errors
    /// `ATL-RHI-0009` if the adapter has no timestamp queries or `passes` is above 2048;
    /// `ATL-RHI-0007` if `passes` is 0.
    pub fn create_timer(&self, passes: u32) -> Result<PassTimer> {
        if !self.timestamps {
            return Err(err!(
                UNSUPPORTED,
                what = "pass timing",
                detail = "this adapter has no timestamp queries"
            ));
        }
        if passes == 0 {
            return Err(err!(
                INVALID_SIZE,
                width = 0,
                height = 0,
                what = "pass timer"
            ));
        }
        if passes > MAX_PASSES {
            return Err(err!(
                UNSUPPORTED,
                what = "pass timing",
                detail = format!("{passes} passes (at most {MAX_PASSES})")
            ));
        }
        let bytes = u64::from(passes) * 2 * STAMP;
        let padded = bytes.div_ceil(RESOLVE_ALIGNMENT) * RESOLVE_ALIGNMENT;
        let queries = self.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("pass timer"),
            ty: wgpu::QueryType::Timestamp,
            count: passes * 2,
        });
        let resolved = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pass timer resolve"),
            size: padded,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pass timer readback"),
            size: padded,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(PassTimer {
            queries,
            resolved,
            staging,
            capacity: passes,
            period: self.queue.get_timestamp_period(),
        })
    }

    /// Waits for the GPU and returns the time of the first `passes` slots, in milliseconds. The
    /// frame must have been submitted after [`Frame::resolve_timer`].
    ///
    /// # Errors
    /// `ATL-RHI-0004` if the timestamps cannot be read.
    pub fn read_timer(&self, timer: &PassTimer, passes: u32) -> Result<Vec<f64>> {
        let count = passes.min(timer.capacity);
        let bytes = self.map_and_copy(&timer.staging)?;
        let stamps: Vec<u64> = bytes
            .chunks_exact(8)
            .map(|c| u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
            .collect();
        Ok((0..count as usize)
            .map(|i| ticks_to_ms(stamps[2 * i], stamps[2 * i + 1], timer.period))
            .collect())
    }
}

/// The time between two timestamps in milliseconds, given the nanoseconds per tick. A counter
/// that wrapped gives an end before the start: that reports no time.
pub(crate) fn ticks_to_ms(start: u64, end: u64, period_ns: f32) -> f64 {
    end.saturating_sub(start) as f64 * f64::from(period_ns) / 1.0e6
}

impl Frame {
    /// Begins a render pass whose start and end are timed into `timing`.
    pub fn render_pass_timed<'a>(
        &'a mut self,
        desc: &PassDesc<'a>,
        timing: &PassTiming<'a>,
    ) -> RenderPass<'a> {
        let writes = wgpu::RenderPassTimestampWrites {
            query_set: &timing.timer.queries,
            beginning_of_pass_write_index: Some(timing.slot * 2),
            end_of_pass_write_index: Some(timing.slot * 2 + 1),
        };
        self.render_pass_with(desc, Some(writes))
    }

    /// [`Frame::begin_pass`] with its start and end timed into `timing`.
    ///
    /// # Errors
    /// As [`Frame::begin_pass`].
    pub fn begin_pass_timed<'a>(
        &'a mut self,
        gpu: &Gpu,
        desc: &RenderPassDesc<'_>,
        timing: &PassTiming<'_>,
    ) -> Result<RenderPass<'a>> {
        crate::frame::check_pass(gpu, desc)?;
        let writes = wgpu::RenderPassTimestampWrites {
            query_set: &timing.timer.queries,
            beginning_of_pass_write_index: Some(timing.slot * 2),
            end_of_pass_write_index: Some(timing.slot * 2 + 1),
        };
        Ok(self.record(desc, Some(writes)))
    }

    /// [`Frame::compute_pass`] with its start and end timed into `timing`.
    pub fn compute_pass_timed(&mut self, timing: &PassTiming<'_>) -> ComputePass<'_> {
        self.compute_pass_with(Some(wgpu::ComputePassTimestampWrites {
            query_set: &timing.timer.queries,
            beginning_of_pass_write_index: Some(timing.slot * 2),
            end_of_pass_write_index: Some(timing.slot * 2 + 1),
        }))
    }

    /// Copies the timestamps of the first `passes` slots out of the queries, so they can be
    /// read after the frame is submitted. Call it after the last timed pass.
    pub fn resolve_timer(&mut self, timer: &PassTimer, passes: u32) {
        let count = passes.min(timer.capacity) * 2;
        if count == 0 {
            return;
        }
        self.encoder
            .resolve_query_set(&timer.queries, 0..count, &timer.resolved, 0);
        self.encoder.copy_buffer_to_buffer(
            &timer.resolved,
            0,
            &timer.staging,
            0,
            u64::from(count) * STAMP,
        );
    }
}
