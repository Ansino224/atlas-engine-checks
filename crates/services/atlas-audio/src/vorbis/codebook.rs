//! Vorbis codebooks (specification section 3): the codeword lengths, the Huffman codewords they
//! imply (assigned in entry order, each at the leftmost free place of its length), and the value
//! vectors of a VQ lookup (types 1 and 2).
//!
//! Decoding peeks [`FAST_BITS`] bits and finds short codewords in one table read; longer ones
//! walk a binary tree from there. A codebook whose tree is over- or underfull is refused (the
//! one exception of the specification's 2015 errata: a single used entry of length 1, which
//! reads one bit).

use super::bits::BitReader;

/// Bits looked up at once when decoding.
const FAST_BITS: u32 = 10; // fixed: most Vorbis codewords are shorter; a 4 KiB table per book
/// The sync pattern that starts every codebook, "BCV".
const SYNC: u32 = 0x56_4342; // fixed: the specification
/// The most entries the codebooks of a file have together, and the most values (entries times
/// dimensions) of their VQ tables. A book states 2^24 entries in a few bytes, and there are 256.
const MAX_TOTAL: usize = 1 << 20; // fixed: bounds memory; 98 libvorbis files of 8 to 96 kHz take at most 11 813 and 61 254
/// A tree node with no child on that side.
const NONE: u32 = 0; // fixed: node 0 is the root, never a child
/// The flag of a child that is a leaf: the low bits are the entry.
const LEAF: u32 = 1 << 31; // fixed: entries have at most 24 bits

/// Why a codebook could not be read: the message of the stream's error.
pub(crate) type Refusal = &'static str;

/// `ilog(x)`: the position of the highest set bit, 0 for 0 (specification section 9.2.1).
pub(crate) fn ilog(x: u32) -> u32 {
    32 - x.leading_zeros()
}

/// The codewords of `lengths` (0 marks an unused entry), most significant bit first; `None`
/// when the lengths over- or underfill the tree, except a single used entry of length 1.
pub(crate) fn assign_codewords(lengths: &[u8]) -> Option<Vec<u32>> {
    let used = lengths.iter().filter(|&&l| l > 0).count();
    if used == 1 {
        // The errata of 2015: one used entry must have length 1; it reads one bit.
        return lengths
            .iter()
            .all(|&l| l <= 1)
            .then(|| vec![0; lengths.len()]);
    }
    // The tree: per node its children (0 = none, LEAF | entry for a leaf), its depth and the
    // shallowest depth below it where a codeword could still go (u8::MAX when full).
    let mut child: Vec<[u32; 2]> = vec![[NONE; 2]];
    let mut depth: Vec<u8> = vec![0];
    let mut free: Vec<u8> = vec![1];
    let mut codes = vec![0u32; lengths.len()];
    let mut path = Vec::with_capacity(32);
    for (entry, &len) in lengths.iter().enumerate() {
        if len == 0 {
            continue;
        }
        if len > 32 || free[0] > len {
            return None;
        }
        let mut node = 0usize;
        let mut code = 0u32;
        path.clear();
        for d in 0..len {
            let pick = (0..2).find(|&b| {
                let c = child[node][b];
                c == NONE || (c & LEAF == 0 && free[c as usize] <= len)
            })?;
            code = (code << 1) | pick as u32;
            path.push(node);
            let c = child[node][pick];
            if c == NONE {
                if d + 1 == len {
                    child[node][pick] = LEAF | entry as u32;
                    break;
                }
                child.push([NONE; 2]);
                depth.push(d + 1);
                free.push(d + 2);
                let new = (child.len() - 1) as u32;
                child[node][pick] = new;
                node = new as usize;
            } else {
                node = c as usize;
            }
        }
        codes[entry] = code;
        // The free depth of every node on the path, from the bottom up.
        for &n in path.iter().rev() {
            free[n] = child[n]
                .iter()
                .map(|&c| match c {
                    NONE => depth[n] + 1,
                    c if c & LEAF != 0 => u8::MAX,
                    c => free[c as usize],
                })
                .min()
                .unwrap_or(u8::MAX);
        }
    }
    (free[0] == u8::MAX).then_some(codes)
}

/// What the codebooks of one setup header may still take ([`MAX_TOTAL`] of each at the start).
pub(crate) struct BookBudget {
    entries: usize,
    values: usize,
}

impl Default for BookBudget {
    fn default() -> Self {
        Self {
            entries: MAX_TOTAL,
            values: MAX_TOTAL,
        }
    }
}

/// A codebook of the setup header.
pub(crate) struct Codebook {
    /// Scalars in each value vector.
    pub(crate) dimensions: usize,
    /// Entries.
    pub(crate) entries: u32,
    /// The fast table: `entry << 5 | length` for codewords of up to `FAST_BITS` bits, indexed by
    /// the next bits as read; 0 sends the decode to the tree.
    fast: Vec<u32>,
    /// The tree of all codewords (children as in `assign_codewords`).
    tree: Vec<[u32; 2]>,
    /// The entry of a single-entry codebook.
    single: Option<u32>,
    /// The value vectors, `entries * dimensions`, when the book has a lookup.
    values: Option<Vec<f32>>,
}

/// `float32_unpack` (section 9.2.2): a 21-bit mantissa, a sign and a 10-bit exponent biased by
/// 788.
fn float32_unpack(x: u32) -> f64 {
    let mantissa = f64::from(x & 0x1f_ffff);
    let exponent = i64::from((x & 0x7fe0_0000) >> 21) - 788;
    // 2^exponent built from its bits (exponent is -788 to 235, inside the normal range).
    let scale = f64::from_bits(((exponent + 1023) as u64) << 52);
    let value = mantissa * scale;
    if x & 0x8000_0000 != 0 {
        -value
    } else {
        value
    }
}

/// `lookup1_values`: the greatest `r` with `r ^ dimensions <= entries`.
fn lookup1_values(entries: u32, dimensions: usize) -> u32 {
    let fits = |r: u64| {
        let mut p = 1u64;
        for _ in 0..dimensions {
            p = p.saturating_mul(r);
            if p > u64::from(entries) {
                return false;
            }
        }
        true
    };
    let (mut low, mut high) = (0u64, u64::from(entries) + 1);
    while high - low > 1 {
        let mid = u64::midpoint(low, high);
        if fits(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    low as u32
}

/// `x` with its lowest `n` bits in reverse order.
fn reverse(x: u32, n: u8) -> u32 {
    x.reverse_bits() >> (32 - u32::from(n))
}

impl Codebook {
    /// Reads a codebook from the setup header (section 3.2.1), taking what it holds from
    /// `budget` before it is allocated.
    pub(crate) fn read(r: &mut BitReader<'_>, budget: &mut BookBudget) -> Result<Self, Refusal> {
        const CUT: Refusal = "the setup header ends inside a codebook";
        if r.read(24).ok_or(CUT)? != SYNC {
            return Err("a codebook does not start with its sync pattern");
        }
        let dimensions = r.read(16).ok_or(CUT)? as usize;
        let entries = r.read(24).ok_or(CUT)?;
        if entries == 0 || dimensions == 0 {
            return Err("a codebook has no entries or no dimensions");
        }
        budget.entries = (budget.entries.checked_sub(entries as usize))
            .ok_or("its codebooks have more entries than the decoder holds")?;
        let mut lengths = vec![0u8; entries as usize];
        if r.flag().ok_or(CUT)? {
            // Ordered: runs of entries per length.
            let mut current = 0u32;
            let mut length = r.read(5).ok_or(CUT)? + 1;
            while current < entries {
                let number = r.read(ilog(entries - current)).ok_or(CUT)?;
                if length > 32 || number > entries - current {
                    return Err("an ordered codebook has more entries than it says");
                }
                for l in &mut lengths[current as usize..(current + number) as usize] {
                    *l = length as u8;
                }
                current += number;
                length += 1;
            }
        } else {
            let sparse = r.flag().ok_or(CUT)?;
            for l in &mut lengths {
                if !sparse || r.flag().ok_or(CUT)? {
                    *l = r.read(5).ok_or(CUT)? as u8 + 1;
                }
            }
        }
        let codes =
            assign_codewords(&lengths).ok_or("a codebook's codeword lengths do not make a tree")?;
        let values = Self::read_lookup(r, entries, dimensions, budget)?;
        let used: Vec<u32> = (0..entries).filter(|&e| lengths[e as usize] > 0).collect();
        let single = (used.len() == 1).then(|| used[0]);
        let mut book = Self {
            dimensions,
            entries,
            fast: vec![0; 1 << FAST_BITS],
            tree: vec![[NONE; 2]],
            single,
            values,
        };
        if single.is_none() {
            for &e in &used {
                book.insert(e, codes[e as usize], lengths[e as usize]);
            }
        }
        Ok(book)
    }

    /// The value vectors of lookup types 1 and 2 (section 3.2.1), or `None` for type 0.
    fn read_lookup(
        r: &mut BitReader<'_>,
        entries: u32,
        dimensions: usize,
        budget: &mut BookBudget,
    ) -> Result<Option<Vec<f32>>, Refusal> {
        const CUT: Refusal = "the setup header ends inside a codebook's lookup";
        let kind = r.read(4).ok_or(CUT)?;
        if kind == 0 {
            return Ok(None);
        }
        if kind > 2 {
            return Err("a codebook has a lookup type other than 0, 1 and 2");
        }
        let minimum = float32_unpack(r.read(32).ok_or(CUT)?);
        let delta = float32_unpack(r.read(32).ok_or(CUT)?);
        let bits = r.read(4).ok_or(CUT)? + 1;
        let sequence = r.flag().ok_or(CUT)?;
        let total = (entries as usize).saturating_mul(dimensions);
        budget.values = (budget.values.checked_sub(total))
            .ok_or("its codebooks have more values than the decoder holds")?;
        let count = if kind == 1 {
            lookup1_values(entries, dimensions) as usize
        } else {
            total
        };
        let mut multiplicands = Vec::with_capacity(count);
        for _ in 0..count {
            multiplicands.push(f64::from(r.read(bits).ok_or(CUT)?));
        }
        if count == 0 {
            return Err("a codebook's lookup has no values");
        }
        let mut values = Vec::with_capacity(total);
        for entry in 0..entries as usize {
            let mut last = 0.0f64;
            let mut divisor = 1usize;
            for i in 0..dimensions {
                let offset = if kind == 1 {
                    (entry / divisor) % count
                } else {
                    entry * dimensions + i
                };
                let value = multiplicands[offset] * delta + minimum + last;
                if sequence {
                    last = value;
                }
                values.push(value as f32);
                divisor = divisor.saturating_mul(count);
            }
        }
        if values.iter().any(|v| !v.is_finite()) {
            return Err("a codebook's values are not finite");
        }
        Ok(Some(values))
    }

    /// Adds one codeword to the fast table and the tree.
    fn insert(&mut self, entry: u32, code: u32, len: u8) {
        if u32::from(len) <= FAST_BITS {
            let reversed = reverse(code, len);
            for high in 0..1u32 << (FAST_BITS - u32::from(len)) {
                self.fast[(reversed | (high << len)) as usize] = (entry << 5) | u32::from(len);
            }
        }
        let mut node = 0usize;
        for d in (0..len).rev() {
            let bit = ((code >> d) & 1) as usize;
            if d == 0 {
                self.tree[node][bit] = LEAF | entry;
            } else {
                if self.tree[node][bit] == NONE {
                    self.tree.push([NONE; 2]);
                    self.tree[node][bit] = (self.tree.len() - 1) as u32;
                }
                node = self.tree[node][bit] as usize;
            }
        }
    }

    /// Reads one codeword and returns its entry; `None` at the end of the packet.
    pub(crate) fn decode(&self, r: &mut BitReader<'_>) -> Option<u32> {
        if let Some(entry) = self.single {
            return r.read(1).map(|_| entry);
        }
        let bits = r.peek(FAST_BITS);
        let hit = self.fast[bits as usize];
        if hit != 0 {
            let len = (hit & 31) as usize;
            return r.skip(len).then_some(hit >> 5);
        }
        let mut node = 0usize;
        for _ in 0..32 {
            let next = self.tree[node][r.read(1)? as usize];
            if next == NONE {
                return None;
            }
            if next & LEAF != 0 {
                return Some(next & !LEAF);
            }
            node = next as usize;
        }
        None
    }

    /// Reads one codeword and returns its value vector; `None` at the end of the packet or for
    /// a book without a lookup.
    pub(crate) fn decode_vector(&self, r: &mut BitReader<'_>) -> Option<&[f32]> {
        let entry = self.decode(r)? as usize;
        let values = self.values.as_ref()?;
        values.get(entry * self.dimensions..(entry + 1) * self.dimensions)
    }

    /// Whether the book has value vectors.
    pub(crate) fn has_values(&self) -> bool {
        self.values.is_some()
    }
}
