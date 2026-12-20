//! Fuzz-lite: deterministic mutation of a valid input, for tests of the readers that parse
//! untrusted bytes (a file, a packet, a request). It runs on the stable toolchain inside
//! `cargo test`; the coverage-guided targets of `cargo fuzz` need nightly and come on top of it.
//!
//! ```
//! use atlas_core::fuzz::mutations;
//!
//! let valid = b"hello world".to_vec();
//! let damaged: Vec<Vec<u8>> = mutations(&valid, 4).collect();
//! assert_eq!(damaged.len(), 4);
//! assert_eq!(damaged, mutations(&valid, 4).collect::<Vec<_>>()); // same seeds, same inputs
//! ```

/// The kinds of damage applied to a sample.
// fixed: the number of `match` arms in `edit`
const KINDS: u64 = 7;

/// Returns `count` damaged copies of `sample`; copy `n` depends only on `n` and `sample`.
///
/// Each copy has one to four edits: flip a bit, replace a byte, insert a byte, delete a byte,
/// truncate, duplicate a slice, or write a boundary value (`0`, `0xff`, `0x7f`, `0x80`) over a
/// byte. An empty sample yields copies that are a few inserted bytes.
pub fn mutations(sample: &[u8], count: u64) -> impl Iterator<Item = Vec<u8>> + '_ {
    (0..count).map(move |seed| mutate(sample, seed))
}

/// The damaged copy for one seed.
#[must_use]
pub fn mutate(sample: &[u8], seed: u64) -> Vec<u8> {
    let mut rng = Splitmix(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ sample.len() as u64);
    let mut bytes = sample.to_vec();
    for _ in 0..=rng.below(4) {
        edit(&mut bytes, &mut rng);
    }
    bytes
}

fn edit(bytes: &mut Vec<u8>, rng: &mut Splitmix) {
    let at = if bytes.is_empty() {
        0
    } else {
        rng.below(bytes.len() as u64) as usize
    };
    match rng.below(KINDS) {
        0 if !bytes.is_empty() => bytes[at] ^= 1 << rng.below(8),
        1 if !bytes.is_empty() => bytes[at] = rng.next() as u8,
        2 => bytes.insert(at, rng.next() as u8),
        3 if !bytes.is_empty() => {
            bytes.remove(at);
        }
        4 => bytes.truncate(at),
        5 if !bytes.is_empty() => {
            let end = (at + 1 + rng.below(16) as usize).min(bytes.len());
            let copy = bytes[at..end].to_vec();
            bytes.splice(at..at, copy);
        }
        6 if !bytes.is_empty() => bytes[at] = [0, 0xff, 0x7f, 0x80][rng.below(4) as usize],
        _ => bytes.push(rng.next() as u8),
    }
}

/// A small, fixed generator (SplitMix64): the same on every machine, no dependency.
struct Splitmix(u64);

impl Splitmix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}
