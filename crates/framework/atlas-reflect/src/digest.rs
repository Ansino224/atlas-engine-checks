// fixed-constants: definition of the word digest, which the world hashes of `atlas-replay` are built on
//! The word digest of reflected values.
//!
//! It lives beside the registry and not beside the world hash because a component registration
//! holds the digest of a whole column ([`crate::ChunkColumn::digests`]): where the component type
//! and the sink are both known, the calls to the sink are resolved at compile time.

use crate::ValueSink;

const MIX: u64 = 0x9E37_79B9_7F4A_7C15;
const NULL_WORD: u64 = 0xA5A5_A5A5_5A5A_5A5A;
const CANONICAL_NAN: u64 = 0x7ff8_0000_0000_0000;

/// A fast 64-bit digest of reflected values, one word at a time.
///
/// Each word goes through `(state ^ word) * odd constant` and a right xor-shift, both bijections,
/// so for fixed neighbours a change in any one word **always** changes the digest (it can only be
/// cancelled by changes in several words at once). It writes values only, no names and no tags:
/// the layout of a component is fixed by its type, and an absent optional value has its own
/// marker word. It is a state-divergence detector, not a cryptographic hash.
#[derive(Clone, Debug)]
pub struct WordDigest {
    state: u64,
}

impl WordDigest {
    /// An empty digest that starts from `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// The digest of everything written so far.
    #[must_use]
    pub fn finish(&self) -> u64 {
        self.state
    }

    /// Appends one word.
    pub fn word(&mut self, word: u64) {
        let x = (self.state ^ word).wrapping_mul(MIX);
        self.state = x ^ (x >> 29);
    }
}

impl ValueSink for WordDigest {
    fn null(&mut self) {
        self.word(NULL_WORD);
    }

    fn bool(&mut self, value: bool) {
        self.word(u64::from(value));
    }

    fn int(&mut self, value: i64) {
        self.word(u64::from_le_bytes(value.to_le_bytes()));
    }

    fn uint(&mut self, value: u64) {
        self.word(value);
    }

    fn float(&mut self, value: f64) {
        // Canonical bits (ADR 0025): one NaN, and -0.0 is +0.0.
        let bits = if value.is_nan() {
            CANONICAL_NAN
        } else if value == 0.0 {
            0
        } else {
            value.to_bits()
        };
        self.word(bits);
    }

    fn str(&mut self, value: &str) {
        self.word(value.len() as u64);
        for chunk in value.as_bytes().chunks(8) {
            let mut word = [0_u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.word(u64::from_le_bytes(word));
        }
    }

    fn begin_list(&mut self, len: usize) {
        self.word(len as u64);
    }

    // The fields of a struct are fixed by its type: names and counts are not written.
    fn begin_struct(&mut self, _len: usize) {}

    fn field_name(&mut self, _name: &str) {}
}

#[cfg(test)]
#[path = "digest_tests.rs"]
mod tests;
