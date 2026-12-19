// fixed-constants: definition of the world hash
//! Stable state hash: [`atlas_math::StateHasher`] (version 2) over reflected values.

use atlas_ecs::World;
use atlas_math::{fnv1a64, StateHasher as Core};
use atlas_reflect::{Reflect, TypeRegistry, Value, ValueSink, WordDigest};

/// Typed hash writer: values are encoded with a tag and a length, so `1u64`, `1.0` and `"1"`
/// never produce the same hash by chance.
#[derive(Clone, Copy, Debug, Default)]
pub struct StateHasher {
    inner: Core,
}

impl StateHasher {
    /// Starts an empty hash.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends bytes as they are.
    pub fn write(&mut self, bytes: &[u8]) {
        self.inner.write(bytes);
    }

    /// Appends a 64-bit integer (little-endian).
    pub fn write_u64(&mut self, value: u64) {
        self.inner.write_u64(value);
    }

    /// Appends a float by its canonical bits: all NaNs hash the same and `-0.0` hashes as
    /// `+0.0` (ADR 0025).
    pub fn write_f64(&mut self, value: f64) {
        self.inner.write_f64(value);
    }

    /// Appends a string together with its length.
    pub fn write_str(&mut self, text: &str) {
        self.write_u64(text.len() as u64);
        self.inner.write(text.as_bytes());
    }

    /// Appends a complete dynamic value.
    pub fn write_value(&mut self, value: &Value) {
        value.visit(self);
    }

    /// Appends a reflected value by streaming it, without building a [`Value`] tree. The
    /// result equals `write_value(&value.to_value())`.
    pub fn write_reflect(&mut self, value: &dyn Reflect) {
        value.visit(self);
    }

    /// Returns the hash of everything written so far.
    #[must_use]
    pub fn finish(&self) -> u64 {
        self.inner.finish()
    }
}

/// The tagged encoding of values, shared by the streaming and the dynamic paths.
impl ValueSink for StateHasher {
    fn null(&mut self) {
        self.inner.write(&[0]);
    }

    fn bool(&mut self, value: bool) {
        self.inner.write(&[1, u8::from(value)]);
    }

    fn int(&mut self, value: i64) {
        self.inner.write(&[2]);
        self.write_u64(u64::from_le_bytes(value.to_le_bytes()));
    }

    fn uint(&mut self, value: u64) {
        self.inner.write(&[3]);
        self.write_u64(value);
    }

    fn float(&mut self, value: f64) {
        self.inner.write(&[4]);
        self.write_f64(value);
    }

    fn str(&mut self, value: &str) {
        self.inner.write(&[5]);
        self.write_str(value);
    }

    fn begin_list(&mut self, len: usize) {
        self.inner.write(&[6]);
        self.write_u64(len as u64);
    }

    fn begin_struct(&mut self, len: usize) {
        self.inner.write(&[7]);
        self.write_u64(len as u64);
    }

    fn field_name(&mut self, name: &str) {
        self.write_str(name);
    }
}

/// Returns the hash of a dynamic value.
#[must_use]
pub fn hash_value(value: &Value) -> u64 {
    let mut hasher = StateHasher::new();
    hasher.write_value(value);
    hasher.finish()
}

pub(crate) const MIX: u64 = 0x9E37_79B9_7F4A_7C15;

/// `SplitMix64` finaliser: a bijection with strong avalanche.
pub(crate) fn finalize(value: u64) -> u64 {
    let mut z = value;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Returns the hash of a world's state **in the format of world hash version 4** (the one
/// recordings of format version 4 carry; new code uses [`crate::hash_world`], version 5): for each entity its index and generation and the values
/// of its **registered** components (others do not count). It does not depend on how entities
/// are stored (chunks, archetypes, order of creation of the storage): every entity gets its own
/// digest and the digests are combined with order-independent sums.
///
/// The world is read chunk by chunk, with no per-entity lookup, which is what makes it fast
/// (see the measurements in the module document).
#[must_use]
pub fn hash_world_v4(world: &World, registry: &TypeRegistry) -> u64 {
    let (mut count, mut sum, mut spread) = (0_u64, 0_u64, 0_u64);
    registry.for_each_chunk(world, |entities, columns| {
        let names: Vec<u64> = columns.iter().map(|c| fnv1a64(c.name.as_bytes())).collect();
        for (row, entity) in entities.iter().enumerate() {
            let mut digest = WordDigest::new(0);
            for (column, name) in columns.iter().zip(&names) {
                digest.word(*name);
                if let Some(component) = column.get(row) {
                    component.visit(&mut digest);
                }
            }
            let key = (u64::from(entity.index()) << 32) | u64::from(entity.generation());
            let contribution = finalize(digest.finish().wrapping_add(finalize(key)));
            count += 1;
            sum = sum.wrapping_add(contribution);
            spread = spread.wrapping_add(finalize(contribution ^ MIX));
        }
    });
    let mut hasher = StateHasher::new();
    hasher.write_u64(count);
    hasher.write_u64(sum);
    hasher.write_u64(spread);
    hasher.finish()
}

#[cfg(test)]
#[path = "hash_tests.rs"]
mod tests;
