//! A dependency-free PNG writer for the golden images.
//!
//! RGBA8, filter type 1 (Sub) on every row, and a DEFLATE stream of one fixed-Huffman block
//! whose only matches are runs at distance 1 (a flat region becomes zeros after the filter, so
//! the files stay small). The encoder is deterministic: the same pixels give the same bytes,
//! which is what the golden comparison relies on. The pixels are written as they are in the
//! surface, premultiplied: a viewer shows translucent areas darker than the real blend.

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
]; // fixed: the DEFLATE length table (RFC 1951)
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
]; // fixed: the DEFLATE extra bits per length code (RFC 1951)
const MAX_MATCH: usize = 258; // fixed: the longest DEFLATE match

/// Bits written least significant first, as DEFLATE wants.
struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl BitWriter {
    fn put(&mut self, value: u32, bits: u32) {
        self.acc |= value << self.n;
        self.n += bits;
        while self.n >= 8 {
            self.out.push((self.acc & 0xFF) as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// A Huffman code goes out most significant bit first.
    fn code(&mut self, code: u32, bits: u32) {
        let mut rev = 0;
        for i in 0..bits {
            rev |= ((code >> i) & 1) << (bits - 1 - i);
        }
        self.put(rev, bits);
    }

    fn literal(&mut self, v: u32) {
        match v {
            0..=143 => self.code(0x30 + v, 8),
            144..=255 => self.code(0x190 + v - 144, 9),
            256..=279 => self.code(v - 256, 7),
            _ => self.code(0xC0 + v - 280, 8),
        }
    }

    fn run(&mut self, len: usize) {
        let i = LEN_BASE
            .iter()
            .rposition(|b| usize::from(*b) <= len)
            .unwrap_or(0);
        self.literal(257 + i as u32);
        self.put(
            (len - usize::from(LEN_BASE[i])) as u32,
            u32::from(LEN_EXTRA[i]),
        );
        self.code(0, 5); // distance 1
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push((self.acc & 0xFF) as u8);
        }
        self.out
    }
}

fn deflate(raw: &[u8]) -> Vec<u8> {
    let mut w = BitWriter {
        out: Vec::new(),
        acc: 0,
        n: 0,
    };
    w.put(1, 1); // final block
    w.put(1, 2); // fixed Huffman
    let mut i = 0;
    while i < raw.len() {
        let mut len = 0;
        if i > 0 {
            while i + len < raw.len() && len < MAX_MATCH && raw[i + len] == raw[i - 1] {
                len += 1;
            }
        }
        if len >= 3 {
            w.run(len);
            i += len;
        } else {
            w.literal(u32::from(raw[i]));
            i += 1;
        }
    }
    w.literal(256);
    w.finish()
}

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
}

const CRC: [u32; 256] = crc_table(); // fixed: the CRC-32 table of PNG, computed at compile time

fn crc32(parts: &[&[u8]]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for part in parts {
        for b in *part {
            c = CRC[((c ^ u32::from(*b)) & 0xFF) as usize] ^ (c >> 8);
        }
    }
    c ^ 0xFFFF_FFFF
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for v in data {
        a = (a + u32::from(*v)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_be_bytes());
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[&kind, data]).to_be_bytes());
}

/// Encodes RGBA8 pixels (`width * height * 4` bytes) as a PNG; fewer bytes than that are
/// padded with transparent pixels.
#[must_use]
pub fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let stride = width as usize * 4;
    let mut raw = Vec::with_capacity((stride + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(1);
        for i in 0..stride {
            let at = |k: usize| rgba.get(y * stride + k).copied().unwrap_or(0);
            let left = if i >= 4 { at(i - 4) } else { 0 };
            raw.push(at(i).wrapping_sub(left));
        }
    }
    let mut zlib = vec![0x78, 0x01];
    zlib.extend(deflate(&raw));
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut out, *b"IHDR", &header);
    chunk(&mut out, *b"IDAT", &zlib);
    chunk(&mut out, *b"IEND", &[]);
    out
}
