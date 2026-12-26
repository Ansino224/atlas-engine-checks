// fixed-constants: definition of the canonical hash (block size, canonical NaN, version)
//! Fast deterministic state hash (version 2).
//!
//! Four independent 64-bit multiply-rotate lanes over 8-byte words, 32 bytes per block, with a
//! buffer so that many small writes cost as little as one large one and the result never depends
//! on how the bytes were split. About 16 times the throughput of byte-wise FNV-1a in the
//! measurement of the math performance design. **Not for security**; short keys and stable
//! identifiers keep using [`crate::fnv1a64`], whose output must never change.
//!
//! The output of this hash is part of recordings and snapshots: any change to the algorithm or
//! its constants changes [`StateHasher::VERSION`].

/// Multipliers of the lanes (and, rotated by one lane, of the mixing step).
const K: [u64; 4] = [
    0x9E37_79B9_7F4A_7C15,
    0xC2B2_AE3D_27D4_EB4F,
    0x1656_67B1_9E37_79F9,
    0x27D4_EB2F_1656_67C5,
];

/// Initial lane values (digits of pi).
const INIT: [u64; 4] = [
    0x243F_6A88_85A3_08D3,
    0x1319_8A2E_0370_7344,
    0xA409_3822_299F_31D0,
    0x082E_FA98_EC4E_6C89,
];

/// Bytes per block.
const BLOCK: usize = 32;

/// Canonical bit pattern of every NaN.
const CANONICAL_NAN_64: u64 = 0x7ff8_0000_0000_0000;
const CANONICAL_NAN_32: u32 = 0x7fc0_0000;

/// The bits of `x`, and for any NaN the ones every machine and every build agree on (ADR 0025).
///
/// The question is asked of the bits, never with `is_nan`: from "is this square root a NaN" the
/// optimiser makes "is its operand negative" and then drops the choice, as both sides are a NaN
/// to it, even when the choice is between integers (llvm/llvm-project#235648).
#[inline]
#[must_use]
pub fn one_nan_bits(x: f64) -> u64 {
    if x.abs().to_bits() > f64::INFINITY.to_bits() {
        CANONICAL_NAN_64
    } else {
        x.to_bits()
    }
}

/// [`one_nan_bits`] of a 32-bit float.
#[inline]
#[must_use]
pub fn one_nan_bits_f32(x: f32) -> u32 {
    if x.abs().to_bits() > f32::INFINITY.to_bits() {
        CANONICAL_NAN_32
    } else {
        x.to_bits()
    }
}

/// Streaming hasher of state. Write bytes (or typed values, which equal their little-endian
/// bytes) and call [`StateHasher::finish`] at any time; finishing does not consume the state.
#[derive(Clone, Copy, Debug)]
pub struct StateHasher {
    lanes: [u64; 4],
    buffer: [u8; BLOCK],
    filled: usize,
    total: u64,
}

impl Default for StateHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl StateHasher {
    /// Version of the algorithm; stored next to every hash that is persisted.
    pub const VERSION: u8 = 2;

    /// Starts an empty hash.
    #[must_use]
    pub fn new() -> Self {
        Self {
            lanes: INIT,
            buffer: [0; BLOCK],
            filled: 0,
            total: 0,
        }
    }

    fn absorb(lanes: &mut [u64; 4], block: &[u8; BLOCK]) {
        for (lane, chunk) in block.chunks_exact(8).enumerate() {
            let mut word = [0_u8; 8];
            word.copy_from_slice(chunk);
            let word = u64::from_le_bytes(word);
            lanes[lane] = (lanes[lane] ^ word.wrapping_mul(K[lane]))
                .rotate_left(29)
                .wrapping_mul(K[(lane + 1) & 3]);
        }
    }

    /// Appends bytes.
    pub fn write(&mut self, bytes: &[u8]) {
        self.total = self.total.wrapping_add(bytes.len() as u64);
        let mut rest = bytes;
        if self.filled > 0 {
            let take = (BLOCK - self.filled).min(rest.len());
            self.buffer[self.filled..self.filled + take].copy_from_slice(&rest[..take]);
            self.filled += take;
            rest = &rest[take..];
            if self.filled < BLOCK {
                return;
            }
            let block = self.buffer;
            Self::absorb(&mut self.lanes, &block);
            self.filled = 0;
        }
        let mut blocks = rest.chunks_exact(BLOCK);
        for chunk in &mut blocks {
            let mut block = [0_u8; BLOCK];
            block.copy_from_slice(chunk);
            Self::absorb(&mut self.lanes, &block);
        }
        let tail = blocks.remainder();
        self.buffer[..tail.len()].copy_from_slice(tail);
        self.filled = tail.len();
    }

    /// Appends one byte.
    pub fn write_u8(&mut self, value: u8) {
        self.write(&[value]);
    }

    /// Appends a 32-bit integer (little-endian).
    pub fn write_u32(&mut self, value: u32) {
        self.write(&value.to_le_bytes());
    }

    /// Appends a 64-bit integer (little-endian). The common case of replay (many small writes)
    /// takes a short path that only appends to the block buffer.
    pub fn write_u64(&mut self, value: u64) {
        if self.filled + 8 > BLOCK {
            self.write(&value.to_le_bytes());
            return;
        }
        self.total = self.total.wrapping_add(8);
        self.buffer[self.filled..self.filled + 8].copy_from_slice(&value.to_le_bytes());
        self.filled += 8;
        if self.filled == BLOCK {
            let block = self.buffer;
            Self::absorb(&mut self.lanes, &block);
            self.filled = 0;
        }
    }

    /// Appends a float by its bits after canonicalisation: `-0.0` becomes `+0.0` and every NaN
    /// becomes one pattern (ADR 0025).
    pub fn write_f64(&mut self, value: f64) {
        self.write_u64(if value == 0.0 { 0 } else { one_nan_bits(value) });
    }

    /// Appends a 32-bit float by its bits after the same canonicalisation.
    pub fn write_f32(&mut self, value: f32) {
        self.write_u32(if value == 0.0 {
            0
        } else {
            one_nan_bits_f32(value)
        });
    }

    /// Returns the hash of everything written so far.
    #[must_use]
    pub fn finish(&self) -> u64 {
        let mut lanes = self.lanes;
        if self.filled > 0 {
            let mut block = [0_u8; BLOCK];
            block[..self.filled].copy_from_slice(&self.buffer[..self.filled]);
            Self::absorb(&mut lanes, &block);
        }
        let mut hash = lanes[0]
            ^ lanes[1].rotate_left(16)
            ^ lanes[2].rotate_left(32)
            ^ lanes[3].rotate_left(48);
        // The total length separates inputs that differ only by trailing zero bytes.
        hash = hash.wrapping_add(self.total.wrapping_mul(K[0]));
        for _ in 0..2 {
            hash ^= hash >> 32;
            hash = hash.wrapping_mul(0xD6E8_FEB8_6659_FD93);
        }
        hash ^ (hash >> 32)
    }
}

/// Returns the hash of a byte slice.
#[must_use]
pub fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = StateHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

#[cfg(test)]
#[path = "hash_tests.rs"]
mod tests;
