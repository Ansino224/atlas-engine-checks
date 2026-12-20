// fixed-constants: PCG and FNV constants
//! Deterministic pseudo-random generator and hierarchical seeds.

/// 32-bit PCG-XSH-RR generator: small, fast and reproducible on any platform.
#[derive(Clone, Debug)]
pub struct Pcg32 {
    state: u64,
    inc: u64,
}

const PCG_MULT: u64 = 6_364_136_223_846_793_005;

impl Pcg32 {
    /// Creates a generator with an independent seed and stream.
    #[must_use]
    pub fn new(seed: u64, stream: u64) -> Self {
        let mut rng = Self {
            state: 0,
            inc: (stream << 1) | 1,
        };
        rng.next_u32();
        rng.state = rng.state.wrapping_add(seed);
        rng.next_u32();
        rng
    }

    /// Its whole state, to write down: the generator [`Pcg32::from_state`] makes of it draws the
    /// same numbers from here on.
    #[must_use]
    pub fn state(&self) -> [u64; 2] {
        [self.state, self.inc]
    }

    /// The generator whose [`Pcg32::state`] is `state`; `None` for an even second number, which
    /// no generator has (its sequence would not visit every state).
    #[must_use]
    pub fn from_state([state, inc]: [u64; 2]) -> Option<Self> {
        (inc % 2 == 1).then_some(Self { state, inc })
    }

    /// Returns the next 32-bit number.
    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old.wrapping_mul(PCG_MULT).wrapping_add(self.inc);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        xorshifted.rotate_right((old >> 59) as u32)
    }

    /// Returns the next 64-bit number.
    pub fn next_u64(&mut self) -> u64 {
        (u64::from(self.next_u32()) << 32) | u64::from(self.next_u32())
    }

    /// Returns the next number in `[0, 1)` with 53 bits of precision.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }
}

/// Procedural generation seed, derived hierarchically (world, region, chunk, element).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Seed(u64);

fn splitmix64(z: u64) -> u64 {
    let z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Seed {
    /// Creates a seed from a value.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the numeric value of the seed.
    #[must_use]
    pub const fn value(self) -> u64 {
        self.0
    }

    /// Derives a child seed; derivation order matters and the result depends on nothing else.
    #[must_use]
    pub fn derive(self, key: u64) -> Self {
        Self(splitmix64(self.0 ^ splitmix64(key)))
    }

    /// Returns the generator associated with this seed.
    #[must_use]
    pub fn rng(self) -> Pcg32 {
        Pcg32::new(self.0, 0x0DA3_E39C_B94B_95BD)
    }
}

/// 64-bit FNV-1a hash fed in pieces: simple and stable across platforms and versions (not
/// for security use).
#[derive(Clone, Copy, Debug)]
pub struct Fnv1a64 {
    state: u64,
}

impl Default for Fnv1a64 {
    fn default() -> Self {
        Self::new()
    }
}

impl Fnv1a64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    /// Starts an empty hash.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Self::OFFSET,
        }
    }

    /// Appends bytes.
    pub fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.state = (self.state ^ u64::from(*byte)).wrapping_mul(Self::PRIME);
        }
    }

    /// Returns the hash of everything written so far.
    #[must_use]
    pub fn finish(&self) -> u64 {
        self.state
    }
}

/// Returns the 64-bit FNV-1a hash of a byte slice.
#[must_use]
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hasher = Fnv1a64::new();
    hasher.write(bytes);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::{Pcg32, Seed};

    #[test]
    fn pcg32_matches_reference_vector() {
        let mut r = Pcg32::new(42, 54);
        let got: Vec<u32> = (0..6).map(|_| r.next_u32()).collect();
        assert_eq!(
            got,
            [
                0xa15c_02b7,
                0x7b47_f409,
                0xba1d_3330,
                0x83d2_f293,
                0xbfa4_784b,
                0xcbed_606e
            ]
        );
    }

    #[test]
    fn a_state_written_down_goes_on_with_the_same_numbers() {
        let mut first = Pcg32::new(42, 54);
        for _ in 0..7 {
            first.next_u32();
        }
        let mut second = Pcg32::from_state(first.state()).unwrap();
        assert_eq!(first.state(), second.state());
        for _ in 0..7 {
            assert_eq!(first.next_u32(), second.next_u32());
        }
        assert!(Pcg32::from_state([1, 2]).is_none(), "an increment is odd");
        assert!(Pcg32::from_state([0, 1]).is_some());
    }

    #[test]
    fn next_f64_stays_in_unit_interval() {
        let mut r = Pcg32::new(1, 1);
        for _ in 0..10_000 {
            let v = r.next_f64();
            assert!((0.0..1.0).contains(&v));
        }
    }

    #[test]
    fn same_seed_same_sequence() {
        let a: Vec<u32> = {
            let mut r = Seed::new(7).rng();
            (0..8).map(|_| r.next_u32()).collect()
        };
        let b: Vec<u32> = {
            let mut r = Seed::new(7).rng();
            (0..8).map(|_| r.next_u32()).collect()
        };
        assert_eq!(a, b);
    }

    #[test]
    fn derive_is_deterministic_hierarchical_and_distinct() {
        let root = Seed::new(1234);
        assert_eq!(root.derive(1).derive(2), root.derive(1).derive(2));
        assert_ne!(root.derive(1).derive(2), root.derive(2).derive(1));
        assert_ne!(root.derive(1), root.derive(2));
        assert_ne!(root.derive(1), root);
    }

    #[test]
    fn fnv1a64_can_be_fed_in_pieces() {
        let mut h = super::Fnv1a64::new();
        h.write(b"foo");
        h.write(b"bar");
        assert_eq!(h.finish(), super::fnv1a64(b"foobar"));
        assert_eq!(super::Fnv1a64::new().finish(), super::fnv1a64(b""));
    }

    #[test]
    fn fnv1a64_matches_reference_vectors() {
        assert_eq!(super::fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(super::fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(super::fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
    }
}
