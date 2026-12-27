//! One playing sound: its source, its place in the source (the resampler), its parameters and
//! the ramps that move its gains and pitch without a click.
//!
//! **Position**: `step = source rate / output rate * pitch` source frames per output frame; the
//! position is a whole frame `base` and a fraction (`f64`). A voice keeps a window of the source
//! frames from `base - VOICE_REACH + 1` to `base + VOICE_REACH` (stored twice, so the taps of
//! any position are one contiguous slice).
//!
//! **Resampler**: at pitch 1 and a fraction of 0 (a clip at the mixer's rate, see
//! `Mixer::preload`) the voice copies its frames. Otherwise it reads the window through the
//! voice kernel of `sinc.rs`, stretched by `step` when it lowers the rate (at most by
//! `MAX_STRETCH`).
//!
//! **Ramps** (audio-system section 4): the mixer sets the voice's target gains at the start of
//! each block ([`Voice::begin_block`]); the gains and the step move to their targets over
//! `RAMP_MS`, read at the edges of sub-blocks of `SUB_FRAMES` frames with a straight line
//! between them. A voice that starts, stops or turns real or virtual fades over `FADE_MS`. A
//! voice whose gains rest at 0 (virtual, or a gain of 0) is not rendered: its position moves on
//! by whole frames and the window is read again when it is heard.

use atlas_core::Result;

use crate::ramp::{frame_value, Ramp, SUB_FRAMES};
use crate::sinc::{Kernel, MAX_STRETCH, VOICE_REACH};
use crate::spatial::{attenuation, balance_gains, pan_gains, spatial_pan, Listener};
use crate::stream::Source;
use crate::PlayParams;

/// Frames in the window (each side of the position, `VOICE_REACH`).
const WINDOW: usize = 2 * VOICE_REACH; // fixed: derived, the reach on each side

/// Ramp lengths in output frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lens {
    /// A change of gain, pan, position or pitch (`RAMP_MS`).
    pub(crate) ramp: u32,
    /// A start, a stop, or a voice that turns real or virtual (`FADE_MS`).
    pub(crate) fade: u32,
}

/// A voice of the mixer.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of one voice (layout, window, heard, ended, budget, stopping)"
)]
pub(crate) struct Voice {
    pub(crate) id: u64,
    pub(crate) params: PlayParams,
    source: Source,
    stereo: bool,
    /// Source frames per output frame.
    step: Ramp,
    /// Position after `base`, 0 to 1.
    frac: f64,
    /// The window, twice: frame `base - VOICE_REACH + 1 + k` is at `start + k` and
    /// `start + k - WINDOW` (whichever is in range).
    window: Box<[[f32; 2]]>,
    start: usize,
    /// The kernel weights of the current frame (kept to avoid clearing a buffer per frame).
    weights: Box<[f32]>,
    /// Source frames passed since the start (whole).
    base: u64,
    /// The first frame the source did not give (a sound that does not loop).
    end: Option<u64>,
    /// The window holds the frames around `base` and the source is at
    /// `base + VOICE_REACH + 1`; otherwise the source is at `base`.
    filled: bool,
    /// Left and right gains.
    gains: [Ramp; 2],
    /// Heard in the last block.
    was_audible: bool,
    pub(crate) ended: bool,
    pub(crate) real: bool,
    /// Stopped or stolen: fading out, then dropped.
    pub(crate) stopping: bool,
}

/// Source frames per output frame.
fn step_for(source_rate: u32, rate: u32, pitch: f32) -> f64 {
    f64::from(source_rate) / f64::from(rate) * f64::from(pitch)
}

impl Voice {
    /// A voice that reads its first frames now, silent until its first block fades it in; a
    /// sound with no frame ends at once.
    pub(crate) fn new(id: u64, source: Source, params: PlayParams, rate: u32) -> Result<Self> {
        let step = step_for(source.rate(), rate, params.pitch);
        let mut voice = Self {
            id,
            stereo: source.channels() == 2,
            source,
            params,
            step: Ramp::at(step),
            frac: 0.0,
            window: vec![[0.0; 2]; 2 * WINDOW].into_boxed_slice(),
            start: 0,
            weights: vec![0.0; WINDOW].into_boxed_slice(),
            base: 0,
            end: None,
            filled: false,
            gains: [Ramp::at(0.0); 2],
            was_audible: false,
            ended: false,
            real: true,
            stopping: false,
        };
        voice.fill()?;
        Ok(voice)
    }

    /// Follows a new output rate at once (a device opened at its own rate).
    pub(crate) fn set_rate(&mut self, rate: u32) {
        self.step
            .jump(step_for(self.source.rate(), rate, self.params.pitch));
    }

    /// Moves to the step of the voice's pitch at `rate` over `len` frames.
    pub(crate) fn retarget_pitch(&mut self, rate: u32, len: u32) {
        self.step
            .set(step_for(self.source.rate(), rate, self.params.pitch), len);
    }

    /// How loud it is before its bus: its gain times the distance curve.
    pub(crate) fn audibility(&self, listener: &Listener) -> f32 {
        let distance = self.params.emitter.map_or(1.0, |e| {
            attenuation(
                (e.position - listener.position).length(),
                e.min_distance,
                e.range,
            )
        });
        self.params.gain * distance
    }

    /// Source frames passed since the start (tests read it).
    #[cfg(test)]
    pub(crate) fn position(&self) -> f64 {
        self.base as f64 + self.frac
    }

    /// The left and right gains its parameters ask for now.
    fn target_gains(&self, listener: &Listener) -> [f32; 2] {
        if let Some(e) = self.params.emitter {
            let (l, r) = pan_gains(spatial_pan(listener, e.position));
            let g = self.audibility(listener);
            [l * g, r * g]
        } else {
            let (l, r) = if self.stereo {
                balance_gains(self.params.pan)
            } else {
                pan_gains(self.params.pan)
            };
            [l * self.params.gain, r * self.params.gain]
        }
    }

    /// Sets the targets of the block: its gains while it is real and not stopping, otherwise
    /// 0; turning heard or unheard fades, any other change ramps.
    pub(crate) fn begin_block(&mut self, listener: &Listener, lens: Lens) {
        let audible = self.real && !self.stopping;
        let len = if audible == self.was_audible {
            lens.ramp
        } else {
            lens.fade
        };
        self.was_audible = audible;
        let target = if audible {
            self.target_gains(listener)
        } else {
            [0.0; 2]
        };
        for (ramp, value) in self.gains.iter_mut().zip(target) {
            ramp.set(f64::from(value), len);
        }
    }

    /// Its gains rest at 0: nothing to render.
    pub(crate) fn silent(&self) -> bool {
        self.gains.iter().all(Ramp::is_zero)
    }

    /// Writes `frame` at window slot `slot` (and its copy).
    fn put(&mut self, slot: usize, frame: [f32; 2]) {
        for at in [slot, slot + WINDOW] {
            if let Some(s) = self.window.get_mut(at) {
                *s = frame;
            }
        }
    }

    /// The next frame of the source, frame `index` of the sound; silence after its end.
    fn read(&mut self, index: u64) -> Result<[f32; 2]> {
        if self.end.is_some() {
            return Ok([0.0; 2]);
        }
        let frame = self.source.next_frame(self.params.looping)?;
        if frame.is_none() {
            self.end = Some(index);
        }
        Ok(frame.unwrap_or([0.0; 2]))
    }

    fn check_end(&mut self) {
        if self.end.is_some_and(|end| self.base >= end) {
            self.ended = true;
        }
    }

    /// Reads the window around `base` from a source at `base` (the frames before are silence:
    /// a start, or a voice heard again, which fades in).
    fn fill(&mut self) -> Result<()> {
        self.start = 0;
        let base = self.base;
        for slot in 0..WINDOW {
            let frame = match (slot + 1).checked_sub(VOICE_REACH) {
                Some(ahead) => self.read(base + ahead as u64)?,
                None => [0.0; 2],
            };
            self.put(slot, frame);
        }
        self.filled = true;
        self.check_end();
        Ok(())
    }

    /// Moves the window one frame on.
    fn push(&mut self) -> Result<()> {
        let frame = self.read(self.base + VOICE_REACH as u64 + 1)?;
        self.put(self.start, frame);
        self.start = (self.start + 1) % WINDOW;
        self.base += 1;
        Ok(())
    }

    /// Passes `frames` output frames without rendering them (a voice not heard).
    pub(crate) fn skip(&mut self, frames: usize) -> Result<()> {
        let (s0, s1) = self.step.advance(frames);
        let total = self.frac + (s0 + s1) * 0.5 * frames as f64;
        let whole = total.floor();
        self.frac = total - whole;
        let whole = whole as u64;
        let reach = VOICE_REACH as u64;
        if self.filled && whole <= reach {
            for _ in 0..whole {
                self.push()?;
            }
            self.check_end();
            return Ok(());
        }
        // Park the source at the new position: it is `reach + 1` frames ahead when filled.
        let skip = if self.filled {
            whole - reach - 1
        } else {
            whole
        };
        if self.end.is_some() || !self.source.skip(skip, self.params.looping) {
            self.ended = true;
        }
        self.base += whole;
        self.filled = false;
        Ok(())
    }

    /// The frame at the position: a copy at a step of 1 on a whole frame, otherwise the kernel
    /// stretched by `stretch` (`reach` taps each side).
    fn sample(&mut self, kernel: &Kernel, copy: bool, stretch: f32, reach: usize) -> [f32; 2] {
        let center = self.start + VOICE_REACH - 1;
        if copy && self.frac == 0.0 {
            return self.window.get(center).copied().unwrap_or([0.0; 2]);
        }
        let first = center + 1 - reach;
        let (Some(taps), Some(weights)) = (
            self.window.get(first..first + 2 * reach),
            self.weights.get_mut(..2 * reach),
        ) else {
            return [0.0; 2];
        };
        // The weights first (independent of each other), then the sums in four fixed lanes.
        let c = 1.0 / stretch;
        kernel.weights(c, self.frac as f32, weights);
        let mut lanes = [[0.0_f32; 2]; 4];
        if self.stereo {
            for (k, (frame, w)) in taps.iter().zip(weights.iter()).enumerate() {
                let lane = &mut lanes[k % 4];
                lane[0] += frame[0] * w;
                lane[1] += frame[1] * w;
            }
        } else {
            for (k, (frame, w)) in taps.iter().zip(weights.iter()).enumerate() {
                lanes[k % 4][0] += frame[0] * w;
            }
        }
        let sum = |ch: usize| ((lanes[0][ch] + lanes[1][ch]) + (lanes[2][ch] + lanes[3][ch])) * c;
        let left = sum(0);
        [left, if self.stereo { sum(1) } else { left }]
    }

    /// Adds `out.len() / 2` interleaved stereo frames of the voice, through its gain ramps,
    /// into `out`.
    pub(crate) fn render(&mut self, out: &mut [f32], kernel: &Kernel) -> Result<()> {
        if !self.filled {
            self.fill()?;
        }
        let spatial = self.params.emitter.is_some();
        for sub in out.chunks_mut(SUB_FRAMES * 2) {
            let n = sub.len() / 2;
            let (l0, l1) = self.gains[0].advance(n);
            let (r0, r1) = self.gains[1].advance(n);
            let (l0, l1, r0, r1) = (l0 as f32, l1 as f32, r0 as f32, r1 as f32);
            let (s0, s1) = self.step.advance(n);
            let step = (s0 + s1) * 0.5;
            let stretch = step.clamp(1.0, MAX_STRETCH as f64);
            let reach = ((kernel.half() as f64 * stretch).ceil() as usize).min(VOICE_REACH);
            let copy = step.to_bits() == 1.0_f64.to_bits();
            for (i, frame) in sub.chunks_exact_mut(2).enumerate() {
                if self.ended {
                    return Ok(());
                }
                let (gl, gr) = (frame_value(l0, l1, i, n), frame_value(r0, r1, i, n));
                let [a, b] = self.sample(kernel, copy, stretch as f32, reach);
                if spatial {
                    let mono = (a + b) * 0.5;
                    frame[0] += mono * gl;
                    frame[1] += mono * gr;
                } else {
                    frame[0] += a * gl;
                    frame[1] += b * gr;
                }
                self.frac += step;
                if self.frac >= 1.0 {
                    let whole = self.frac.floor();
                    self.frac -= whole;
                    for _ in 0..whole as u64 {
                        self.push()?;
                    }
                    self.check_end();
                }
            }
        }
        Ok(())
    }
}
