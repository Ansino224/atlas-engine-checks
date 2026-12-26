// fixed-constants: Philox multipliers and round constants
//! Stateless counter-based random numbers.
//!
//! The value for `(seed, stream, index)` is a pure function of those three numbers (Philox
//! 4x32-10, a standard counter-based generator built only from 32-bit multiplications, so the same
//! definition runs in WGSL on the GPU). There is no state to advance and no order to respect:
//! any entity, particle or cell can draw its own values in any thread, in any order, and get the
//! same numbers on every machine. Use [`crate::Pcg32`] for a sequential stream instead.

/// Multipliers and key increments of Philox4x32.
const M0: u32 = 0xD251_1F53;
const M1: u32 = 0xCD9E_8D57;
const W0: u32 = 0x9E37_79B9;
const W1: u32 = 0xBB67_AE85;

/// High and low 32 bits of the 64-bit product of two 32-bit numbers.
fn mulhilo(a: u32, b: u32) -> (u32, u32) {
    let product = u64::from(a) * u64::from(b);
    ((product >> 32) as u32, product as u32)
}

/// One Philox round.
fn round(counter: [u32; 4], key: [u32; 2]) -> [u32; 4] {
    let (hi0, lo0) = mulhilo(M0, counter[0]);
    let (hi1, lo1) = mulhilo(M1, counter[2]);
    [
        hi1 ^ counter[1] ^ key[0],
        lo1,
        hi0 ^ counter[3] ^ key[1],
        lo0,
    ]
}

/// Philox 4x32 with ten rounds: a bijection from a 128-bit counter and a 64-bit key to 128
/// random bits.
pub(crate) fn philox4x32_10(counter: [u32; 4], key: [u32; 2]) -> [u32; 4] {
    let mut counter = counter;
    let mut key = key;
    for step in 0..10 {
        counter = round(counter, key);
        if step < 9 {
            key = [key[0].wrapping_add(W0), key[1].wrapping_add(W1)];
        }
    }
    counter
}

/// A family of independent random sequences addressed by `(stream, index)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CounterRng {
    key: [u32; 2],
}

impl CounterRng {
    /// Creates the generator of a seed.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            key: [seed as u32, (seed >> 32) as u32],
        }
    }

    /// Returns the 128 random bits of `(stream, index)`.
    #[must_use]
    pub fn block(&self, stream: u64, index: u64) -> [u32; 4] {
        philox4x32_10(
            [
                index as u32,
                (index >> 32) as u32,
                stream as u32,
                (stream >> 32) as u32,
            ],
            self.key,
        )
    }

    /// Returns 32 random bits for `(stream, index)`.
    #[must_use]
    pub fn u32(&self, stream: u64, index: u64) -> u32 {
        self.block(stream, index)[0]
    }

    /// Returns 64 random bits for `(stream, index)`.
    #[must_use]
    pub fn u64(&self, stream: u64, index: u64) -> u64 {
        let block = self.block(stream, index);
        u64::from(block[0]) | (u64::from(block[1]) << 32)
    }

    /// Returns a number in `[0, 1)` with 53 bits of precision for `(stream, index)`.
    #[must_use]
    pub fn f64(&self, stream: u64, index: u64) -> f64 {
        (self.u64(stream, index) >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// Returns a number in `[0, 1)` with 24 bits of precision for `(stream, index)`.
    #[must_use]
    pub fn f32(&self, stream: u64, index: u64) -> f32 {
        (self.u32(stream, index) >> 8) as f32 / (1_u32 << 24) as f32
    }

    /// Fills `out` with the 32-bit values of consecutive indices starting at `first_index`
    /// (identical to calling [`CounterRng::u32`] for each; each block of four values costs one
    /// Philox evaluation shared by neighbouring indices of the same call only when it helps).
    pub fn fill_u32(&self, stream: u64, first_index: u64, out: &mut [u32]) {
        for (offset, slot) in out.iter_mut().enumerate() {
            *slot = self.u32(stream, first_index.wrapping_add(offset as u64));
        }
    }
}

#[cfg(test)]
#[path = "counter_tests.rs"]
mod tests;
