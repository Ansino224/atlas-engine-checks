//! The bit packer of Vorbis I (specification section 2): bits are read from each byte least
//! significant first, and an integer's first bit read is its least significant. Reading past the
//! end is the end-of-packet condition, which stays set.

/// A reader over the bytes of one packet.
pub(crate) struct BitReader<'a> {
    bytes: &'a [u8],
    /// The next bit to read, counted from the start of the packet.
    pos: usize,
    /// The end-of-packet condition.
    eop: bool,
}

impl<'a> BitReader<'a> {
    /// A reader at the first bit of `bytes`.
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            pos: 0,
            eop: false,
        }
    }

    /// Bits left before the end of the packet.
    fn left(&self) -> usize {
        (self.bytes.len() * 8).saturating_sub(self.pos)
    }

    /// The next 32 bits at the read position without moving it, zero past the end.
    fn window(&self) -> u32 {
        let at = self.pos >> 3;
        let mut word = 0u64;
        for (i, b) in self.bytes.iter().skip(at).take(5).enumerate() {
            word |= u64::from(*b) << (8 * i);
        }
        (word >> (self.pos & 7)) as u32
    }

    /// Reads an unsigned integer of `n` bits (0 to 32); `None` at the end of the packet.
    pub(crate) fn read(&mut self, n: u32) -> Option<u32> {
        if self.eop {
            return None;
        }
        let n = n as usize;
        if n > self.left() || n > 32 {
            self.eop = true;
            self.pos = self.bytes.len() * 8;
            return None;
        }
        let value = if n == 32 {
            self.window()
        } else {
            self.window() & ((1u32 << n) - 1)
        };
        self.pos += n;
        Some(value)
    }

    /// Reads one bit as a flag.
    pub(crate) fn flag(&mut self) -> Option<bool> {
        self.read(1).map(|b| b == 1)
    }

    /// The next `n` bits (at most 32) without reading them, zero past the end ([`BitReader::skip`]
    /// then refuses what the packet does not hold).
    pub(crate) fn peek(&self, n: u32) -> u32 {
        let mask = if n >= 32 { u32::MAX } else { (1u32 << n) - 1 };
        if self.eop {
            0
        } else {
            self.window() & mask
        }
    }

    /// Moves past `n` bits read with [`BitReader::peek`]; `false` (and the end of the packet)
    /// when there are fewer.
    pub(crate) fn skip(&mut self, n: usize) -> bool {
        if self.eop || n > self.left() {
            self.eop = true;
            self.pos = self.bytes.len() * 8;
            return false;
        }
        self.pos += n;
        true
    }
}
