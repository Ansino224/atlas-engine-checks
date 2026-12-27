//! Widget identity: the key a frame declares for a node and the 64-bit hash that names it.
//!
//! A [`WidgetKey`] hashes the whole path of local keys from the root plus the kind of every node
//! on it, so it does not depend on the order in which unrelated siblings are declared, on the
//! machine, or on the run: there is no seed and no `HashMap` iteration. The hash is FNV-1a over
//! the parent key, the local key and the kind tag, finished with the `SplitMix64` mixer so that
//! keys differing in one bit spread over all 64.

use std::hash::{BuildHasherDefault, Hasher};

use crate::kind::NodeKind;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325; // fixed: FNV-1a 64-bit offset basis
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3; // fixed: FNV-1a 64-bit prime

fn fnv(mut hash: u64, bytes: &[u8]) -> u64 {
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9); // fixed: SplitMix64 constant
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb); // fixed: SplitMix64 constant
    z ^ (z >> 31)
}

/// The parent that stands for "anywhere" in the key of an anchored node.
const ANCHORED: u64 = 0x616e_6368_6f72_6564; // fixed: the bytes of "anchored", no path hashes to it by chance worth a check

/// The key a declaration gives a node among its siblings: a stable id of the data it shows
/// (an entity or asset id) or a fixed name (`"toolbar"`), never a row index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalKey(u64);

impl LocalKey {
    /// A key from a stable numeric id.
    #[must_use]
    pub const fn from_id(id: u64) -> Self {
        Self(id)
    }

    /// A key from a name (FNV-1a of its bytes).
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self(fnv(FNV_OFFSET, name.as_bytes()))
    }

    /// The key as a number.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// The identity of a node: a hash of the path of local keys and kinds from the root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WidgetKey(u64);

impl WidgetKey {
    /// The key of a root node.
    #[must_use]
    pub fn root(local: LocalKey, kind: NodeKind) -> Self {
        Self::NONE.child(local, kind)
    }

    /// The key of the child of this node with this local key and kind.
    #[must_use]
    pub fn child(self, local: LocalKey, kind: NodeKind) -> Self {
        let mut hash = fnv(FNV_OFFSET, &self.0.to_le_bytes());
        hash = fnv(hash, &local.0.to_le_bytes());
        hash = fnv(hash, &[kind.tag()]);
        Self(mix(hash))
    }

    /// The key of an anchored node ([`crate::Decl::anchored`]): its own local key and kind
    /// alone, wherever it is declared.
    #[must_use]
    pub fn anchored(local: LocalKey, kind: NodeKind) -> Self {
        Self(ANCHORED).child(local, kind)
    }

    /// The key as a number (for logs and state blobs).
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// The parent of a root: the empty path.
    const NONE: Self = Self(0);
}

/// A hasher for keys that are already hashes: it keeps the value and has no seed, so a table
/// of keys behaves the same on every run. Tables using it are only ever looked up, never
/// iterated.
#[derive(Default)]
pub(crate) struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        self.0 = fnv(self.0 ^ FNV_OFFSET, bytes);
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = value;
    }
}

/// The table type used for the key index and the state store.
pub(crate) type KeyBuild = BuildHasherDefault<KeyHasher>;
