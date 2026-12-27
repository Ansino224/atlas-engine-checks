//! Click-free changes (audio-system section 4): a value that moves to a new target in a straight
//! line over a time, never past either end.
//!
//! A [`Ramp`] counts output frames. The mixer reads it at the edges of sub-blocks of
//! `SUB_FRAMES` (32) frames ([`Ramp::advance`]) and draws a straight line between the two edges
//! frame by frame ([`frame_value`]), so a change of gain, pan, position or pitch takes
//! [`RAMP_MS`] and a start, a stop or a voice that becomes real or virtual fades over
//! [`FADE_MS`], whatever the block size.

/// Milliseconds a change of gain, pan, emitter position, bus gain or pitch takes.
pub const RAMP_MS: u32 = 5; // fixed: short enough to follow a moving source, long enough to hide the step (240 frames at 48 kHz)

/// Milliseconds a voice fades in when it starts or becomes real, and out when it stops, is
/// stolen or becomes virtual.
pub const FADE_MS: u32 = 3; // fixed: a few milliseconds removes the click and keeps an attack sharp (144 frames at 48 kHz)

/// Frames of a smoothing sub-block: ramps are read at its edges.
pub(crate) const SUB_FRAMES: usize = 32; // fixed: the smoothing sub-block of audio-system section 4

/// Output frames of `ms` milliseconds at `rate`, rounded up, at least 1.
pub(crate) fn frames_for_ms(rate: u32, ms: u32) -> u32 {
    let frames = (u64::from(rate) * u64::from(ms)).div_ceil(1000);
    u32::try_from(frames).unwrap_or(u32::MAX).max(1)
}

/// A value moving from `from` to `to` over `len` frames, `done` of them passed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ramp {
    from: f64,
    to: f64,
    len: u32,
    done: u32,
}

impl Ramp {
    /// A ramp resting at `value`.
    pub(crate) fn at(value: f64) -> Self {
        Self {
            from: value,
            to: value,
            len: 0,
            done: 0,
        }
    }

    /// The value now: on the line from `from` to `to`, never outside them.
    pub(crate) fn value(&self) -> f64 {
        if self.done >= self.len {
            return self.to;
        }
        let t = f64::from(self.done) / f64::from(self.len);
        let v = self.from + (self.to - self.from) * t;
        v.max(self.from.min(self.to)).min(self.from.max(self.to))
    }

    /// Where it is going.
    #[cfg(test)]
    pub(crate) fn target(&self) -> f64 {
        self.to
    }

    /// Moves towards `target` from the value now over `len` frames; the same target keeps the
    /// ramp as it is.
    pub(crate) fn set(&mut self, target: f64, len: u32) {
        if target.to_bits() == self.to.to_bits() {
            return;
        }
        self.from = self.value();
        self.to = target;
        self.len = len;
        self.done = 0;
    }

    /// Rests at `value` at once (no ramp).
    pub(crate) fn jump(&mut self, value: f64) {
        *self = Self::at(value);
    }

    /// Passes `frames` frames; the values at the start and at the end of them.
    pub(crate) fn advance(&mut self, frames: usize) -> (f64, f64) {
        let start = self.value();
        let frames = u32::try_from(frames).unwrap_or(u32::MAX);
        self.done = self.done.saturating_add(frames).min(self.len);
        (start, self.value())
    }

    /// At 0 and staying there.
    pub(crate) fn is_zero(&self) -> bool {
        self.to == 0.0 && self.value() == 0.0
    }
}

/// The value at frame `i` of a sub-block of `n` frames whose edges are `start` and `end`: a
/// straight line, never outside them.
pub(crate) fn frame_value(start: f32, end: f32, i: usize, n: usize) -> f32 {
    if start.to_bits() == end.to_bits() || n == 0 {
        return start;
    }
    let t = i as f32 / n as f32;
    (start + (end - start) * t)
        .max(start.min(end))
        .min(start.max(end))
}
