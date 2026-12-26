//! Golden images: exact byte comparison with a committed PNG.
//!
//! A golden is never regenerated silently: set `ATLAS_UI_UPDATE_GOLDEN=1` to write the files,
//! and review the diff. A mismatch writes the actual image into a temp folder of its own and
//! says where. The mini decoder here reads only what our writer produces (stored or fixed
//! Huffman blocks, filters 0 and 1).

use std::path::PathBuf;

use crate::paint::png::encode_rgba;
use crate::paint::surface::Surface;

const UPDATE_VAR: &str = "ATLAS_UI_UPDATE_GOLDEN"; // fixed: the documented switch that rewrites the golden files

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join("paint")
        .join(format!("{name}.png"))
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> usize {
        let b = (self.data[self.pos / 8] >> (self.pos % 8)) & 1;
        self.pos += 1;
        usize::from(b)
    }
    fn bits(&mut self, n: usize) -> usize {
        (0..n).map(|i| self.bit() << i).sum()
    }
}

const LEN_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
]; // fixed: the DEFLATE length table (RFC 1951)
const LEN_EXTRA: [usize; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
]; // fixed: the DEFLATE extra bits per length code (RFC 1951)

fn inflate(data: &[u8]) -> Vec<u8> {
    let mut r = Bits { data, pos: 0 };
    let mut out = Vec::new();
    loop {
        let last = r.bit() == 1;
        match r.bits(2) {
            0 => {
                r.pos = r.pos.div_ceil(8) * 8;
                let len = r.bits(16);
                r.bits(16);
                for _ in 0..len {
                    out.push(r.bits(8) as u8);
                }
            }
            1 => loop {
                let mut c = 0;
                for _ in 0..7 {
                    c = (c << 1) | r.bit();
                }
                let sym = if c <= 0x17 {
                    256 + c
                } else {
                    c = (c << 1) | r.bit();
                    if (0x30..=0xBF).contains(&c) {
                        c - 0x30
                    } else if (0xC0..=0xC7).contains(&c) {
                        280 + c - 0xC0
                    } else {
                        c = (c << 1) | r.bit();
                        144 + c - 0x190
                    }
                };
                match sym {
                    0..=255 => out.push(sym as u8),
                    256 => break,
                    _ => {
                        let len = LEN_BASE[sym - 257] + r.bits(LEN_EXTRA[sym - 257]);
                        let mut d = 0;
                        for _ in 0..5 {
                            d = (d << 1) | r.bit();
                        }
                        assert_eq!(d, 0, "the writer only emits distance 1");
                        for _ in 0..len {
                            out.push(*out.last().expect("a match follows a literal"));
                        }
                    }
                }
            },
            other => panic!("block type {other} is not produced by the writer"),
        }
        if last {
            return out;
        }
    }
}

/// Width, height and RGBA bytes of a PNG made by [`encode_rgba`].
pub fn decode(png: &[u8]) -> (u32, u32, Vec<u8>) {
    let be = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let (w, h) = (be(&png[16..]), be(&png[20..]));
    let mut idat = Vec::new();
    let mut at = 8;
    while at + 8 <= png.len() {
        let len = be(&png[at..]) as usize;
        if &png[at + 4..at + 8] == b"IDAT" {
            idat.extend_from_slice(&png[at + 8..at + 8 + len]);
        }
        at += 12 + len;
    }
    let raw = inflate(&idat[2..]);
    let stride = w as usize * 4;
    let mut px = vec![0u8; stride * h as usize];
    for y in 0..h as usize {
        let row = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        for i in 0..stride {
            let left = if i >= 4 { px[y * stride + i - 4] } else { 0 };
            px[y * stride + i] = match row[0] {
                0 => row[1 + i],
                1 => row[1 + i].wrapping_add(left),
                f => panic!("filter {f} is not produced by the writer"),
            };
        }
    }
    (w, h, px)
}

/// Checks the surface against `tests/golden/paint/<name>.png`.
#[track_caller]
pub fn check(name: &str, surface: &Surface) {
    let actual = encode_rgba(surface.width, surface.height, &surface.data);
    let path = golden_path(name);
    if std::env::var_os(UPDATE_VAR).is_some() {
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        std::fs::write(&path, &actual).expect("writes the golden");
        return;
    }
    let Ok(expected) = std::fs::read(&path) else {
        panic!(
            "missing golden {}: set {UPDATE_VAR}=1 to create it",
            path.display()
        );
    };
    if expected == actual {
        return;
    }
    let dir = std::env::temp_dir().join("atlas-ui-golden");
    std::fs::create_dir_all(&dir).expect("a temp folder");
    let out = dir.join(format!("{name}.actual.png"));
    std::fs::write(&out, &actual).expect("writes the actual image");
    let (w, h, old) = decode(&expected);
    let differing = if (w, h) == (surface.width, surface.height) {
        old.chunks(4)
            .zip(surface.data.chunks(4))
            .filter(|(a, b)| a != b)
            .count()
    } else {
        usize::MAX
    };
    panic!(
        "golden {name} differs ({differing} pixels); actual image: {}",
        out.display()
    );
}
