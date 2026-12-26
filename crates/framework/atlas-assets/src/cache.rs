//! The resolved-layer cache: the result of resolving a document and everything it extends or
//! uses, kept while the bytes of every file that took part are unchanged.
//!
//! Resolution is a pure function of the text of the files it reads (parsing and composing run no
//! code and read no clock), so the result may be reused whenever those texts are the same. The
//! entry of a root remembers the SHA-256 of each file the resolution read, the root included. A
//! lookup reads those files again (through the same [`Source`]) and compares hashes: nothing is
//! parsed or composed on a hit, and a file that was touched but not changed does not invalidate
//! anything. Modification times play no part.
//!
//! The same recorded hashes give the [`Resolved::fingerprint`], one digest of the inputs that the
//! pipeline host uses as the dependency part of its action keys.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_core::Result;
use atlas_format::{resolve, ComposeLimits, Document, Limits, Source};
use atlas_history::Hash;

/// Tells the digest apart from other hashes of the same bytes and from a later layout.
const FINGERPRINT_TAG: &[u8] = b"atlas.layer.v1\0"; // fixed: the domain tag of the fingerprint layout

/// A resolved document with the digest of what it was made from.
#[derive(Clone, Debug)]
pub struct Resolved {
    /// The document, shared with the cache.
    pub document: Arc<Document>,
    /// Digest of the root path and of the name and content hash of every file read, sorted by
    /// name. The same files give the same digest on every machine.
    pub fingerprint: Hash,
    /// The content hash of every file the resolution read (the root, parents and fragments),
    /// by name: what the result depends on.
    pub inputs: Arc<BTreeMap<String, Hash>>,
    /// Whether the cache answered without resolving.
    pub hit: bool,
}

/// How often the cache answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Lookups answered from the cache.
    pub hits: u64,
    /// Lookups that had to resolve.
    pub misses: u64,
}

struct Entry {
    limits: Limits,
    compose: ComposeLimits,
    inputs: Arc<BTreeMap<String, Hash>>,
    fingerprint: Hash,
    document: Arc<Document>,
}

/// Remembers what each file read gave, so the inputs can be recorded and compared.
struct Recording<'a> {
    inner: &'a dyn Source,
    reads: RefCell<BTreeMap<String, Hash>>,
}

impl Source for Recording<'_> {
    fn read(&self, path: &str) -> std::result::Result<String, String> {
        let text = self.inner.read(path)?;
        self.reads
            .borrow_mut()
            .insert(path.to_owned(), Hash::of(text.as_bytes()));
        Ok(text)
    }
}

fn push_frame(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend_from_slice(&(text.len() as u64).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
}

/// The digest of a root and its inputs: every text is framed by its length, so no two lists of
/// names and hashes give the same bytes.
fn fingerprint(root: &str, inputs: &BTreeMap<String, Hash>) -> Hash {
    let mut bytes = FINGERPRINT_TAG.to_vec();
    push_frame(&mut bytes, root);
    for (name, hash) in inputs {
        push_frame(&mut bytes, name);
        bytes.extend_from_slice(hash.as_bytes());
    }
    Hash::of(&bytes)
}

/// Resolved documents by root file.
#[derive(Default)]
pub struct LayerCache {
    entries: BTreeMap<String, Entry>,
    stats: CacheStats,
}

impl LayerCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many roots are cached.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing is cached.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Hits and misses so far.
    #[must_use]
    pub fn stats(&self) -> CacheStats {
        self.stats
    }

    /// Forgets everything (the counters stay).
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Resolves `root` like [`atlas_format::resolve`], or returns the stored result if no file
    /// that took part has changed and the limits are the same. A failed resolution is never
    /// stored.
    ///
    /// # Errors
    /// The errors of [`atlas_format::resolve`].
    pub fn resolve(
        &mut self,
        source: &dyn Source,
        root: &str,
        limits: &Limits,
        compose: &ComposeLimits,
    ) -> Result<Resolved> {
        if let Some(entry) = self.entries.get(root) {
            if entry.limits == *limits && entry.compose == *compose && unchanged(source, entry) {
                self.stats.hits += 1;
                return Ok(Resolved {
                    document: Arc::clone(&entry.document),
                    fingerprint: entry.fingerprint,
                    inputs: Arc::clone(&entry.inputs),
                    hit: true,
                });
            }
        }
        self.stats.misses += 1;
        let recording = Recording {
            inner: source,
            reads: RefCell::new(BTreeMap::new()),
        };
        let document = Arc::new(resolve(&recording, root, limits, compose)?);
        let inputs = Arc::new(recording.reads.into_inner());
        let digest = fingerprint(root, &inputs);
        self.entries.insert(
            root.to_owned(),
            Entry {
                limits: *limits,
                compose: *compose,
                inputs: Arc::clone(&inputs),
                fingerprint: digest,
                document: Arc::clone(&document),
            },
        );
        Ok(Resolved {
            document,
            fingerprint: digest,
            inputs,
            hit: false,
        })
    }
}

/// Whether every recorded input still reads as the same bytes.
fn unchanged(source: &dyn Source, entry: &Entry) -> bool {
    entry.inputs.iter().all(|(name, hash)| {
        source
            .read(name)
            .is_ok_and(|text| Hash::of(text.as_bytes()) == *hash)
    })
}
