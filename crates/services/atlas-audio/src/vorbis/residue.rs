//! Residue types 0, 1 and 2 (specification section 8): the fine spectral detail, coded per
//! partition with a classification and up to 8 cascaded VQ passes. Type 2 interleaves the
//! channels into one vector and decodes it as type 1.

use super::bits::BitReader;
use super::codebook::{Codebook, Refusal};

/// The most classifications (6 bits plus one).
const MAX_CLASSES: usize = 64; // fixed: the specification

/// The setup of one residue.
pub(crate) struct Residue {
    kind: u16,
    begin: usize,
    end: usize,
    partition_size: usize,
    classifications: usize,
    classbook: usize,
    /// Per classification, the book of each of the 8 passes.
    books: Vec<[Option<usize>; 8]>,
}

impl Residue {
    /// Reads a residue setup of type `kind` (section 8.6.1).
    pub(crate) fn read(
        r: &mut BitReader<'_>,
        kind: u16,
        books: &[Codebook],
    ) -> Result<Self, Refusal> {
        const CUT: Refusal = "the setup header ends inside a residue";
        let begin = r.read(24).ok_or(CUT)? as usize;
        let end = r.read(24).ok_or(CUT)? as usize;
        let partition_size = r.read(24).ok_or(CUT)? as usize + 1;
        let classifications = r.read(6).ok_or(CUT)? as usize + 1;
        let classbook = r.read(8).ok_or(CUT)? as usize;
        let words = books
            .get(classbook)
            .ok_or("a residue names a codebook that does not exist")?;
        // classifications ^ dimensions must not exceed the classbook's entries.
        let mut reach = 1u64;
        for _ in 0..words.dimensions {
            reach = reach.saturating_mul(classifications as u64);
        }
        if reach > u64::from(words.entries) {
            return Err("a residue's classbook is too small for its classifications");
        }
        let mut cascade = [0u32; MAX_CLASSES];
        for c in cascade.iter_mut().take(classifications) {
            let low = r.read(3).ok_or(CUT)?;
            let high = if r.flag().ok_or(CUT)? {
                r.read(5).ok_or(CUT)?
            } else {
                0
            };
            *c = high * 8 + low;
        }
        let mut pass_books = Vec::with_capacity(classifications);
        for &c in cascade.iter().take(classifications) {
            let mut row = [None; 8];
            for (pass, slot) in row.iter_mut().enumerate() {
                if c & (1 << pass) != 0 {
                    let b = r.read(8).ok_or(CUT)? as usize;
                    if !books.get(b).is_some_and(Codebook::has_values) {
                        return Err("a residue names a codebook without values");
                    }
                    *slot = Some(b);
                }
            }
            pass_books.push(row);
        }
        Ok(Self {
            kind,
            begin,
            end,
            partition_size,
            classifications,
            classbook,
            books: pass_books,
        })
    }

    /// Decodes the residue vectors of one submap (section 8.6.2): `vectors` hold `half` values
    /// each and are zeroed first; a vector whose `skip` flag is set is not decoded. The end of
    /// the packet ends the decode with what was read.
    pub(crate) fn decode(
        &self,
        r: &mut BitReader<'_>,
        books: &[Codebook],
        vectors: &mut [Vec<f32>],
        skip: &[bool],
        half: usize,
    ) {
        for v in vectors.iter_mut() {
            v.clear();
            v.resize(half, 0.0);
        }
        if self.kind == 2 {
            if skip.iter().all(|&s| s) {
                return;
            }
            let channels = vectors.len();
            let mut joined = vec![0.0f32; half * channels];
            self.decode_format(
                r,
                books,
                std::slice::from_mut(&mut joined),
                &[false],
                half * channels,
            );
            for (i, frame) in joined.chunks_exact(channels).enumerate() {
                for (c, &value) in frame.iter().enumerate() {
                    vectors[c][i] = value;
                }
            }
        } else {
            self.decode_format(r, books, vectors, skip, half);
        }
    }

    /// The decode common to all types, with the partition layout of type 0 or 1.
    fn decode_format(
        &self,
        r: &mut BitReader<'_>,
        books: &[Codebook],
        vectors: &mut [Vec<f32>],
        skip: &[bool],
        size: usize,
    ) {
        let begin = self.begin.min(size);
        let end = self.end.min(size);
        let partitions = end.saturating_sub(begin) / self.partition_size;
        if partitions == 0 {
            return;
        }
        let per_word = books[self.classbook].dimensions;
        let mut classes = vec![vec![0u8; partitions + per_word]; vectors.len()];
        for pass in 0..8 {
            let mut partition = 0;
            while partition < partitions {
                if pass == 0 {
                    for (c, class) in classes.iter_mut().enumerate() {
                        if skip[c] {
                            continue;
                        }
                        let Some(mut word) = books[self.classbook].decode(r) else {
                            return;
                        };
                        for i in (0..per_word).rev() {
                            class[partition + i] = (word as usize % self.classifications) as u8;
                            word /= self.classifications as u32;
                        }
                    }
                }
                for _ in 0..per_word {
                    if partition >= partitions {
                        break;
                    }
                    for (c, vector) in vectors.iter_mut().enumerate() {
                        if skip[c] {
                            continue;
                        }
                        let class = usize::from(classes[c][partition]);
                        let Some(book) = self.books[class][pass] else {
                            continue;
                        };
                        let offset = begin + partition * self.partition_size;
                        let target = &mut vector[offset..offset + self.partition_size];
                        if !self.decode_partition(r, &books[book], target) {
                            return;
                        }
                    }
                    partition += 1;
                }
            }
        }
    }

    /// Adds one partition's VQ vectors into `target` (type 0 interleaves by step, types 1 and 2
    /// are in order); `false` at the end of the packet.
    fn decode_partition(&self, r: &mut BitReader<'_>, book: &Codebook, target: &mut [f32]) -> bool {
        let dims = book.dimensions;
        if self.kind == 0 {
            let step = target.len() / dims;
            for i in 0..step {
                let Some(values) = book.decode_vector(r) else {
                    return false;
                };
                for (j, &v) in values.iter().enumerate() {
                    target[i + j * step] += v;
                }
            }
        } else {
            let mut i = 0;
            while i < target.len() {
                let Some(values) = book.decode_vector(r) else {
                    return false;
                };
                for &v in values {
                    if i >= target.len() {
                        break;
                    }
                    target[i] += v;
                    i += 1;
                }
            }
        }
        true
    }
}
