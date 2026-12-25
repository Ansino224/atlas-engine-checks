//! The block codec of a pack (EXP-I, codec 1 of pack version 5): our own codec of the LZ family,
//! in blocks of [`BLOCK_SIZE`] that decode alone, so a large entry can be read in parts.
//!
//! ```text
//! body    one length per block (u32, little endian; the high bit set: the block is stored as
//!         it is), then the blocks one after another; the number of blocks follows from the
//!         size of the data (`block_count`), and each block but the last holds BLOCK_SIZE bytes
//! block   sequences until the block ends:
//!           token (u8): literal count in the high 4 bits, match length - 4 in the low 4 bits;
//!           a 15 in either is followed by more bytes of that count, each added, until one
//!           that is not 255;
//!           the literals;
//!           when the block does not end there: the match offset (u16, 1 to the bytes the
//!           block has decoded) and the extra bytes of the match length
//!         the last sequence has literals only and a match length of 0
//! ```
//!
//! The decoder treats a body as untrusted: every read is checked, a block never decodes to more
//! than its declared size, an offset never points before the start of its block, and nothing is
//! allocated before the table of lengths is known to fit the body. The encoder is greedy with one
//! hash table per block, so the same input always gives the same body.

/// Bytes of data in each block; the last block of an entry holds the rest.
pub const BLOCK_SIZE: usize = 128 * 1024; // fixed: the design (export-packages, EXP-I)
/// The shortest match the format can say.
const MIN_MATCH: usize = 4; // fixed: the format above
/// The farthest a match can point back (a u16).
const MAX_OFFSET: usize = 65_535; // fixed: the format above
/// The high bit of a length in the table: the block is stored as it is.
const STORED: u32 = 1 << 31; // fixed: the format above
/// Bits of the encoder's hash table (16 K entries).
const HASH_BITS: u32 = 14; // fixed: measured on the packs of two samples (module page)
/// The largest count in the low or high 4 bits of a token; a larger one continues in bytes.
const NIBBLE: usize = 15; // fixed: the format above

/// The most bytes a body may decode to. An entry is decoded whole and checked against its hash
/// after, so this bounds what a crafted pack of a few MB makes a read allocate.
const MAX_EXPANDED: u64 = 512 << 20; // fixed: a picture of 8192 by 8192 with its mips is 358 MB; the writer stores a larger entry as it is
/// The most bytes that one byte of a body can give: a byte of a long match's length adds 255.
const MAX_RATIO: u64 = 255; // fixed: the format above

/// Whether a body of `stored` bytes may decode to `raw`: what no body gives, and what is more
/// than one entry may ask for, is refused by the table of contents alone.
pub(crate) fn may_expand(stored: u64, raw: u64) -> bool {
    raw <= MAX_EXPANDED && raw <= stored.saturating_mul(MAX_RATIO)
}

/// The number of blocks of an entry of `raw` bytes.
#[must_use]
pub fn block_count(raw: u64) -> u64 {
    raw.div_ceil(BLOCK_SIZE as u64)
}

/// The body of `data` in blocks, or `None` when it would not be smaller than `data` (such an
/// entry is stored as it is). A block that does not shrink is stored inside the body.
#[must_use]
pub fn compress(data: &[u8]) -> Option<Vec<u8>> {
    let count = data.len().div_ceil(BLOCK_SIZE);
    let mut body = vec![0_u8; count * 4];
    let mut table = vec![0_u32; 1 << HASH_BITS];
    for (index, chunk) in data.chunks(BLOCK_SIZE).enumerate() {
        let start = body.len();
        table.fill(0);
        encode_block(chunk, &mut table, &mut body);
        // A block holds at most BLOCK_SIZE bytes, so its length fits the 31 bits.
        let mut length = (body.len() - start) as u32;
        if body.len() - start >= chunk.len() {
            body.truncate(start);
            body.extend_from_slice(chunk);
            length = chunk.len() as u32 | STORED;
        }
        body[index * 4..index * 4 + 4].copy_from_slice(&length.to_le_bytes());
    }
    (body.len() < data.len()).then_some(body)
}

/// The `raw` bytes a body decodes to, or `None` when the body is damaged.
#[must_use]
pub fn decode(body: &[u8], raw: u64) -> Option<Vec<u8>> {
    let layout = Layout::of(body, raw)?;
    let mut out = Vec::new();
    for block in layout.blocks() {
        let (block, stored, expected) = block?;
        decode_into(block, stored, expected, &mut out)?;
    }
    Some(out)
}

/// The bytes of block `index` alone, or `None` when the table of the body or that block is
/// damaged (another damaged block does not matter).
#[must_use]
pub fn decode_block(body: &[u8], raw: u64, index: u64) -> Option<Vec<u8>> {
    let layout = Layout::of(body, raw)?;
    let index = usize::try_from(index).ok().filter(|&i| i < layout.count)?;
    let (block, stored, expected) = layout.blocks().nth(index)??;
    let mut out = Vec::new();
    decode_into(block, stored, expected, &mut out)?;
    Some(out)
}

/// The table of a body, checked to add up to the body's size.
struct Layout<'a> {
    count: usize,
    raw: usize,
    table: &'a [u8],
    data: &'a [u8],
}

impl<'a> Layout<'a> {
    fn of(body: &'a [u8], raw: u64) -> Option<Self> {
        let count = usize::try_from(block_count(raw)).ok()?;
        let raw = usize::try_from(raw).ok()?;
        let (table, data) = body.split_at_checked(count.checked_mul(4)?)?;
        let total = table
            .chunks_exact(4)
            .try_fold(0_usize, |sum, word| sum.checked_add(Self::length(word).0))?;
        (total == data.len()).then_some(Self {
            count,
            raw,
            table,
            data,
        })
    }

    /// The stored length of a block and whether it is stored as it is.
    fn length(word: &[u8]) -> (usize, bool) {
        let word = word.try_into().map_or(0, u32::from_le_bytes);
        ((word & !STORED) as usize, word & STORED != 0)
    }

    /// Every block in order: its bytes, whether it is stored, and the size it decodes to
    /// (`None` for one outside the data, which [`Layout::of`] rules out).
    fn blocks(&self) -> impl Iterator<Item = Option<(&'a [u8], bool, usize)>> {
        let (data, raw) = (self.data, self.raw);
        let mut start = 0_usize;
        let words = self.table.chunks_exact(4).enumerate();
        words.map(move |(index, word)| {
            let (length, stored) = Self::length(word);
            let block = data.get(start..start.checked_add(length)?)?;
            start += length;
            Some((block, stored, (raw - index * BLOCK_SIZE).min(BLOCK_SIZE)))
        })
    }
}

/// Appends the `expected` bytes of one block to `out`.
fn decode_into(block: &[u8], stored: bool, expected: usize, out: &mut Vec<u8>) -> Option<()> {
    if stored {
        out.extend_from_slice((block.len() == expected).then_some(block)?);
        return Some(());
    }
    let base = out.len();
    let limit = base + expected;
    out.reserve(expected);
    let mut at = 0_usize;
    loop {
        let token = *block.get(at)?;
        at += 1;
        let matched = usize::from(token & 0x0f);
        let literals = count(usize::from(token >> 4), block, &mut at)?;
        let end = at.checked_add(literals)?;
        if out.len() + literals > limit {
            return None;
        }
        out.extend_from_slice(block.get(at..end)?);
        at = end;
        if at == block.len() {
            return (out.len() == limit && matched == 0).then_some(());
        }
        let offset = usize::from(u16::from_le_bytes(block.get(at..at + 2)?.try_into().ok()?));
        at += 2;
        let length = count(matched, block, &mut at)? + MIN_MATCH;
        if offset == 0 || offset > out.len() - base || out.len() + length > limit {
            return None;
        }
        let start = out.len() - offset;
        let mut left = length;
        // The bytes from `start` repeat with the period `offset`, so each copy may take all
        // that is there, doubling it.
        while left > 0 {
            let take = left.min(out.len() - start);
            out.extend_from_within(start..start + take);
            left -= take;
        }
    }
}

/// A count of a token: `nibble`, and when it is 15 the bytes that follow, each added until one
/// that is not 255. `None` past the end of the block or past what a block can hold.
fn count(nibble: usize, block: &[u8], at: &mut usize) -> Option<usize> {
    let mut total = nibble;
    if nibble == NIBBLE {
        loop {
            let byte = *block.get(*at)?;
            *at += 1;
            total += usize::from(byte);
            if total > BLOCK_SIZE {
                return None;
            }
            if byte != 255 {
                break;
            }
        }
    }
    Some(total)
}

/// Appends the sequences of one block to `out`.
fn encode_block(src: &[u8], table: &mut [u32], out: &mut Vec<u8>) {
    let n = src.len();
    let mut anchor = 0;
    let mut i = 0;
    while i + MIN_MATCH <= n {
        let word = read_u32(src, i);
        let slot = hash(word);
        // 0 is an empty slot; a position is stored plus one.
        let candidate = table[slot] as usize;
        table[slot] = (i + 1) as u32;
        if candidate > 0 && i - (candidate - 1) <= MAX_OFFSET {
            let from = candidate - 1;
            if read_u32(src, from) == word {
                let mut length = MIN_MATCH;
                while i + length < n && src[from + length] == src[i + length] {
                    length += 1;
                }
                sequence(out, &src[anchor..i], Some((i - from, length)));
                i += length;
                anchor = i;
                continue;
            }
        }
        // Data with few matches is skipped faster, as LZ coders do.
        i += 1 + ((i - anchor) >> 6);
    }
    sequence(out, &src[anchor..], None);
}

/// Writes one sequence: the literals and, unless it is the last, a match (offset, length).
fn sequence(out: &mut Vec<u8>, literals: &[u8], found: Option<(usize, usize)>) {
    let extra = found.map_or(0, |(_, length)| length - MIN_MATCH);
    let token = (literals.len().min(NIBBLE) << 4) | extra.min(NIBBLE);
    out.push(token as u8);
    if literals.len() >= NIBBLE {
        more(out, literals.len() - NIBBLE);
    }
    out.extend_from_slice(literals);
    if let Some((offset, _)) = found {
        out.extend_from_slice(&(offset as u16).to_le_bytes());
        if extra >= NIBBLE {
            more(out, extra - NIBBLE);
        }
    }
}

/// The bytes of a count past 15: 255 while more is left, then the rest.
fn more(out: &mut Vec<u8>, mut left: usize) {
    while left >= 255 {
        out.push(255);
        left -= 255;
    }
    out.push(left as u8);
}

fn read_u32(src: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([src[at], src[at + 1], src[at + 2], src[at + 3]])
}

fn hash(word: u32) -> usize {
    (word.wrapping_mul(2_654_435_761) >> (32 - HASH_BITS)) as usize
}
