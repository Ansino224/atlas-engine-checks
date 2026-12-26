//! Deflate (RFC 1951), the writer beside [`crate::inflate`]: our own, with no clock, no random
//! number and no floating point, so the same bytes in give the same bytes out on every machine.
//!
//! The data is cut in pieces of [`CHUNK`] bytes. A piece is compressed by itself, with the last
//! [`WINDOW`] bytes before it to point back into, and ends on a whole byte, so a caller may
//! compress the pieces of a large file on any number of threads ([`deflate_chunk`]) and write them
//! one after another: the result is the stream [`deflate`] gives.
//!
//! ```
//! use atlas_image::{deflate::deflate, inflate::inflate};
//!
//! let text = b"to be, or not to be, to be, or not to be".repeat(20);
//! let small = deflate(&text);
//! assert!(small.len() < text.len() / 10);
//! assert_eq!(inflate(&small, text.len()).unwrap(), text);
//! ```

use crate::inflate::{CODE_LENGTH_ORDER, DISTANCE_BASE, DISTANCE_EXTRA, LENGTH_BASE, LENGTH_EXTRA};

/// The bytes of one piece.
pub const CHUNK: usize = 1 << 20; // fixed: part of the output; the last piece holds the rest
/// How far back a piece can point.
pub const WINDOW: usize = 1 << 15; // fixed: RFC 1951, the farthest distance

/// The shortest match.
const SHORTEST: usize = 3; // fixed: RFC 1951 3.2.5
/// The longest match.
const LONGEST: usize = 258; // fixed: RFC 1951 3.2.5
/// A match of three bytes farther back than this costs more than its literals.
const FAR_FOR_THREE: usize = 4096; // fixed: the encoder's choice, part of the output
/// Earlier places with the same three bytes that are tried for one match.
const TRIES: usize = 128; // fixed: the encoder's choice, part of the output
/// A match this long is taken without looking for a better one.
const LONG_ENOUGH: usize = 130; // fixed: the encoder's choice, part of the output
/// Up to this length the next byte is tried too, for a longer match.
const TRY_NEXT: usize = 32; // fixed: the encoder's choice, part of the output
/// Bits of the hash of three bytes.
const HASH_BITS: u32 = 15; // fixed: the encoder's choice, part of the output
/// The literals and matches of one block: each block has codes made for it.
const BLOCK: usize = 1 << 15; // fixed: the encoder's choice, part of the output
/// The bytes of one stored block.
const STORED: usize = 65_535; // fixed: RFC 1951 3.2.4, its length is 16 bits
/// The end-of-block symbol.
const END: usize = 256; // fixed: RFC 1951 3.2.5
/// The literal and length symbols, and the distance symbols.
const SYMBOLS: (usize, usize) = (286, 30); // fixed: RFC 1951 3.2.5

/// The length symbol, less 257, of each match length less 3.
// fixed: RFC 1951 3.2.5, made from the base lengths
const LENGTH_SYMBOL: [u8; 256] = {
    let mut table = [0; 256];
    let mut length = 0;
    let mut symbol = 0;
    while length < 256 {
        // The last symbol is for the longest match alone, though the one before could say it.
        while symbol < 28 && LENGTH_BASE[symbol + 1] as usize <= length + SHORTEST {
            symbol += 1;
        }
        table[length] = symbol as u8;
        length += 1;
    }
    table
};

/// The distance symbol of `distance` (1 to 32 768).
fn distance_symbol(distance: usize) -> usize {
    let value = distance - 1;
    if value < 4 {
        return value;
    }
    let top = value.ilog2() as usize;
    2 * top + ((value >> (top - 1)) & 1)
}

/// The deflate stream of `data`.
#[must_use]
pub fn deflate(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for start in (0..data.len().max(1)).step_by(CHUNK) {
        let end = data.len().min(start + CHUNK);
        out.extend_from_slice(&deflate_chunk(&data[..end], start, end == data.len()));
    }
    out
}

/// One piece of a deflate stream: `bytes[start..]`, which may point back into `bytes[..start]`
/// (the data right before the piece; only the last [`WINDOW`] bytes of it are used). The piece
/// ends on a whole byte; `last` ends the stream with it.
#[must_use]
pub fn deflate_chunk(bytes: &[u8], start: usize, last: bool) -> Vec<u8> {
    let from = start.saturating_sub(WINDOW);
    let (bytes, start) = (&bytes[from..], start - from);
    let mut out = Bits::default();
    if is_noise(&bytes[start..]) {
        out.stored(&bytes[start..], last);
        return out.bytes;
    }
    let mut matcher = Matcher::new(bytes);
    let mut block = Vec::with_capacity(BLOCK);
    let (mut at, mut block_start) = (start, start);
    while at < bytes.len() {
        let mut found = matcher.longest(at, 0);
        // A longer match one byte on is worth a literal.
        while (1..TRY_NEXT).contains(&found.length) {
            let next = matcher.longest(at + 1, found.length);
            if next.length <= found.length {
                break;
            }
            block.push(Token::Literal(bytes[at]));
            at += 1;
            found = next;
        }
        if found.length == 0 {
            block.push(Token::Literal(bytes[at]));
            at += 1;
        } else {
            at += found.length;
            block.push(Token::Match(found));
        }
        if block.len() >= BLOCK {
            out.block(&block, &bytes[block_start..at], last && at == bytes.len());
            block.clear();
            block_start = at;
        }
    }
    // An empty stream is one empty block.
    if block_start < at || (last && at == start) {
        out.block(&block, &bytes[block_start..at], last);
    }
    if !last {
        out.end_piece();
    }
    out.align();
    out.bytes
}

/// Whether `data` is as good as random: every byte value comes about as often as any other, so
/// no code makes it smaller. What is already compressed is like that, and it is the slowest to
/// search. (The sum of the squared counts is at its least, `length * length / 256`, when all are equal.)
fn is_noise(data: &[u8]) -> bool {
    const LEAST: usize = 4096; // fixed: the encoder's choice, part of the output
    if data.len() < LEAST {
        return false;
    }
    let mut counts = [0_u64; 256];
    for &byte in data {
        counts[usize::from(byte)] += 1;
    }
    let squares: u64 = counts.iter().map(|count| count * count).sum();
    let flat = (data.len() as u64).pow(2);
    // Within 1 percent of flat, on top of what chance gives: for a
    // whole piece at most 0.1 percent to gain.
    squares * 256 <= flat + flat / 100 + 2 * 256 * data.len() as u64
}

/// A run of bytes that came before, `distance` back.
#[derive(Clone, Copy)]
struct Match {
    length: usize,
    distance: usize,
}

/// What a block is made of.
#[derive(Clone, Copy)]
enum Token {
    Literal(u8),
    Match(Match),
}

/// Finds earlier copies of the bytes at a place: the places of each hash of three bytes are a
/// chain, the latest first.
struct Matcher<'a> {
    bytes: &'a [u8],
    /// Per hash, its latest place plus one; 0 is none.
    heads: Vec<u32>,
    /// Per place (modulo the window), the place before it in its chain, plus one.
    before: Vec<u32>,
    /// The first place not in the chains yet.
    next: usize,
}

impl<'a> Matcher<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            heads: vec![0; 1 << HASH_BITS],
            before: vec![0; WINDOW],
            next: 0,
        }
    }

    fn hash(&self, at: usize) -> usize {
        let b = &self.bytes[at..at + 3];
        let three = u32::from_le_bytes([b[0], b[1], b[2], 0]);
        // The golden ratio, as a multiplier that spreads the bits.
        (three.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
    }

    /// The longest match at `at` that is longer than `than`; length 0 when there is none.
    fn longest(&mut self, at: usize, than: usize) -> Match {
        let none = Match {
            length: 0,
            distance: 0,
        };
        let limit = (self.bytes.len() - at).min(LONGEST);
        if limit < SHORTEST {
            return none;
        }
        while self.next < at {
            let hash = self.hash(self.next);
            self.before[self.next % WINDOW] = self.heads[hash];
            self.heads[hash] = self.next as u32 + 1;
            self.next += 1;
        }
        let mut best = Match {
            length: than.max(SHORTEST - 1),
            distance: 0,
        };
        let mut place = self.heads[self.hash(at)] as usize;
        for _ in 0..TRIES {
            if place == 0 || at + 1 - place > WINDOW || best.length >= limit {
                break;
            }
            let from = place - 1;
            if self.bytes[from + best.length] == self.bytes[at + best.length] {
                let length = common(&self.bytes[from..], &self.bytes[at..at + limit]);
                if length > best.length && (length > SHORTEST || at - from <= FAR_FOR_THREE) {
                    best = Match {
                        length,
                        distance: at - from,
                    };
                    if length >= LONG_ENOUGH {
                        break;
                    }
                }
            }
            place = self.before[from % WINDOW] as usize;
        }
        if best.distance == 0 {
            none
        } else {
            best
        }
    }
}

/// The bytes `a` and `b` have in common from their start (`b` is the shorter).
fn common(a: &[u8], b: &[u8]) -> usize {
    let eight = |bytes: &[u8]| {
        let mut word = [0; 8];
        word.copy_from_slice(bytes);
        u64::from_le_bytes(word)
    };
    let mut length = 0;
    for (a, b) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        let differ = eight(a) ^ eight(b);
        if differ != 0 {
            return length + (differ.trailing_zeros() / 8) as usize;
        }
        length += 8;
    }
    let rest = a[length..].iter().zip(&b[length..]);
    length + rest.take_while(|(a, b)| a == b).count()
}

/// The length in bits of each symbol's code, at most `limit`, for symbols that come `counts`
/// times: the lengths that make the data shortest (package-merge). At least two symbols get a
/// code, as some readers ask.
fn code_lengths(counts: &[u32], limit: usize) -> Vec<u8> {
    let mut leaves: Vec<(u64, usize)> = (0_usize..)
        .zip(counts)
        .filter(|(_, &count)| count > 0)
        .map(|(symbol, &count)| (u64::from(count), symbol))
        .collect();
    for symbol in 0..2 {
        if leaves.len() < 2 && leaves.iter().all(|leaf| leaf.1 != symbol) {
            leaves.push((1, symbol));
        }
    }
    leaves.sort_unstable();
    // Each level holds the leaves and the pairs of the level before, the lightest first.
    let mut levels: Vec<Vec<(u64, bool)>> = Vec::with_capacity(limit);
    for level in 0..limit {
        let mut items: Vec<(u64, bool)> = leaves.iter().map(|leaf| (leaf.0, false)).collect();
        if level > 0 {
            let pairs = levels[level - 1].chunks_exact(2);
            items.extend(pairs.map(|pair| (pair[0].0 + pair[1].0, true)));
        }
        items.sort_unstable();
        levels.push(items);
    }
    let mut lengths = vec![0; counts.len()];
    let mut taken = 2 * leaves.len() - 2;
    for level in levels.iter().rev() {
        let pairs = level[..taken].iter().filter(|item| item.1).count();
        // Each time a leaf is taken its code gets one bit longer.
        for &(_, symbol) in &leaves[..taken - pairs] {
            lengths[symbol] += 1;
        }
        taken = 2 * pairs;
    }
    lengths
}

/// A code as it is written: the bits of each symbol, first bit lowest, and how many.
struct Code(Vec<(u16, u8)>);

impl Code {
    fn new(lengths: &[u8]) -> Self {
        let mut next = [0_u16; 17];
        for &length in lengths {
            next[usize::from(length) + 1] += u16::from(length > 0);
        }
        // The first code of each length (RFC 1951 3.2.2).
        for length in 1..17 {
            next[length] = (next[length] + next[length - 1]) << 1;
        }
        let bits = lengths.iter().map(|&length| {
            if length == 0 {
                return (0, 0);
            }
            let code = &mut next[usize::from(length)];
            *code += 1;
            ((*code - 1).reverse_bits() >> (16 - length), length)
        });
        Self(bits.collect())
    }
}

/// The bits of a whole block with codes of these lengths, without its header.
fn cost(counts: &[u32], lengths: &[u8], extra: impl Fn(usize) -> u8) -> u64 {
    let bits = counts.iter().zip(lengths).enumerate();
    bits.map(|(symbol, (&count, &length))| {
        u64::from(count) * (u64::from(length) + u64::from(extra(symbol)))
    })
    .sum()
}

/// Says the code lengths of a block in the symbols 0 to 18 (RFC 1951 3.2.7): each with the value
/// and the number of its extra bits.
fn run_lengths(lengths: &[u8]) -> Vec<(usize, u64, u32)> {
    let mut out = Vec::new();
    for run in lengths.chunk_by(|a, b| a == b) {
        let (value, mut left) = (run[0], run.len());
        if value == 0 {
            while left >= 11 {
                let count = left.min(138);
                out.push((18, count as u64 - 11, 7));
                left -= count;
            }
            if left >= 3 {
                out.push((17, left as u64 - 3, 3));
                left = 0;
            }
        } else {
            out.push((usize::from(value), 0, 0));
            left -= 1;
            while left >= 3 {
                let count = left.min(6);
                out.push((16, count as u64 - 3, 2));
                left -= count;
            }
        }
        out.extend((0..left).map(|_| (usize::from(value), 0, 0)));
    }
    out
}

/// The output: bits from the lowest of each byte up.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    /// Adds the low `count` bits of `bits` (at most 32, the rest zero).
    fn push(&mut self, bits: u64, count: u32) {
        self.held |= bits << self.count;
        self.count += count;
        if self.count >= 32 {
            self.bytes.extend_from_slice(&self.held.to_le_bytes()[..4]);
            self.held >>= 32;
            self.count -= 32;
        }
    }

    /// Zero bits up to the next whole byte.
    fn align(&mut self) {
        let whole = self.count.div_ceil(8) as usize;
        self.bytes
            .extend_from_slice(&self.held.to_le_bytes()[..whole]);
        (self.held, self.count) = (0, 0);
    }

    /// `data` as it is, in stored blocks.
    fn stored(&mut self, data: &[u8], last: bool) {
        let count = data.len().div_ceil(STORED);
        for (index, piece) in data.chunks(STORED).enumerate() {
            self.push(u64::from(last && index + 1 == count), 3);
            self.align();
            let length = piece.len() as u16;
            self.bytes.extend_from_slice(&length.to_le_bytes());
            self.bytes.extend_from_slice(&(!length).to_le_bytes());
            self.bytes.extend_from_slice(piece);
        }
    }

    /// An empty stored block, so the next piece starts on a whole byte.
    fn end_piece(&mut self) {
        if self.count > 0 {
            self.push(0, 3);
            self.align();
            self.bytes.extend_from_slice(&[0, 0, 0xff, 0xff]);
        }
    }

    /// One block of `tokens`, which give `data`, in the shortest of the three forms.
    fn block(&mut self, tokens: &[Token], data: &[u8], last: bool) {
        let mut literals = [0; SYMBOLS.0];
        let mut distances = [0; SYMBOLS.1];
        literals[END] = 1;
        for token in tokens {
            match *token {
                Token::Literal(byte) => literals[usize::from(byte)] += 1,
                Token::Match(found) => {
                    let symbol = LENGTH_SYMBOL[found.length - SHORTEST];
                    literals[END + 1 + usize::from(symbol)] += 1;
                    distances[distance_symbol(found.distance)] += 1;
                }
            }
        }
        let body = |literal_lengths: &[u8], distance_lengths: &[u8]| {
            let extra = |symbol: usize| symbol.checked_sub(END + 1).map_or(0, |s| LENGTH_EXTRA[s]);
            cost(&literals, literal_lengths, extra)
                + cost(&distances, distance_lengths, |symbol| {
                    DISTANCE_EXTRA[symbol]
                })
        };
        let mut fixed = [8; 288];
        fixed[144..256].fill(9);
        fixed[256..280].fill(7);
        let lengths = (code_lengths(&literals, 15), code_lengths(&distances, 15));
        let header = Header::new(&lengths.0, &lengths.1);
        let fixed_cost = body(&fixed, &[5; 30]);
        let own_cost = header.cost() + body(&lengths.0, &lengths.1);
        // At most 7 bits to the next whole byte and 35 of header a stored block.
        let stored_cost = 8 * data.len() as u64 + 42 * data.len().div_ceil(STORED) as u64;
        if !data.is_empty() && stored_cost < fixed_cost.min(own_cost) {
            self.stored(data, last);
        } else if fixed_cost <= own_cost {
            self.push(u64::from(last) | (1 << 1), 3);
            self.tokens(tokens, &Code::new(&fixed), &Code::new(&[5; 30]));
        } else {
            self.push(u64::from(last) | (2 << 1), 3);
            header.write(self);
            self.tokens(tokens, &Code::new(&lengths.0), &Code::new(&lengths.1));
        }
    }

    fn tokens(&mut self, tokens: &[Token], literals: &Code, distances: &Code) {
        for token in tokens {
            match *token {
                Token::Literal(byte) => self.symbol(literals, usize::from(byte)),
                Token::Match(found) => {
                    let symbol = usize::from(LENGTH_SYMBOL[found.length - SHORTEST]);
                    self.symbol(literals, END + 1 + symbol);
                    let rest = found.length - usize::from(LENGTH_BASE[symbol]);
                    self.push(rest as u64, u32::from(LENGTH_EXTRA[symbol]));
                    let symbol = distance_symbol(found.distance);
                    self.symbol(distances, symbol);
                    let rest = found.distance - usize::from(DISTANCE_BASE[symbol]);
                    self.push(rest as u64, u32::from(DISTANCE_EXTRA[symbol]));
                }
            }
        }
        self.symbol(literals, END);
    }

    fn symbol(&mut self, code: &Code, symbol: usize) {
        let (bits, count) = code.0[symbol];
        self.push(u64::from(bits), u32::from(count));
    }
}

/// The header of a block with its own codes (RFC 1951 3.2.7).
struct Header {
    /// The literal and length codes, and the distance codes, that are said.
    counts: (usize, usize),
    /// The lengths of the codes that say the code lengths, in the order they are sent.
    order: Vec<u8>,
    code: Vec<u8>,
    runs: Vec<(usize, u64, u32)>,
}

impl Header {
    fn new(literals: &[u8], distances: &[u8]) -> Self {
        let used = |lengths: &[u8], least: usize| {
            let last = lengths.iter().rposition(|&length| length > 0);
            last.map_or(least, |last| least.max(last + 1))
        };
        let counts = (used(literals, END + 1), used(distances, 1));
        let runs = run_lengths(&[&literals[..counts.0], &distances[..counts.1]].concat());
        let mut said = [0; 19];
        for run in &runs {
            said[run.0] += 1;
        }
        let code = code_lengths(&said, 7);
        let mut order: Vec<u8> = CODE_LENGTH_ORDER
            .iter()
            .map(|&symbol| code[symbol])
            .collect();
        order.truncate(used(&order, 4));
        Self {
            counts,
            order,
            code,
            runs,
        }
    }

    fn cost(&self) -> u64 {
        let runs = self.runs.iter();
        let said: u64 = runs
            .map(|run| u64::from(self.code[run.0]) + u64::from(run.2))
            .sum();
        14 + 3 * self.order.len() as u64 + said
    }

    fn write(&self, out: &mut Bits) {
        out.push((self.counts.0 - 257) as u64, 5);
        out.push(self.counts.1 as u64 - 1, 5);
        out.push(self.order.len() as u64 - 4, 4);
        for &length in &self.order {
            out.push(u64::from(length), 3);
        }
        let code = Code::new(&self.code);
        for &(symbol, value, bits) in &self.runs {
            out.symbol(&code, symbol);
            out.push(value, bits);
        }
    }
}

#[cfg(test)]
#[path = "deflate_tests.rs"]
mod tests;
