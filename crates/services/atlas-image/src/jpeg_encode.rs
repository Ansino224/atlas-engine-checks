//! The own baseline JPEG encoder (HS-15b): JFIF, YCbCr with 4:2:0 chroma, the standard
//! quantisation tables of ITU T.81 Annex K scaled by a quality of 1 to 100 the way libjpeg scales
//! them, the standard Huffman tables, one scan, no restart markers. Everything is integer
//! arithmetic (a fixed-point colour transform and the separable Loeffler-Ligtenberg-Moschytz
//! forward DCT with 13-bit constants), so the same picture gives the same bytes on every machine.
//! The adopted reader (`jpeg.rs`) reads what this writes; the tests hold it to a PSNR.

use atlas_core::{err, Result};

use crate::errors::INVALID_IMAGE;

/// A Huffman table as JPEG stores it: how many codes of each length 1 to 16, then the symbols in
/// code order.
pub(crate) struct HuffmanSpec {
    pub(crate) counts: [u8; 16],
    pub(crate) symbols: &'static [u8],
}

/// The natural (row-major) index of each coefficient in zigzag order.
#[rustfmt::skip]
pub(crate) const ZIGZAG: [u8; 64] = [ // fixed: ITU T.81 figure 5
     0,  1,  8, 16,  9,  2,  3, 10, 17, 24, 32, 25, 18, 11,  4,  5,
    12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13,  6,  7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// The luminance quantisation table at quality 50, natural order (Annex K.1).
#[rustfmt::skip]
const LUMA_QUANT: [u16; 64] = [ // fixed: ITU T.81 table K.1
    16, 11, 10, 16, 24, 40, 51, 61,
    12, 12, 14, 19, 26, 58, 60, 55,
    14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62,
    18, 22, 37, 56, 68, 109, 103, 77,
    24, 35, 55, 64, 81, 104, 113, 92,
    49, 64, 78, 87, 103, 121, 120, 101,
    72, 92, 95, 98, 112, 100, 103, 99,
];

/// The chrominance quantisation table at quality 50, natural order (Annex K.2).
#[rustfmt::skip]
const CHROMA_QUANT: [u16; 64] = [ // fixed: ITU T.81 table K.2
    17, 18, 24, 47, 99, 99, 99, 99,
    18, 21, 26, 66, 99, 99, 99, 99,
    24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
];

#[rustfmt::skip]
const AC_LUMA_SYMBOLS: [u8; 162] = [ // fixed: ITU T.81 table K.5
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

#[rustfmt::skip]
const AC_CHROMA_SYMBOLS: [u8; 162] = [ // fixed: ITU T.81 table K.6
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
    0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
    0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
    0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

/// The standard Huffman tables (Annex K.3): DC luminance, DC chrominance, AC luminance, AC
/// chrominance.
pub(crate) const HUFFMAN_TABLES: [HuffmanSpec; 4] = [
    // fixed: ITU T.81 tables K.3 to K.6
    HuffmanSpec {
        counts: [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0],
        symbols: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    },
    HuffmanSpec {
        counts: [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0],
        symbols: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    },
    HuffmanSpec {
        counts: [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d],
        symbols: &AC_LUMA_SYMBOLS,
    },
    HuffmanSpec {
        counts: [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77],
        symbols: &AC_CHROMA_SYMBOLS,
    },
];

/// The largest side a JPEG frame header can state.
const MAX_SIDE: u32 = 65_535; // fixed: the frame header stores each side in 16 bits

/// The quantisation table of `base` at `quality`, natural order, as libjpeg scales it: below 50
/// the divisors grow as `5000 / quality` percent, from 50 they shrink as `200 - 2 * quality`
/// percent; each stays in 1 to 255 (baseline tables are 8-bit).
fn scaled_table(base: &[u16; 64], quality: u8) -> [u16; 64] {
    let quality = u32::from(quality.clamp(1, 100));
    let percent = if quality < 50 {
        5000 / quality
    } else {
        200 - 2 * quality
    };
    let mut table = [0_u16; 64];
    for (out, &value) in table.iter_mut().zip(base) {
        let scaled = (u32::from(value) * percent + 50) / 100;
        *out = scaled.clamp(1, 255) as u16;
    }
    table
}

/// The code and its length for each symbol of one table (Annex C).
struct Codes {
    code: [u16; 256],
    length: [u8; 256],
}

impl Codes {
    fn of(spec: &HuffmanSpec) -> Self {
        let mut codes = Self {
            code: [0; 256],
            length: [0; 256],
        };
        let (mut code, mut next) = (0_u16, 0_usize);
        for (index, &count) in spec.counts.iter().enumerate() {
            for _ in 0..count {
                if let Some(&symbol) = spec.symbols.get(next) {
                    codes.code[usize::from(symbol)] = code;
                    codes.length[usize::from(symbol)] = index as u8 + 1;
                }
                code = code.wrapping_add(1);
                next += 1;
            }
            code = code.wrapping_shl(1);
        }
        codes
    }
}

/// Writes the entropy-coded segment: bits most significant first, a zero byte after every
/// `0xFF` (byte stuffing), and the last byte padded with ones.
struct BitWriter {
    out: Vec<u8>,
    bits: u64,
    count: u32,
}

impl BitWriter {
    fn put(&mut self, value: u32, length: u32) {
        self.bits = (self.bits << length) | u64::from(value & ((1 << length) - 1));
        self.count += length;
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.bits >> self.count) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0);
            }
        }
    }

    fn symbol(&mut self, codes: &Codes, symbol: u8) {
        let index = usize::from(symbol);
        self.put(u32::from(codes.code[index]), u32::from(codes.length[index]));
    }

    fn finish(mut self) -> Vec<u8> {
        let pad = (8 - self.count % 8) % 8;
        self.put((1 << pad) - 1, pad);
        self.out
    }
}

/// The size category of a coefficient and its bits as JPEG stores them (a negative value as its
/// ones' complement in that many bits).
fn magnitude(value: i32) -> (u32, u32) {
    let size = 32 - value.unsigned_abs().leading_zeros();
    let bits = if value < 0 { value - 1 } else { value };
    (bits as u32 & ((1_u32 << size) - 1), size)
}

const CONST_BITS: u32 = 13; // fixed: precision of the DCT constants
const PASS1_BITS: u32 = 2; // fixed: extra precision kept between the two passes
                           // fixed: the DCT constants of the LLM factorisation, round(c * 2^13)
const FIX_0_298631336: i32 = 2446; // fixed: see above
const FIX_0_390180644: i32 = 3196; // fixed: see above
const FIX_0_541196100: i32 = 4433; // fixed: see above
const FIX_0_765366865: i32 = 6270; // fixed: see above
const FIX_0_899976223: i32 = 7373; // fixed: see above
const FIX_1_175875602: i32 = 9633; // fixed: see above
const FIX_1_501321110: i32 = 12299; // fixed: see above
const FIX_1_847759065: i32 = 15137; // fixed: see above
const FIX_1_961570560: i32 = 16069; // fixed: see above
const FIX_2_053119869: i32 = 16819; // fixed: see above
const FIX_2_562915447: i32 = 20995; // fixed: see above
const FIX_3_072711026: i32 = 25172; // fixed: see above

fn descale(value: i32, shift: u32) -> i32 {
    (value + (1 << (shift - 1))) >> shift
}

/// One 8-point pass of the forward DCT. The first pass keeps `PASS1_BITS` more bits; after the
/// second the outputs are eight times the orthonormal coefficients.
fn dct_pass(v: [i32; 8], first: bool) -> [i32; 8] {
    let (even_shift, odd_shift) = if first {
        (0, CONST_BITS - PASS1_BITS)
    } else {
        (PASS1_BITS, CONST_BITS + PASS1_BITS)
    };
    let (t0, t7) = (v[0] + v[7], v[0] - v[7]);
    let (t1, t6) = (v[1] + v[6], v[1] - v[6]);
    let (t2, t5) = (v[2] + v[5], v[2] - v[5]);
    let (t3, t4) = (v[3] + v[4], v[3] - v[4]);
    let (t10, t13) = (t0 + t3, t0 - t3);
    let (t11, t12) = (t1 + t2, t1 - t2);
    let mut out = [0; 8];
    if first {
        out[0] = (t10 + t11) << PASS1_BITS;
        out[4] = (t10 - t11) << PASS1_BITS;
    } else {
        out[0] = descale(t10 + t11, even_shift);
        out[4] = descale(t10 - t11, even_shift);
    }
    let z1 = (t12 + t13) * FIX_0_541196100;
    out[2] = descale(z1 + t13 * FIX_0_765366865, odd_shift);
    out[6] = descale(z1 - t12 * FIX_1_847759065, odd_shift);
    let (z1, z2, z3, z4) = (t4 + t7, t5 + t6, t4 + t6, t5 + t7);
    let z5 = (z3 + z4) * FIX_1_175875602;
    let (t4, t5) = (t4 * FIX_0_298631336, t5 * FIX_2_053119869);
    let (t6, t7) = (t6 * FIX_3_072711026, t7 * FIX_1_501321110);
    let (z1, z2) = (-z1 * FIX_0_899976223, -z2 * FIX_2_562915447);
    let z3 = -z3 * FIX_1_961570560 + z5;
    let z4 = -z4 * FIX_0_390180644 + z5;
    out[7] = descale(t4 + z1 + z3, odd_shift);
    out[5] = descale(t5 + z2 + z4, odd_shift);
    out[3] = descale(t6 + z2 + z3, odd_shift);
    out[1] = descale(t7 + z1 + z4, odd_shift);
    out
}

/// The forward DCT of one block of level-shifted samples, in place; the outputs are eight times
/// the orthonormal coefficients.
pub(crate) fn forward_dct(block: &mut [i32; 64]) {
    for row in block.chunks_exact_mut(8) {
        let mut v = [0; 8];
        v.copy_from_slice(row);
        row.copy_from_slice(&dct_pass(v, true));
    }
    for column in 0..8 {
        let v = std::array::from_fn(|row| block[row * 8 + column]);
        for (row, value) in dct_pass(v, false).into_iter().enumerate() {
            block[row * 8 + column] = value;
        }
    }
}

/// One component's tables and the DC value of its last block.
struct Component<'a> {
    divisors: [i32; 64],
    dc: &'a Codes,
    ac: &'a Codes,
    previous_dc: i32,
}

impl Component<'_> {
    fn new<'a>(table: &[u16; 64], dc: &'a Codes, ac: &'a Codes) -> Component<'a> {
        // the DCT output is eight times the coefficient: fold the eight into the divisor
        let divisors = std::array::from_fn(|i| i32::from(table[i]) * 8);
        Component {
            divisors,
            dc,
            ac,
            previous_dc: 0,
        }
    }

    /// Transforms, quantises and writes one block of level-shifted samples.
    fn block(&mut self, mut samples: [i32; 64], writer: &mut BitWriter) {
        forward_dct(&mut samples);
        let mut zigzag = [0_i32; 64];
        for (out, &natural) in zigzag.iter_mut().zip(&ZIGZAG) {
            let index = usize::from(natural);
            let (value, divisor) = (samples[index], self.divisors[index]);
            let quotient = (value.abs() + divisor / 2) / divisor;
            *out = if value < 0 { -quotient } else { quotient };
        }
        self.write(&zigzag, writer);
    }

    /// Writes one block of quantised coefficients in zigzag order: the DC difference, then the
    /// AC values as runs of zeros (ZRL for each 16) and an end of block after the last one.
    fn write(&mut self, zigzag: &[i32; 64], writer: &mut BitWriter) {
        // baseline: a DC difference fits 11 bits, an AC value 10
        let dc = zigzag[0].clamp(-2047, 2047);
        let (bits, size) = magnitude(dc - self.previous_dc);
        self.previous_dc = dc;
        writer.symbol(self.dc, size as u8);
        writer.put(bits, size);
        let mut run = 0_u8;
        for &value in &zigzag[1..] {
            if value == 0 {
                run += 1;
                continue;
            }
            while run >= 16 {
                writer.symbol(self.ac, 0xF0);
                run -= 16;
            }
            let (bits, size) = magnitude(value.clamp(-1023, 1023));
            writer.symbol(self.ac, (run << 4) | size as u8);
            writer.put(bits, size);
            run = 0;
        }
        if run > 0 {
            writer.symbol(self.ac, 0x00);
        }
    }
}

/// The entropy-coded bytes of luma blocks of quantised coefficients in zigzag order, padded as
/// at the end of a scan; for known-answer tests of the coder.
#[cfg(test)]
pub(crate) fn entropy_coded(blocks: &[[i32; 64]]) -> Vec<u8> {
    let (dc, ac) = (Codes::of(&HUFFMAN_TABLES[0]), Codes::of(&HUFFMAN_TABLES[2]));
    let mut luma = Component::new(&[1; 64], &dc, &ac);
    let mut writer = BitWriter {
        out: Vec::new(),
        bits: 0,
        count: 0,
    };
    for block in blocks {
        luma.write(block, &mut writer);
    }
    writer.finish()
}

/// The picture as three planes padded to whole 16 by 16 units by repeating the last column and
/// row: full-resolution luma, and chroma averaged over 2 by 2 pixels.
pub(crate) struct Planes {
    pub(crate) width: usize,
    pub(crate) luma: Vec<u8>,
    pub(crate) blue: Vec<u8>,
    pub(crate) red: Vec<u8>,
}

impl Planes {
    pub(crate) fn of(width: usize, height: usize, rgba: &[u8]) -> Self {
        let (padded_width, padded_height) = (width.div_ceil(16) * 16, height.div_ceil(16) * 16);
        let size = padded_width * padded_height;
        let (mut luma, mut blue, mut red) = (vec![0; size], vec![0; size], vec![0; size]);
        for y in 0..padded_height {
            let source_row = y.min(height - 1) * width;
            for x in 0..padded_width {
                let at = (source_row + x.min(width - 1)) * 4;
                let (r, g, b) = (
                    i32::from(rgba[at]),
                    i32::from(rgba[at + 1]),
                    i32::from(rgba[at + 2]),
                );
                // JFIF full-range YCbCr in 16-bit fixed point, rounded
                let index = y * padded_width + x;
                luma[index] = ((19595 * r + 38470 * g + 7471 * b + 32768) >> 16) as u8;
                blue[index] = ((-11059 * r - 21709 * g + 32768 * b + (128 << 16) + 32768) >> 16)
                    .min(255) as u8;
                red[index] =
                    ((32768 * r - 27439 * g - 5329 * b + (128 << 16) + 32768) >> 16).min(255) as u8;
            }
        }
        let half = |full: &[u8]| -> Vec<u8> {
            let half_width = padded_width / 2;
            let mut out = vec![0; half_width * (padded_height / 2)];
            for (y, row) in out.chunks_exact_mut(half_width).enumerate() {
                let (top, bottom) = (2 * y * padded_width, (2 * y + 1) * padded_width);
                for (x, value) in row.iter_mut().enumerate() {
                    let sum = u32::from(full[top + 2 * x])
                        + u32::from(full[top + 2 * x + 1])
                        + u32::from(full[bottom + 2 * x])
                        + u32::from(full[bottom + 2 * x + 1]);
                    *value = ((sum + 2) >> 2) as u8;
                }
            }
            out
        };
        Self {
            width: padded_width,
            blue: half(&blue),
            red: half(&red),
            luma,
        }
    }

    /// The level-shifted block whose top-left sample is `(x, y)` of a plane `width` wide.
    fn block(plane: &[u8], width: usize, x: usize, y: usize) -> [i32; 64] {
        std::array::from_fn(|i| i32::from(plane[(y + i / 8) * width + x + i % 8]) - 128)
    }
}

fn segment(out: &mut Vec<u8>, marker: u8, body: &[u8]) {
    out.extend([0xFF, marker]);
    out.extend(((body.len() + 2) as u16).to_be_bytes());
    out.extend(body);
}

fn headers(out: &mut Vec<u8>, width: u16, height: u16, luma: &[u16; 64], chroma: &[u16; 64]) {
    out.extend([0xFF, 0xD8]);
    segment(out, 0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    let mut tables = Vec::with_capacity(130);
    for (id, table) in [(0_u8, luma), (1, chroma)] {
        tables.push(id);
        tables.extend(ZIGZAG.iter().map(|&i| table[usize::from(i)] as u8));
    }
    segment(out, 0xDB, &tables);
    let mut frame = vec![8];
    frame.extend(height.to_be_bytes());
    frame.extend(width.to_be_bytes());
    frame.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    segment(out, 0xC0, &frame);
    let mut huffman = Vec::new();
    for (class_and_id, spec) in [0x00_u8, 0x01, 0x10, 0x11].iter().zip(&HUFFMAN_TABLES) {
        huffman.push(*class_and_id);
        huffman.extend(spec.counts);
        huffman.extend(spec.symbols);
    }
    segment(out, 0xC4, &huffman);
    segment(out, 0xDA, &[3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);
}

/// Encodes RGBA8 pixels (`width * height * 4` bytes, checked by `Image`) as a baseline JPEG.
///
/// # Errors
/// `ATL-IMAGE-0001` if `quality` is outside 1 to 100 or a side is over 65 535 pixels.
pub(crate) fn encode(width: u32, height: u32, rgba: &[u8], quality: u8) -> Result<Vec<u8>> {
    if !(1..=100).contains(&quality) {
        return Err(err!(
            INVALID_IMAGE,
            reason = format!("JPEG quality {quality} is outside 1 to 100")
        ));
    }
    let (Ok(frame_width), Ok(frame_height)) = (u16::try_from(width), u16::try_from(height)) else {
        return Err(err!(
            INVALID_IMAGE,
            reason = format!("{width}x{height} is over the JPEG limit of {MAX_SIDE} per side")
        ));
    };
    let expected = u64::from(width) * u64::from(height) * 4;
    if width == 0 || height == 0 || rgba.len() as u64 != expected {
        return Err(err!(
            INVALID_IMAGE,
            reason = format!(
                "{width}x{height} needs {expected} bytes, got {}",
                rgba.len()
            )
        ));
    }
    let (luma_table, chroma_table) = (
        scaled_table(&LUMA_QUANT, quality),
        scaled_table(&CHROMA_QUANT, quality),
    );
    let codes: [Codes; 4] = std::array::from_fn(|i| Codes::of(&HUFFMAN_TABLES[i]));
    let mut out = Vec::with_capacity(rgba.len() / 16);
    headers(
        &mut out,
        frame_width,
        frame_height,
        &luma_table,
        &chroma_table,
    );

    let planes = Planes::of(width as usize, height as usize, rgba);
    let mut luma = Component::new(&luma_table, &codes[0], &codes[2]);
    let mut blue = Component::new(&chroma_table, &codes[1], &codes[3]);
    let mut red = Component::new(&chroma_table, &codes[1], &codes[3]);
    let mut writer = BitWriter {
        out,
        bits: 0,
        count: 0,
    };
    let half = planes.width / 2;
    let units_down = planes.luma.len() / planes.width / 16;
    for unit_y in 0..units_down {
        for unit_x in 0..planes.width / 16 {
            let (x, y) = (unit_x * 16, unit_y * 16);
            for (dx, dy) in [(0, 0), (8, 0), (0, 8), (8, 8)] {
                let samples = Planes::block(&planes.luma, planes.width, x + dx, y + dy);
                luma.block(samples, &mut writer);
            }
            blue.block(Planes::block(&planes.blue, half, x / 2, y / 2), &mut writer);
            red.block(Planes::block(&planes.red, half, x / 2, y / 2), &mut writer);
        }
    }
    let mut out = writer.finish();
    out.extend([0xFF, 0xD9]);
    Ok(out)
}
