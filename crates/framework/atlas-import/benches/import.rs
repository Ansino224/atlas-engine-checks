//! Cost of importing PNG textures (256x256, 1024x1024 and 4096x4096 RGBA) and speed of the
//! inflate decoder in MB/s of output (no documented target yet).
//!
//! ```text
//! cargo bench -p atlas-import --bench import
//! ```
//!
//! The PNGs come from the engine writer (`Image::to_png`), which emits stored deflate blocks, so
//! `png_decode` and `png_import` time the PNG framing, CRC, Adler-32, row copy and (for import)
//! the content hash, but not Huffman decoding. The inflate benchmarks cover that path on streams
//! built here by a minimal encoder: `inflate_fixed_literals` (every byte a fixed-Huffman
//! literal) and `inflate_fixed_runs` (one literal and length 258 / distance 1 matches), neither
//! of which is what a real compressor produces, so the real-file speed is not measured.
//! Setup is not timed. Not gated by `atlas-ci bench`.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a benchmark may unwrap and panic on its own setup"
)]

use atlas_image::inflate::inflate;
use atlas_image::Image;
use atlas_import::{ImportSettings, Imported, Importer, TextureImporter};
use divan::counter::BytesCount;

fn main() {
    divan::main();
}

const SIDES: [u32; 3] = [256, 1024, 4096];

fn pixels(side: u32) -> Vec<u8> {
    let mut x = 0x2545_F491_4F6C_DD1D_u64;
    (0..u64::from(side) * u64::from(side) * 4)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            ((i >> 2) as u8).wrapping_add((x >> 59) as u8)
        })
        .collect()
}

fn png(side: u32) -> (Vec<u8>, Vec<u8>) {
    let rgba = pixels(side);
    let bytes = Image::new(side, side, rgba.clone())
        .unwrap()
        .to_png()
        .unwrap();
    (rgba, bytes)
}

#[divan::bench(args = SIDES, sample_count = 10, sample_size = 1)]
fn png_decode(bencher: divan::Bencher<'_, '_>, side: u32) {
    let (rgba, bytes) = png(side);
    bencher
        .counter(BytesCount::new(rgba.len()))
        .bench_local(|| {
            let image = Image::from_png(&bytes).unwrap();
            assert_eq!(image.rgba(), rgba.as_slice());
            image.width()
        });
}

#[divan::bench(args = SIDES, sample_count = 10, sample_size = 1)]
fn png_import(bencher: divan::Bencher<'_, '_>, side: u32) {
    let (rgba, bytes) = png(side);
    let settings = ImportSettings::default();
    bencher
        .counter(BytesCount::new(rgba.len()))
        .bench_local(|| {
            let Imported::Texture(texture) = TextureImporter.import(&bytes, &settings).unwrap()
            else {
                panic!("a PNG imports as a texture");
            };
            assert_eq!((texture.width, texture.height), (side, side));
            assert_eq!(texture.data, rgba);
            texture.content_hash
        });
}

/// LSB-first bit writer for deflate.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    acc: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u32, bits: u32) {
        self.acc |= u64::from(value) << self.count;
        self.count += bits;
        while self.count >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.count -= 8;
        }
    }

    /// A Huffman code is sent most significant bit first.
    fn code(&mut self, code: u32, bits: u32) {
        self.put(code.reverse_bits() >> (32 - bits), bits);
    }

    fn literal(&mut self, byte: u8) {
        if byte < 144 {
            self.code(0x30 + u32::from(byte), 8);
        } else {
            self.code(0x190 + u32::from(byte) - 144, 9);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        self.code(0, 7); // end of block (symbol 256)
        if self.count > 0 {
            self.put(0, 8 - self.count);
        }
        self.out
    }
}

fn block_start() -> Bits {
    let mut bits = Bits::default();
    bits.put(1, 1); // final block
    bits.put(1, 2); // fixed Huffman codes
    bits
}

fn fixed_literals(data: &[u8]) -> Vec<u8> {
    let mut bits = block_start();
    for byte in data {
        bits.literal(*byte);
    }
    bits.finish()
}

/// One zero literal, then `size - 1` bytes as matches of length 258 at distance 1.
fn fixed_runs(size: usize) -> Vec<u8> {
    assert_eq!((size - 1) % 258, 0);
    let mut bits = block_start();
    bits.literal(0);
    for _ in 0..(size - 1) / 258 {
        bits.code(0xC0 + 5, 8); // length symbol 285 = 258
        bits.code(0, 5); // distance symbol 0 = 1
    }
    bits.finish()
}

const INFLATE_BYTES: usize = 16 << 20; // fixed: large enough for a stable MB/s figure

#[divan::bench(sample_count = 10, sample_size = 1)]
fn inflate_fixed_literals(bencher: divan::Bencher<'_, '_>) {
    let data: Vec<u8> = pixels(2048)[..INFLATE_BYTES].to_vec();
    let stream = fixed_literals(&data);
    assert_eq!(
        inflate(&stream, INFLATE_BYTES).unwrap(),
        data,
        "the stream is valid"
    );
    bencher
        .counter(BytesCount::new(INFLATE_BYTES))
        .bench_local(|| inflate(&stream, INFLATE_BYTES).unwrap().len());
}

#[divan::bench(sample_count = 10, sample_size = 1)]
fn inflate_fixed_runs(bencher: divan::Bencher<'_, '_>) {
    let size = 1 + 258 * ((INFLATE_BYTES - 1) / 258);
    let stream = fixed_runs(size);
    let out = inflate(&stream, size).unwrap();
    assert_eq!(out, vec![0; size], "the stream is valid");
    bencher
        .counter(BytesCount::new(size))
        .bench_local(|| inflate(&stream, size).unwrap().len());
}
