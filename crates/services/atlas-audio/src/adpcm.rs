//! IMA ADPCM in WAV (`WAVE_FORMAT_IMA_ADPCM`, tag 0x11), own and small (AU-P3).
//!
//! A block holds, per channel, a 4-byte header (the first sample as `i16`, the step index, a
//! reserved byte), then groups of 4 bytes per channel in turn, each 8 samples of 4 bits with the
//! low nibble first. A nibble moves the sample by a step from the IMA table and moves the step
//! index (the IMA Digital Audio Focus and Technical Working Groups' recommended practice, 1992;
//! the published tables, not code).

/// The 89 step sizes of the IMA ADPCM recommendation.
const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
]; // fixed: the published IMA step table
/// How the step index moves for the magnitude bits of a nibble.
const INDEX_MOVE: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8]; // fixed: the published IMA index table
/// The highest step index.
pub(crate) const MAX_INDEX: u8 = 88; // fixed: the length of the step table minus one

/// Frames in a block of `block` bytes for `channels` channels; `None` when the layout is not whole
/// 4-byte groups after the headers.
pub(crate) fn frames_per_block(block: usize, channels: usize) -> Option<usize> {
    let head = 4 * channels;
    let body = block.checked_sub(head)?;
    if body % head != 0 {
        return None;
    }
    Some(1 + body / head * 8)
}

/// One channel's decoder state.
#[derive(Clone, Copy)]
struct State {
    sample: i32,
    index: i32,
}

impl State {
    fn step(&mut self, nibble: u8) -> i16 {
        let step = STEPS[self.index as usize];
        let mut diff = step >> 3;
        if nibble & 4 != 0 {
            diff += step;
        }
        if nibble & 2 != 0 {
            diff += step >> 1;
        }
        if nibble & 1 != 0 {
            diff += step >> 2;
        }
        if nibble & 8 != 0 {
            self.sample -= diff;
        } else {
            self.sample += diff;
        }
        self.sample = self.sample.clamp(i32::from(i16::MIN), i32::from(i16::MAX));
        self.index =
            (self.index + INDEX_MOVE[usize::from(nibble & 7)]).clamp(0, i32::from(MAX_INDEX));
        self.sample as i16
    }
}

/// Decodes the first `frames` frames of one block (cut blocks at the end of a file are whole
/// 4-byte groups) and appends them to `out` as interleaved `f32`. `false` when a step index is
/// out of range or the block is shorter than its frames need.
pub(crate) fn decode_block(
    block: &[u8],
    channels: usize,
    frames: usize,
    out: &mut Vec<f32>,
) -> bool {
    if channels == 0 || frames == 0 || block.len() < 4 * channels {
        return false;
    }
    let mut states = [State {
        sample: 0,
        index: 0,
    }; 2];
    let Some(states) = states.get_mut(..channels) else {
        return false;
    };
    for (c, state) in states.iter_mut().enumerate() {
        let h = &block[4 * c..4 * c + 4];
        if h[2] > MAX_INDEX {
            return false;
        }
        state.sample = i32::from(i16::from_le_bytes([h[0], h[1]]));
        state.index = i32::from(h[2]);
    }
    let start = out.len();
    out.resize(start + frames * channels, 0.0);
    let frame_out = &mut out[start..];
    for (c, state) in states.iter().enumerate() {
        frame_out[c] = f32::from(state.sample as i16) / 32_768.0;
    }
    let groups = &block[4 * channels..];
    let group_bytes = 4 * channels;
    let needed = (frames - 1).div_ceil(8);
    if groups.len() < needed * group_bytes {
        out.truncate(start);
        return false;
    }
    for g in 0..needed {
        for (c, state) in states.iter_mut().enumerate() {
            let bytes = &groups[g * group_bytes + 4 * c..g * group_bytes + 4 * c + 4];
            for (k, byte) in bytes.iter().enumerate() {
                for (half, nibble) in [byte & 0x0f, byte >> 4].into_iter().enumerate() {
                    let frame = 1 + g * 8 + 2 * k + half;
                    let sample = state.step(nibble);
                    if frame < frames {
                        frame_out[frame * channels + c] = f32::from(sample) / 32_768.0;
                    }
                }
            }
        }
    }
    true
}
