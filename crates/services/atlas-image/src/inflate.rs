//! Inflate (RFC 1951) and the zlib wrapper (RFC 1950), written for untrusted input.
//!
//! Every size is checked before it is used: the output never grows past the `limit` the caller
//! passes (a decompression bomb is refused, not expanded), a back-reference never reaches before
//! the start of the output, and any malformed stream is a coded error, never a panic. Speed is a
//! later slice; the decoder reads one bit at a time for the code tables.
//!
//! ```
//! use atlas_image::inflate::inflate;
//!
//! // One stored block holding "hi".
//! let stream = [1, 2, 0, 0xfd, 0xff, b'h', b'i'];
//! assert_eq!(inflate(&stream, 16).unwrap(), b"hi");
//! assert!(inflate(&stream, 1).is_err()); // over the limit
//! ```

use atlas_core::{err, Result};

use crate::errors::INVALID_DEFLATE;

type Raw<T> = std::result::Result<T, &'static str>;

const ENDS: &str = "the compressed data ends before the stream does";
const LIMIT: &str = "the data is larger than the limit";

// fixed: RFC 1951 3.2.5, base length of each length symbol 257..=285
pub(crate) const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
// fixed: RFC 1951 3.2.5, extra bits of each length symbol
pub(crate) const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
// fixed: RFC 1951 3.2.5, base distance of each distance symbol 0..=29
pub(crate) const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
// fixed: RFC 1951 3.2.5, extra bits of each distance symbol
pub(crate) const DISTANCE_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
// fixed: RFC 1951 3.2.7, the order in which code-length code lengths are sent
pub(crate) const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];
// fixed: RFC 1951, longest Huffman code
const MAX_BITS: usize = 15;

// fixed: CRC-32 (IEEE 802.3), the reflected polynomial
const CRC_POLYNOMIAL: u32 = 0xEDB8_8320;

/// CRC-32 (IEEE), as PNG chunks, gzip and zip entries use it, fed in pieces. Each sum builds its
/// own table of 256 entries when it starts (2 048 shifts), so no table is carried in the binary.
#[derive(Clone, Debug)]
pub struct Crc32 {
    crc: u32,
    table: [u32; 256],
}

impl Default for Crc32 {
    fn default() -> Self {
        Self::new()
    }
}

impl Crc32 {
    /// The sum of nothing yet.
    #[must_use]
    pub fn new() -> Self {
        let mut table = [0_u32; 256];
        for (value, slot) in (0_u32..).zip(table.iter_mut()) {
            *slot = (0..8).fold(value, |crc, _| {
                if crc & 1 == 1 {
                    (crc >> 1) ^ CRC_POLYNOMIAL
                } else {
                    crc >> 1
                }
            });
        }
        Self {
            crc: u32::MAX,
            table,
        }
    }

    /// Adds `bytes`.
    pub fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            let index = usize::from(self.crc.to_le_bytes()[0] ^ byte);
            self.crc = self.table[index] ^ (self.crc >> 8);
        }
    }

    /// The CRC-32 of everything added.
    #[must_use]
    pub fn finish(self) -> u32 {
        !self.crc
    }
}

/// CRC-32 (IEEE) of `bytes`.
#[must_use]
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = Crc32::new();
    crc.update(bytes);
    crc.finish()
}

/// Adler-32 checksum of `bytes`, as the zlib trailer uses it.
#[must_use]
pub fn adler32(bytes: &[u8]) -> u32 {
    // fixed: Adler-32 modulus
    const MOD: u32 = 65_521;
    // fixed: largest run of bytes whose sums fit in u32 before a reduction
    const RUN: usize = 5_552;
    let (mut a, mut b) = (1_u32, 0_u32);
    for run in bytes.chunks(RUN) {
        for &byte in run {
            a += u32::from(byte);
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

/// Bits of a byte slice, least significant first.
struct Bits<'a> {
    data: &'a [u8],
    position: usize,
    buffer: u64,
    count: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            position: 0,
            buffer: 0,
            count: 0,
        }
    }

    /// Reads `wanted` bits (at most 16).
    fn bits(&mut self, wanted: u32) -> Raw<u32> {
        while self.count < wanted {
            let byte = *self.data.get(self.position).ok_or(ENDS)?;
            self.position += 1;
            self.buffer |= u64::from(byte) << self.count;
            self.count += 8;
        }
        let value = (self.buffer & ((1_u64 << wanted) - 1)) as u32;
        self.buffer >>= wanted;
        self.count -= wanted;
        Ok(value)
    }

    /// Drops the rest of the current byte and hands back the unread whole bytes to the input.
    fn align(&mut self) {
        self.position -= (self.count / 8) as usize;
        self.buffer = 0;
        self.count = 0;
    }

    /// Takes `count` whole bytes; call after `align`.
    fn bytes(&mut self, count: usize) -> Raw<&'a [u8]> {
        let end = self
            .position
            .checked_add(count)
            .filter(|&end| end <= self.data.len())
            .ok_or(ENDS)?;
        let slice = &self.data[self.position..end];
        self.position = end;
        Ok(slice)
    }
}

/// A canonical Huffman code: how many codes of each length, and the symbols in code order.
struct Huffman {
    counts: [u16; MAX_BITS + 1],
    symbols: Vec<u16>,
}

impl Huffman {
    /// Builds the code from the length of each symbol (0 = unused). An over-subscribed code is
    /// refused; an incomplete one only when it is empty or has a single one-bit code.
    fn new(lengths: &[u8]) -> Raw<Self> {
        let mut counts = [0_u16; MAX_BITS + 1];
        for &length in lengths {
            let slot = counts
                .get_mut(usize::from(length))
                .ok_or("a code length is over 15")?;
            *slot += 1;
        }
        let used = lengths.len() - usize::from(counts[0]);
        let mut left = 1_i32;
        for &count in &counts[1..] {
            left = (left << 1) - i32::from(count);
            if left < 0 {
                return Err("a Huffman code is over-subscribed");
            }
        }
        if left > 0 && used != 0 && !(used == 1 && counts[1] == 1) {
            return Err("a Huffman code is incomplete");
        }
        let mut offsets = [0_u16; MAX_BITS + 2];
        for length in 1..=MAX_BITS {
            offsets[length + 1] = offsets[length] + counts[length];
        }
        let mut symbols = vec![0_u16; used];
        for (symbol, &length) in lengths.iter().enumerate() {
            if length != 0 {
                let slot = &mut offsets[usize::from(length)];
                symbols[usize::from(*slot)] = symbol as u16;
                *slot += 1;
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, bits: &mut Bits<'_>) -> Raw<usize> {
        let (mut code, mut first, mut index) = (0_i32, 0_i32, 0_i32);
        for length in 1..=MAX_BITS {
            code |= i32::from(bits.bits(1)? == 1);
            let count = i32::from(self.counts[length]);
            if code - count < first {
                let at = usize::try_from(index + (code - first)).map_err(|_| "bad code")?;
                return self
                    .symbols
                    .get(at)
                    .map(|&s| usize::from(s))
                    .ok_or("the Huffman code is not valid");
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("the Huffman code is not valid")
    }
}

fn fixed_codes() -> Raw<(Huffman, Huffman)> {
    let mut lengths = [8_u8; 288];
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    Ok((Huffman::new(&lengths)?, Huffman::new(&[5_u8; 32])?))
}

fn dynamic_codes(bits: &mut Bits<'_>) -> Raw<(Huffman, Huffman)> {
    let literals = bits.bits(5)? as usize + 257;
    let distances = bits.bits(5)? as usize + 1;
    let code_lengths = bits.bits(4)? as usize + 4;
    if literals > 286 || distances > 30 {
        return Err("too many literal or distance codes");
    }
    let mut order = [0_u8; 19];
    for &slot in CODE_LENGTH_ORDER.iter().take(code_lengths) {
        order[slot] = bits.bits(3)? as u8;
    }
    let length_code = Huffman::new(&order)?;
    let mut lengths = [0_u8; 286 + 30];
    let total = literals + distances;
    let mut at = 0;
    while at < total {
        let symbol = length_code.decode(bits)?;
        let (value, repeat) = match symbol {
            0..=15 => (symbol as u8, 1),
            16 => {
                let previous = at
                    .checked_sub(1)
                    .and_then(|i| lengths.get(i))
                    .ok_or("a length repeat has nothing to repeat")?;
                (*previous, 3 + bits.bits(2)? as usize)
            }
            17 => (0, 3 + bits.bits(3)? as usize),
            _ => (0, 11 + bits.bits(7)? as usize),
        };
        if at + repeat > total {
            return Err("the code lengths run past the table");
        }
        lengths[at..at + repeat].fill(value);
        at += repeat;
    }
    if lengths[256] == 0 {
        return Err("the block has no end-of-block code");
    }
    Ok((
        Huffman::new(&lengths[..literals])?,
        Huffman::new(&lengths[literals..total])?,
    ))
}

fn inflate_block(
    bits: &mut Bits<'_>,
    out: &mut Vec<u8>,
    limit: usize,
    literals: &Huffman,
    distances: &Huffman,
) -> Raw<()> {
    loop {
        let symbol = literals.decode(bits)?;
        match symbol {
            0..=255 => {
                if out.len() >= limit {
                    return Err(LIMIT);
                }
                out.push(symbol as u8);
            }
            256 => return Ok(()),
            257..=285 => {
                let slot = symbol - 257;
                let length = usize::from(LENGTH_BASE[slot])
                    + bits.bits(u32::from(LENGTH_EXTRA[slot]))? as usize;
                let slot = distances.decode(bits)?;
                let base = DISTANCE_BASE
                    .get(slot)
                    .ok_or("a distance symbol does not exist")?;
                let distance =
                    usize::from(*base) + bits.bits(u32::from(DISTANCE_EXTRA[slot]))? as usize;
                if distance > out.len() {
                    return Err("a distance reaches before the start of the data");
                }
                if length > limit - out.len() {
                    return Err(LIMIT);
                }
                let from = out.len() - distance;
                for i in 0..length {
                    out.push(out[from + i]);
                }
            }
            _ => return Err("a literal/length symbol does not exist"),
        }
    }
}

/// Inflates a deflate stream; returns the output and the number of input bytes it used.
fn run(data: &[u8], limit: usize) -> Raw<(Vec<u8>, usize)> {
    let mut bits = Bits::new(data);
    let mut out = Vec::new();
    loop {
        let last = bits.bits(1)? == 1;
        match bits.bits(2)? {
            0 => {
                bits.align();
                let header = bits.bytes(4)?;
                let length = u16::from_le_bytes([header[0], header[1]]);
                if u16::from_le_bytes([header[2], header[3]]) != !length {
                    return Err("a stored block has an inconsistent length");
                }
                let length = usize::from(length);
                if length > limit - out.len() {
                    return Err(LIMIT);
                }
                out.extend_from_slice(bits.bytes(length)?);
            }
            1 => {
                let (literals, distances) = fixed_codes()?;
                inflate_block(&mut bits, &mut out, limit, &literals, &distances)?;
            }
            2 => {
                let (literals, distances) = dynamic_codes(&mut bits)?;
                inflate_block(&mut bits, &mut out, limit, &literals, &distances)?;
            }
            _ => return Err("the stream has a block type 3 that does not exist"),
        }
        if last {
            bits.align();
            return Ok((out, bits.position));
        }
    }
}

fn coded<T>(result: Raw<T>) -> Result<T> {
    result.map_err(|reason| err!(INVALID_DEFLATE, reason = reason))
}

/// Inflates a raw deflate stream (RFC 1951): stored, fixed-Huffman and dynamic-Huffman blocks.
/// Bytes after the final block are ignored.
///
/// # Errors
/// `ATL-IMAGE-0006` for a malformed or cut stream, a back-reference before the start, or output
/// that would be longer than `limit`.
pub fn inflate(deflate: &[u8], limit: usize) -> Result<Vec<u8>> {
    coded(run(deflate, limit).map(|(out, _)| out))
}

/// Inflates a zlib stream (RFC 1950) and checks its Adler-32; nothing may follow the checksum.
pub(crate) fn zlib_raw(zlib: &[u8], limit: usize) -> Raw<Vec<u8>> {
    let header = zlib.get(..2).ok_or("the data is not a zlib stream")?;
    if header[0] & 0x0f != 8
        || header[0] >> 4 > 7
        || (u32::from(header[0]) * 256 + u32::from(header[1])) % 31 != 0
    {
        return Err("the data is not a zlib stream");
    }
    if header[1] & 0x20 != 0 {
        return Err("the zlib stream asks for a preset dictionary");
    }
    let (out, used) = run(&zlib[2..], limit)?;
    let trailer = zlib
        .get(2 + used..2 + used + 4)
        .ok_or("the compressed data ends before the checksum")?;
    if 2 + used + 4 != zlib.len() {
        return Err("there are bytes after the zlib stream");
    }
    let stored = u32::from_be_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    if adler32(&out) != stored {
        return Err("the checksum of the data is wrong");
    }
    Ok(out)
}

/// Inflates a zlib stream (RFC 1950) and checks its Adler-32.
///
/// # Errors
/// `ATL-IMAGE-0006` for a bad header, a preset dictionary, a wrong checksum, bytes after the
/// stream, and everything [`inflate`] refuses.
pub fn zlib_decompress(zlib: &[u8], limit: usize) -> Result<Vec<u8>> {
    coded(zlib_raw(zlib, limit))
}

#[cfg(test)]
#[path = "inflate_tests.rs"]
mod tests;
