//! The own QOA codec (AU-P3), written from the public specification ("The Quite OK Audio Format
//! Specification", qoaformat.org, 2023; the MIT reference was read as a specification, no code
//! taken).
//!
//! A file is `qoaf`, the samples per channel (`u32`, big-endian; 0 for a stream of unknown
//! length), then frames. A frame is a header (channels `u8`, rate `u24`, samples `u16`, size
//! `u16`), per channel the state of a 4-tap LMS predictor (four history and four weight `i16`),
//! then up to 256 slices per channel, interleaved by channel. A slice is a `u64`: a 4-bit scale
//! factor and twenty 3-bit residuals. Decoding is integer arithmetic only, so a QOA file decodes
//! to the same samples on every machine: the importer cooks effects to it for that reason.
//!
//! The encoder tries the 16 scale factors per slice and keeps the one with the least squared
//! error, with a penalty on large predictor weights (the idea of the reference) so the weights
//! stay inside the `i16` the frame header stores; at each frame it continues from the stored
//! (clamped) state, so encoder and decoder never drift.

use atlas_core::{err, AtlasError, Result};

use crate::clip::{check_layout, Clip};
use crate::decoder::{check_sound, Decoder};
use crate::errors::BAD_QOA;
use crate::wav::to_i16;

/// The version of the QOA format this build reads and writes (the 2023 specification; the
/// magic carries no version, so the format registry's fixtures pin it).
pub const QOA_VERSION: u32 = 1; // fixed: the one published version of the specification
/// The magic of a QOA file.
const MAGIC: &[u8; 4] = b"qoaf"; // fixed: the specification
/// Samples per channel in a slice.
const SLICE_LEN: usize = 20; // fixed: the specification
/// Slices per channel in a full frame.
const SLICES_PER_FRAME: usize = 256; // fixed: the specification
/// Samples per channel in a full frame.
const FRAME_LEN: usize = SLICE_LEN * SLICES_PER_FRAME; // fixed: the specification
/// Bytes of a frame header.
const FRAME_HEADER: usize = 8; // fixed: the specification
/// Bytes of one channel's LMS state.
const LMS_BYTES: usize = 16; // fixed: four history and four weight i16
/// The channels a QOA file may have.
const MAX_CHANNELS: u8 = 8; // fixed: the specification's limit (the engine plays 1 or 2)
/// The weights a new stream starts with.
const START_WEIGHTS: [i32; 4] = [0, 0, -(1 << 13), 1 << 14]; // fixed: the specification

/// `round((s + 1) ^ 2.75)` for the 16 scale factors.
pub(crate) const SCALEFACTOR: [i32; 16] = [
    1, 7, 21, 45, 84, 138, 211, 304, 421, 562, 731, 928, 1157, 1419, 1715, 2048,
]; // fixed: the specification (checked exactly in the tests)
/// The 8 residual values of each scale factor:
/// `round(scalefactor * [0.75, -0.75, 2.5, -2.5, 4.5, -4.5, 7, -7])`, half away from zero.
pub(crate) const DEQUANT: [[i32; 8]; 16] = dequant(); // fixed: derived from SCALEFACTOR
/// The residual code of a scaled residual clamped to -8..=8 (index = value + 8): the code whose
/// dequantised value is nearest.
const QUANT: [u8; 17] = [7, 7, 7, 5, 5, 3, 3, 1, 0, 0, 2, 2, 4, 4, 6, 6, 6]; // fixed: from the dequant values

const fn dequant() -> [[i32; 8]; 16] {
    let mut out = [[0; 8]; 16];
    let mut s = 0;
    while s < 16 {
        let sf = SCALEFACTOR[s];
        // Positive halves round up: (3 sf + 2) / 4 = round(0.75 sf), and so on.
        let values = [(3 * sf + 2) / 4, (5 * sf + 1) / 2, (9 * sf + 1) / 2, 7 * sf];
        let mut k = 0;
        while k < 4 {
            out[s][2 * k] = values[k];
            out[s][2 * k + 1] = -values[k];
            k += 1;
        }
        s += 1;
    }
    out
}

/// The 4-tap least-mean-squares predictor of one channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lms {
    history: [i32; 4],
    weights: [i32; 4],
}

impl Lms {
    fn predict(&self) -> i32 {
        let mut sum = 0i32;
        for i in 0..4 {
            sum = sum.wrapping_add(self.weights[i].wrapping_mul(self.history[i]));
        }
        sum >> 13
    }

    fn update(&mut self, sample: i32, residual: i32) {
        let delta = residual >> 4;
        for i in 0..4 {
            let step = if self.history[i] < 0 { -delta } else { delta };
            self.weights[i] = self.weights[i].wrapping_add(step);
        }
        self.history = [self.history[1], self.history[2], self.history[3], sample];
    }
}

fn bad(name: &str, reason: impl std::fmt::Display) -> AtlasError {
    err!(BAD_QOA, name = name, reason = reason)
}

fn be16(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

/// What a frame header says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FrameHeader {
    channels: u8,
    rate: u32,
    samples: usize,
    size: usize,
}

/// Reads and checks the frame header at `at`: the layout, the sample count against what is left
/// and the size against the samples.
fn frame_header(name: &str, bytes: &[u8], at: usize, left: Option<u64>) -> Result<FrameHeader> {
    let h = bytes
        .get(at..at + FRAME_HEADER)
        .ok_or_else(|| bad(name, "the file ends inside a frame header"))?;
    let channels = h[0];
    let rate = u32::from_be_bytes([0, h[1], h[2], h[3]]);
    let samples = usize::from(be16(h, 4));
    let size = usize::from(be16(h, 6));
    if channels == 0 || channels > MAX_CHANNELS {
        return Err(bad(name, format!("a frame has {channels} channels")));
    }
    check_sound(name, "QOA", rate, u16::from(channels))?;
    if samples == 0 || samples > FRAME_LEN || left.is_some_and(|l| samples as u64 > l) {
        return Err(bad(name, format!("a frame says {samples} samples")));
    }
    let slices = samples.div_ceil(SLICE_LEN);
    let expected = FRAME_HEADER + usize::from(channels) * (LMS_BYTES + 8 * slices);
    if size != expected {
        return Err(bad(
            name,
            format!("a frame says {size} bytes, its samples need {expected}"),
        ));
    }
    if bytes.len() < at + size {
        return Err(bad(name, "the file ends inside a frame"));
    }
    Ok(FrameHeader {
        channels,
        rate,
        samples,
        size,
    })
}

/// Decodes the frame at `at` (its header already checked) and appends its samples, interleaved.
fn decode_frame(bytes: &[u8], at: usize, header: &FrameHeader, out: &mut Vec<i16>) {
    let channels = usize::from(header.channels);
    let mut lms = [Lms {
        history: [0; 4],
        weights: START_WEIGHTS,
    }; 2];
    let mut pos = at + FRAME_HEADER;
    for state in lms.iter_mut().take(channels) {
        for i in 0..4 {
            state.history[i] = i32::from(be16(bytes, pos + 2 * i).cast_signed());
            state.weights[i] = i32::from(be16(bytes, pos + 8 + 2 * i).cast_signed());
        }
        pos += LMS_BYTES;
    }
    let start = out.len();
    out.resize(start + header.samples * channels, 0);
    let frame = &mut out[start..];
    for first in (0..header.samples).step_by(SLICE_LEN) {
        let len = SLICE_LEN.min(header.samples - first);
        for (c, state) in lms.iter_mut().take(channels).enumerate() {
            let mut slice = u64::from_be_bytes([
                bytes[pos],
                bytes[pos + 1],
                bytes[pos + 2],
                bytes[pos + 3],
                bytes[pos + 4],
                bytes[pos + 5],
                bytes[pos + 6],
                bytes[pos + 7],
            ]);
            pos += 8;
            let sf = (slice >> 60) as usize;
            slice <<= 4;
            for i in 0..len {
                let code = (slice >> 61) as usize;
                slice <<= 3;
                let residual = DEQUANT[sf][code];
                let sample = state
                    .predict()
                    .wrapping_add(residual)
                    .clamp(i32::from(i16::MIN), i32::from(i16::MAX));
                state.update(sample, residual);
                frame[(first + i) * channels + c] = sample as i16;
            }
        }
    }
}

/// The file header: samples per channel (`None` for a stream), and the first frame's layout.
fn file_header(name: &str, bytes: &[u8]) -> Result<(Option<u64>, FrameHeader)> {
    if bytes.get(..4) != Some(MAGIC) {
        return Err(bad(name, "it does not start with qoaf"));
    }
    let total = bytes
        .get(4..8)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| bad(name, "the file ends inside its header"))?;
    let total = (total > 0).then_some(u64::from(total));
    let first = frame_header(name, bytes, 8, total)?;
    Ok((total, first))
}

/// Decodes a whole QOA file to 16-bit samples: rate, channels, interleaved samples.
#[cfg(test)]
pub(crate) fn decode_i16(name: &str, bytes: &[u8]) -> Result<(u32, u16, Vec<i16>)> {
    let mut decoder = QoaDecoder::new(name, bytes)?;
    let mut out = Vec::new();
    while decoder.next_frame(&mut out)? > 0 {}
    Ok((decoder.rate, u16::from(decoder.channels), out))
}

/// A QOA file held in memory, decoded a frame (5120 frames) at a time.
pub struct QoaDecoder<B> {
    name: String,
    bytes: B,
    total: Option<u64>,
    rate: u32,
    channels: u8,
    /// The byte where the next frame starts.
    at: usize,
    /// Frames given so far.
    done: u64,
    scratch: Vec<i16>,
}

impl<B: AsRef<[u8]>> QoaDecoder<B> {
    /// Reads the file header and the first frame header of `bytes`. `name` is how errors name
    /// it.
    ///
    /// # Errors
    /// `ATL-AUDIO-0009` for a damaged or cut file; `ATL-AUDIO-0012` for more than two channels;
    /// `ATL-AUDIO-0002` for a rate outside 8000 to 192000 Hz.
    pub fn new(name: &str, bytes: B) -> Result<Self> {
        let (total, first) = file_header(name, bytes.as_ref())?;
        Ok(Self {
            name: name.to_owned(),
            bytes,
            total,
            rate: first.rate,
            channels: first.channels,
            at: 8,
            done: 0,
            scratch: Vec::new(),
        })
    }

    /// Decodes the next frame as 16-bit samples onto `out`; 0 at the end.
    fn next_frame(&mut self, out: &mut Vec<i16>) -> Result<usize> {
        let bytes = self.bytes.as_ref();
        let left = self.total.map(|t| t - self.done);
        if left == Some(0) || (left.is_none() && self.at >= bytes.len()) {
            return Ok(0);
        }
        let header = frame_header(&self.name, bytes, self.at, left)?;
        if header.channels != self.channels || header.rate != self.rate {
            return Err(bad(
                &self.name,
                "a frame changes the channels or the rate of the file",
            ));
        }
        decode_frame(bytes, self.at, &header, out);
        self.at += header.size;
        self.done += header.samples as u64;
        Ok(header.samples)
    }
}

impl<B: AsRef<[u8]> + Send> Decoder for QoaDecoder<B> {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> u16 {
        u16::from(self.channels)
    }

    fn frames(&self) -> Option<u64> {
        self.total
    }

    fn decode_next(&mut self, out: &mut Vec<f32>) -> Result<usize> {
        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.clear();
        let frames = self.next_frame(&mut scratch);
        out.extend(scratch.iter().map(|&s| f32::from(s) / 32_768.0));
        self.scratch = scratch;
        frames
    }

    fn rewind(&mut self) -> Result<()> {
        self.at = 8;
        self.done = 0;
        Ok(())
    }
}

/// `value / sf`, rounded to the nearest integer, half away from zero.
fn div_round(value: i32, sf: i32) -> i32 {
    let q = (value.abs() + sf / 2) / sf;
    if value < 0 {
        -q
    } else {
        q
    }
}

/// A penalty that grows with the size of the weights (zero while they are small), so a slice
/// that would push them past what an `i16` holds is not chosen.
fn weights_penalty(lms: &Lms) -> u64 {
    let sum: i64 = lms
        .weights
        .iter()
        .map(|&w| i64::from(w) * i64::from(w))
        .sum();
    let over = ((sum >> 18) - 0x8ff).max(0) as u64;
    over * over
}

/// Codes one slice of one channel with scale factor `sf` from `lms`: the slice bits, the error,
/// and the predictor after it. Stops early once the error passes `give_up`.
fn code_slice(samples: &[i32], sf: usize, mut lms: Lms, give_up: u64) -> (u64, u64, Lms) {
    let mut slice = sf as u64;
    let mut error = 0u64;
    for &sample in samples {
        let predicted = lms.predict();
        let scaled = div_round(sample - predicted, SCALEFACTOR[sf]).clamp(-8, 8);
        let code = QUANT[(scaled + 8) as usize];
        let residual = DEQUANT[sf][usize::from(code)];
        let decoded = predicted
            .wrapping_add(residual)
            .clamp(i32::from(i16::MIN), i32::from(i16::MAX));
        let diff = i64::from(sample - decoded);
        error += (diff * diff) as u64 + weights_penalty(&lms);
        if error > give_up {
            return (0, error, lms);
        }
        lms.update(decoded, residual);
        slice = (slice << 3) | u64::from(code);
    }
    slice <<= 3 * (SLICE_LEN - samples.len()) as u32;
    (slice, error, lms)
}

/// Encodes interleaved 16-bit samples as a QOA file.
pub(crate) fn encode_i16(rate: u32, channels: u16, samples: &[i16]) -> Result<Vec<u8>> {
    let name = "(encoder)";
    check_layout(name, rate, channels)?;
    let ch = usize::from(channels);
    if !samples.len().is_multiple_of(ch) {
        return Err(bad(name, "the samples do not fill whole frames"));
    }
    let frames = samples.len() / ch;
    let total = u32::try_from(frames).map_err(|_| bad(name, "it is too long for QOA"))?;
    let mut out = Vec::with_capacity(8 + frames * ch / SLICE_LEN * 8 + 64);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&total.to_be_bytes());
    let mut lms = vec![
        Lms {
            history: [0; 4],
            weights: START_WEIGHTS,
        };
        ch
    ];
    let mut column = [0i32; SLICE_LEN];
    for first in (0..frames).step_by(FRAME_LEN) {
        let len = FRAME_LEN.min(frames - first);
        let slices = len.div_ceil(SLICE_LEN);
        out.push(channels as u8);
        out.extend_from_slice(&rate.to_be_bytes()[1..]);
        out.extend_from_slice(&(len as u16).to_be_bytes());
        out.extend_from_slice(
            &((FRAME_HEADER + ch * (LMS_BYTES + 8 * slices)) as u16).to_be_bytes(),
        );
        for state in &mut lms {
            // The decoder starts from the stored i16 values; so does the encoder.
            for w in &mut state.weights {
                *w = (*w).clamp(i32::from(i16::MIN), i32::from(i16::MAX));
            }
            for h in state.history {
                out.extend_from_slice(&(h as i16).to_be_bytes());
            }
            for w in state.weights {
                out.extend_from_slice(&(w as i16).to_be_bytes());
            }
        }
        for s in (0..len).step_by(SLICE_LEN) {
            let n = SLICE_LEN.min(len - s);
            for (c, state) in lms.iter_mut().enumerate() {
                for (i, v) in column.iter_mut().take(n).enumerate() {
                    *v = i32::from(samples[(first + s + i) * ch + c]);
                }
                let mut best = (0, u64::MAX, *state);
                for sf in 0..16 {
                    let coded = code_slice(&column[..n], sf, *state, best.1);
                    if coded.1 < best.1 {
                        best = coded;
                    }
                }
                *state = best.2;
                out.extend_from_slice(&best.0.to_be_bytes());
            }
        }
    }
    Ok(out)
}

/// Encodes `clip` as a QOA file: each sample times 32768, rounded half away from zero and
/// clamped to 16 bits, then coded. The bytes depend only on the samples (integer arithmetic),
/// so the same clip gives the same file on every machine.
///
/// # Errors
/// `ATL-AUDIO-0009` for a clip longer than QOA holds (2^32 - 1 frames).
pub fn encode_qoa(clip: &Clip) -> Result<Vec<u8>> {
    let samples: Vec<i16> = clip.samples().iter().map(|&s| to_i16(s)).collect();
    encode_i16(clip.rate(), clip.channels(), &samples)
}
