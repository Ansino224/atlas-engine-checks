//! Tests of `png`.

use proptest::prelude::*;

use super::{adler32, chunk, crc32, decode_png, encode_png, paeth, SIGNATURE};

fn gradient(width: u32, height: u32) -> Vec<u8> {
    (0..width * height * 4)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect()
}

/// A PNG with the given header fields and zlib bytes, with correct chunk checksums.
fn craft(width: u32, height: u32, fields: [u8; 5], zlib: &[u8]) -> Vec<u8> {
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&fields);
    let mut out = SIGNATURE.to_vec();
    chunk(&mut out, *b"IHDR", &header);
    chunk(&mut out, *b"IDAT", zlib);
    chunk(&mut out, *b"IEND", &[]);
    out
}

/// The zlib stream of one stored block holding `raw`.
fn stored(raw: &[u8]) -> Vec<u8> {
    let length = u16::try_from(raw.len()).unwrap();
    let mut zlib = vec![0x78, 0x01, 1];
    zlib.extend_from_slice(&length.to_le_bytes());
    zlib.extend_from_slice(&(!length).to_le_bytes());
    zlib.extend_from_slice(raw);
    zlib.extend_from_slice(&adler32(raw).to_be_bytes());
    zlib
}

#[test]
fn checksums_match_their_known_answers() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
}

#[test]
fn an_image_round_trips_even_when_it_needs_several_stored_blocks() {
    for (w, h) in [(1, 1), (3, 2), (300, 300)] {
        let pixels = gradient(w, h);
        let png = encode_png(w, h, &pixels).unwrap();
        let (dw, dh, decoded) = decode_png(&png).unwrap();
        assert_eq!((dw, dh), (w, h));
        assert_eq!(decoded, pixels, "{w}x{h}");
    }
}

proptest! {
    #[test]
    fn any_small_image_round_trips(w in 1_u32..24, h in 1_u32..24, seed in any::<u32>()) {
        let pixels: Vec<u8> = (0..w * h * 4)
            .map(|i| (i.wrapping_add(seed).wrapping_mul(2_246_822_519) >> 11) as u8)
            .collect();
        let png = encode_png(w, h, &pixels).unwrap();
        prop_assert_eq!(decode_png(&png).unwrap(), (w, h, pixels));
    }
}

#[test]
fn the_encoder_rejects_bad_sizes() {
    assert!(encode_png(0, 1, &[]).is_err());
    assert!(encode_png(2, 2, &[0; 15]).is_err());
    assert!(encode_png(1, 1, &[0; 5]).is_err());
}

fn reason(png: &[u8]) -> String {
    let error = decode_png(png).unwrap_err().to_string();
    assert!(error.contains("ATL-IMAGE-0002"), "{error}");
    error
}

#[test]
fn damaged_and_truncated_files_are_refused_not_misread() {
    let good = encode_png(4, 4, &gradient(4, 4)).unwrap();
    let mut bad_signature = good.clone();
    bad_signature[1] = b'X';
    assert!(reason(&bad_signature).contains("signature"));
    assert!(reason(&[]).contains("signature"));
    let mut bad_crc = good.clone();
    let middle = bad_crc.len() / 2;
    bad_crc[middle] ^= 0xFF;
    assert!(
        reason(&bad_crc).contains("checksum"),
        "{}",
        reason(&bad_crc)
    );
    // Only the checksum field of the image-data chunk is damaged (it ends just before the
    // 12 bytes of the end chunk): the data itself is intact, so this must be the chunk
    // checksum that refuses it.
    let mut only_crc = good.clone();
    let crc_last_byte = only_crc.len() - 12 - 1;
    only_crc[crc_last_byte] ^= 0x01;
    let error = reason(&only_crc);
    assert!(error.contains("chunk IDAT"), "{error}");
    for cut in [9, 20, good.len() / 2, good.len() - 1] {
        let error = reason(&good[..cut]);
        assert!(
            error.contains("ends") || error.contains("checksum"),
            "{cut}: {error}"
        );
    }
}

#[test]
fn what_the_writer_does_not_produce_is_named_and_refused() {
    let raw = vec![0_u8; 1 + 4];
    let good = stored(&raw);
    // Unknown colour type, method fields and a filter type that does not exist.
    assert!(reason(&craft(1, 1, [8, 5, 0, 0, 0], &good)).contains("colour type"));
    assert!(reason(&craft(1, 1, [8, 6, 1, 0, 0], &good)).contains("method"));
    assert!(reason(&craft(1, 1, [8, 6, 0, 1, 0], &good)).contains("method"));
    assert!(reason(&craft(1, 1, [8, 6, 0, 0, 0], &stored(&[5, 0, 0, 0, 0]))).contains("filter"));
    // Wrong image data length, wrong adler, inconsistent stored length.
    assert!(reason(&craft(2, 1, [8, 6, 0, 0, 0], &good)).contains("length"));
    let mut adler = good.clone();
    let last = adler.len() - 1;
    adler[last] ^= 1;
    assert!(reason(&craft(1, 1, [8, 6, 0, 0, 0], &adler)).contains("checksum"));
    let mut nlen = good.clone();
    nlen[5] ^= 1;
    assert!(reason(&craft(1, 1, [8, 6, 0, 0, 0], &nlen)).contains("length"));
}

#[test]
fn absurd_sizes_are_refused_before_anything_is_allocated() {
    let good = stored(&[0; 5]);
    assert!(reason(&craft(100_000, 1, [8, 6, 0, 0, 0], &good)).contains("not supported"));
    assert!(reason(&craft(0, 1, [8, 6, 0, 0, 0], &good)).contains("not supported"));
    assert!(reason(&craft(16_384, 16_384, [8, 6, 0, 0, 0], &good)).contains("too many"));
}

#[test]
fn unknown_chunks_between_the_known_ones_are_skipped() {
    let pixels = gradient(2, 2);
    let png = encode_png(2, 2, &pixels).unwrap();
    // Insert an ancillary chunk after the header (13 + 12 bytes of IHDR chunk).
    let at = SIGNATURE.len() + 25;
    let mut with_extra = png[..at].to_vec();
    chunk(&mut with_extra, *b"tEXt", b"Comment\0hello");
    with_extra.extend_from_slice(&png[at..]);
    assert_eq!(decode_png(&with_extra).unwrap().2, pixels);
}

// ---- compressed data, filters and colour types ----

const DATA: &str = "tests/data";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(DATA)
            .join(name),
    )
    .unwrap()
}

/// A PNG with extra chunks (name, body) between the header and the data.
fn craft_with(
    width: u32,
    height: u32,
    fields: [u8; 5],
    extra: &[(&[u8; 4], &[u8])],
    idat: &[&[u8]],
) -> Vec<u8> {
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&fields);
    let mut out = SIGNATURE.to_vec();
    chunk(&mut out, *b"IHDR", &header);
    for (name, body) in extra {
        chunk(&mut out, **name, body);
    }
    for part in idat {
        chunk(&mut out, *b"IDAT", part);
    }
    chunk(&mut out, *b"IEND", &[]);
    out
}

fn gray_rows(width: u32, rows: &[&[u8]]) -> Vec<u8> {
    let raw: Vec<u8> = rows.concat();
    craft(width, rows.len() as u32, [8, 0, 0, 0, 0], &stored(&raw))
}

fn grays(values: &[u8]) -> Vec<u8> {
    values.iter().flat_map(|&g| [g, g, g, 255]).collect()
}

#[test]
fn png_filters_roundtrip_each_type() {
    // Rows of three gray pixels filtered by None, Sub, Up, Average and Paeth (worked by hand).
    let png = gray_rows(
        3,
        &[
            &[0, 10, 20, 30],
            &[1, 5, 1, 1],
            &[2, 1, 1, 1],
            &[3, 1, 1, 1],
            &[4, 1, 1, 1],
        ],
    );
    let (w, h, rgba) = decode_png(&png).unwrap();
    assert_eq!((w, h), (3, 5));
    assert_eq!(
        rgba,
        grays(&[10, 20, 30, 5, 6, 7, 6, 7, 8, 4, 6, 8, 5, 7, 9])
    );
    // Paeth tie: a = 1, b = 4, c = 3 gives pa = pc, and `a` must win.
    let png = gray_rows(2, &[&[0, 3, 4], &[4, 254, 6]]);
    assert_eq!(decode_png(&png).unwrap().2, grays(&[3, 4, 1, 7]));
    // Paeth tie: a = 4, b = 1, c = 3 gives pb = pc, and `b` must win.
    let png = gray_rows(2, &[&[0, 3, 1], &[4, 1, 8]]);
    assert_eq!(decode_png(&png).unwrap().2, grays(&[3, 1, 4, 9]));
    // Wrap-around: Sub with 200 + 100 stays a byte.
    let png = gray_rows(2, &[&[1, 200, 100]]);
    assert_eq!(decode_png(&png).unwrap().2, grays(&[200, 44]));
    // Three bytes per pixel: Sub and Average look back three bytes, not one.
    let rgb = craft(
        2,
        2,
        [8, 2, 0, 0, 0],
        &stored(&[1, 1, 2, 3, 1, 1, 1, 3, 1, 1, 1, 1, 1, 1]),
    );
    assert_eq!(
        decode_png(&rgb).unwrap().2,
        [1, 2, 3, 255, 2, 3, 4, 255, 1, 2, 2, 255, 2, 3, 4, 255]
    );
    // The files made by Python: all five filters cycling over the rows, split over many IDATs.
    for (name, expected) in [
        ("filters_rgb", "filters_rgb.rgba"),
        ("filters_gray", "filters_gray.rgba"),
    ] {
        let (_, _, rgba) = decode_png(&fixture(&format!("{name}.png"))).unwrap();
        assert!(rgba == fixture(expected), "{name}");
    }
}

#[test]
fn png_colour_types_convert_to_rgba() {
    // Grayscale.
    let png = craft(2, 1, [8, 0, 0, 0, 0], &stored(&[0, 7, 200]));
    assert_eq!(
        decode_png(&png).unwrap().2,
        [7, 7, 7, 255, 200, 200, 200, 255]
    );
    // Grayscale with alpha.
    let png = craft(2, 1, [8, 4, 0, 0, 0], &stored(&[0, 7, 100, 200, 50]));
    assert_eq!(
        decode_png(&png).unwrap().2,
        [7, 7, 7, 100, 200, 200, 200, 50]
    );
    // RGB.
    let png = craft(2, 1, [8, 2, 0, 0, 0], &stored(&[0, 1, 2, 3, 4, 5, 6]));
    assert_eq!(decode_png(&png).unwrap().2, [1, 2, 3, 255, 4, 5, 6, 255]);
    // RGBA.
    let png = craft(1, 1, [8, 6, 0, 0, 0], &stored(&[0, 1, 2, 3, 4]));
    assert_eq!(decode_png(&png).unwrap().2, [1, 2, 3, 4]);
    // Palette, with and without a transparency table (shorter than the palette).
    let plte: &[u8] = &[10, 11, 12, 20, 21, 22, 30, 31, 32];
    let data = stored(&[0, 2, 0, 1]);
    let png = craft_with(3, 1, [8, 3, 0, 0, 0], &[(b"PLTE", plte)], &[&data]);
    assert_eq!(
        decode_png(&png).unwrap().2,
        [30, 31, 32, 255, 10, 11, 12, 255, 20, 21, 22, 255]
    );
    let png = craft_with(
        3,
        1,
        [8, 3, 0, 0, 0],
        &[(b"PLTE", plte), (b"tRNS", &[0, 128])],
        &[&data],
    );
    assert_eq!(
        decode_png(&png).unwrap().2,
        [30, 31, 32, 255, 10, 11, 12, 0, 20, 21, 22, 128]
    );
}

#[test]
fn png_palette_errors_are_named() {
    let data = stored(&[0, 3]);
    let plte: &[u8] = &[1, 2, 3, 4, 5, 6, 7, 8, 9];
    assert!(reason(&craft_with(1, 1, [8, 3, 0, 0, 0], &[], &[&data])).contains("palette"));
    assert!(reason(&craft_with(
        1,
        1,
        [8, 3, 0, 0, 0],
        &[(b"PLTE", &plte[..8])],
        &[&data]
    ))
    .contains("palette"));
    assert!(reason(&craft_with(
        1,
        1,
        [8, 3, 0, 0, 0],
        &[(b"PLTE", plte)],
        &[&data]
    ))
    .contains("palette"));
    assert!(reason(&craft_with(
        1,
        1,
        [8, 3, 0, 0, 0],
        &[(b"PLTE", plte), (b"tRNS", &[0; 4])],
        &[&stored(&[0, 0])]
    ))
    .contains("palette"));
}

#[test]
fn png_multiple_idat_chunks() {
    let raw = [0, 1, 2, 3, 4, 0, 5, 6, 7, 8];
    let zlib = stored(&raw);
    for cut in [1, 2, 7, zlib.len() - 1] {
        let png = craft_with(
            1,
            2,
            [8, 6, 0, 0, 0],
            &[],
            &[&zlib[..cut], &[], &zlib[cut..]],
        );
        assert_eq!(
            decode_png(&png).unwrap().2,
            [1, 2, 3, 4, 5, 6, 7, 8],
            "cut {cut}"
        );
    }
}

#[test]
fn png_depth_colour_type_and_interlace_refusals_are_named() {
    let data = stored(&[0; 9]);
    // Depths that a colour type does not allow, a colour type that does not exist, a bad
    // interlace method, and a colour key of the wrong length.
    assert!(reason(&craft(1, 1, [16, 3, 0, 0, 0], &data)).contains("bit depth 16"));
    assert!(reason(&craft(1, 1, [3, 0, 0, 0, 0], &data)).contains("bit depth 3"));
    assert!(reason(&craft(1, 1, [2, 2, 0, 0, 0], &data)).contains("bit depth 2"));
    assert!(reason(&craft(1, 1, [8, 1, 0, 0, 0], &data)).contains("colour type 1"));
    assert!(reason(&craft(1, 1, [8, 6, 0, 0, 2], &data)).contains("interlace method 2"));
    let short_key: &[u8] = &[0];
    let data = stored(&[0, 0]);
    let png = craft_with(1, 1, [8, 0, 0, 0, 0], &[(b"tRNS", short_key)], &[&data]);
    assert!(reason(&png).contains("transparency"));
}

#[test]
fn png_gray_1_2_4_bit_decode() {
    // 1 bit: rows 10110 and 00001, each padded with zero bits to a whole byte.
    let png = craft(
        5,
        2,
        [1, 0, 0, 0, 0],
        &stored(&[0, 0b1011_0000, 0, 0b0000_1000]),
    );
    assert_eq!(
        decode_png(&png).unwrap().2,
        grays(&[255, 0, 255, 255, 0, 0, 0, 0, 0, 255])
    );
    // 2 bits: values 0, 1, 3 (00 01 11), scaled to 0, 85, 255.
    let png = craft(3, 1, [2, 0, 0, 0, 0], &stored(&[0, 0b0001_1100]));
    assert_eq!(decode_png(&png).unwrap().2, grays(&[0, 85, 255]));
    // 4 bits: values 0, 5, 15, scaled to 0, 85, 255.
    let png = craft(
        3,
        1,
        [4, 0, 0, 0, 0],
        &stored(&[0, 0b0000_0101, 0b1111_0000]),
    );
    assert_eq!(decode_png(&png).unwrap().2, grays(&[0, 85, 255]));
}

#[test]
fn png_palette_1_2_4_bit_decode() {
    // 1 bit, two entries: indices 1 0 0 1 1 (10011 padded).
    let plte: &[u8] = &[10, 11, 12, 20, 21, 22];
    let data = stored(&[0, 0b1001_1000]);
    let png = craft_with(5, 1, [1, 3, 0, 0, 0], &[(b"PLTE", plte)], &[&data]);
    assert_eq!(
        decode_png(&png).unwrap().2,
        [20, 21, 22, 255, 10, 11, 12, 255, 10, 11, 12, 255, 20, 21, 22, 255, 20, 21, 22, 255]
    );
    // 2 bits, four entries: indices 3 0 2 (11 00 10 padded).
    let plte: &[u8] = &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let data = stored(&[0, 0b1100_1000]);
    let png = craft_with(3, 1, [2, 3, 0, 0, 0], &[(b"PLTE", plte)], &[&data]);
    assert_eq!(
        decode_png(&png).unwrap().2,
        [10, 11, 12, 255, 1, 2, 3, 255, 7, 8, 9, 255]
    );
    // 4 bits, sixteen entries: indices 15 4 9 (1111 0100 1001 padded).
    let plte: Vec<u8> = (0..16_u8).flat_map(|i| [i, i + 1, i + 2]).collect();
    let plte: &[u8] = &plte;
    let data = stored(&[0, 0b1111_0100, 0b1001_0000]);
    let png = craft_with(3, 1, [4, 3, 0, 0, 0], &[(b"PLTE", plte)], &[&data]);
    assert_eq!(
        decode_png(&png).unwrap().2,
        [15, 16, 17, 255, 4, 5, 6, 255, 9, 10, 11, 255]
    );
}

#[test]
fn png_16_bit_each_colour_type_reduces_to_high_byte() {
    // Gray: 0x80FF and 0x0001 become 0x80 and 0x00.
    let png = craft(
        2,
        1,
        [16, 0, 0, 0, 0],
        &stored(&[0, 0x80, 0xFF, 0x00, 0x01]),
    );
    assert_eq!(decode_png(&png).unwrap().2, grays(&[0x80, 0x00]));
    // Gray with alpha: (0xABCD, 0x1234).
    let png = craft(
        1,
        1,
        [16, 4, 0, 0, 0],
        &stored(&[0, 0xAB, 0xCD, 0x12, 0x34]),
    );
    assert_eq!(decode_png(&png).unwrap().2, [0xAB, 0xAB, 0xAB, 0x12]);
    // RGB: 0x0102, 0x0304, 0x0506.
    let png = craft(1, 1, [16, 2, 0, 0, 0], &stored(&[0, 1, 2, 3, 4, 5, 6]));
    assert_eq!(decode_png(&png).unwrap().2, [1, 3, 5, 255]);
    // RGBA: 0x0102, 0x0304, 0x0506, 0x0708.
    let png = craft(
        1,
        1,
        [16, 6, 0, 0, 0],
        &stored(&[0, 1, 2, 3, 4, 5, 6, 7, 8]),
    );
    assert_eq!(decode_png(&png).unwrap().2, [1, 3, 5, 7]);
    // Pillow's 16-bit gray file is all zeros.
    assert_eq!(
        decode_png(&fixture("pillow_16bit.png")).unwrap().2,
        [0, 0, 0, 255].repeat(16)
    );
}

#[test]
fn png_gray_colour_key_makes_matching_pixels_transparent() {
    // 8 bit, key 7: the pixels of value 7 are transparent, the others stay opaque.
    let key: &[u8] = &[0, 7];
    let data = stored(&[0, 7, 8, 7]);
    let png = craft_with(3, 1, [8, 0, 0, 0, 0], &[(b"tRNS", key)], &[&data]);
    assert_eq!(
        decode_png(&png).unwrap().2,
        [7, 7, 7, 0, 8, 8, 8, 255, 7, 7, 7, 0]
    );
    // 2 bit, key 1 (values 1 2 1): the key is the file value, not its scaled 85.
    let key: &[u8] = &[0, 1];
    let data = stored(&[0, 0b0110_0100]);
    let png = craft_with(3, 1, [2, 0, 0, 0, 0], &[(b"tRNS", key)], &[&data]);
    assert_eq!(
        decode_png(&png).unwrap().2,
        [85, 85, 85, 0, 170, 170, 170, 255, 85, 85, 85, 0]
    );
}

#[test]
fn png_rgb_colour_key_makes_matching_pixels_transparent() {
    // Key (1, 2, 3): all three samples must match. The middle pixel differs in blue only.
    let key: &[u8] = &[0, 1, 0, 2, 0, 3];
    let data = stored(&[0, 1, 2, 3, 1, 2, 4, 1, 2, 3]);
    let png = craft_with(3, 1, [8, 2, 0, 0, 0], &[(b"tRNS", key)], &[&data]);
    assert_eq!(
        decode_png(&png).unwrap().2,
        [1, 2, 3, 0, 1, 2, 4, 255, 1, 2, 3, 0]
    );
}

#[test]
fn png_colour_key_compares_at_file_depth() {
    // 16-bit gray, key 0x0100: 0x0100 matches; 0x0101 has the same high byte and does not.
    let key: &[u8] = &[0x01, 0x00];
    let data = stored(&[0, 0x01, 0x00, 0x01, 0x01]);
    let png = craft_with(2, 1, [16, 0, 0, 0, 0], &[(b"tRNS", key)], &[&data]);
    assert_eq!(decode_png(&png).unwrap().2, [1, 1, 1, 0, 1, 1, 1, 255]);
    // 16-bit RGB, key (0x0100, 0x0200, 0x0300): the second pixel differs in one low byte.
    let key: &[u8] = &[1, 0, 2, 0, 3, 0];
    let data = stored(&[0, 1, 0, 2, 0, 3, 0, 1, 1, 2, 0, 3, 0]);
    let png = craft_with(2, 1, [16, 2, 0, 0, 0], &[(b"tRNS", key)], &[&data]);
    assert_eq!(decode_png(&png).unwrap().2, [1, 2, 3, 0, 1, 2, 3, 255]);
    // 4-bit gray, key 5 (values 5 and 4): the match is on the 4-bit value.
    let key: &[u8] = &[0, 5];
    let data = stored(&[0, 0b0101_0100]);
    let png = craft_with(2, 1, [4, 0, 0, 0, 0], &[(b"tRNS", key)], &[&data]);
    assert_eq!(
        decode_png(&png).unwrap().2,
        [85, 85, 85, 0, 68, 68, 68, 255]
    );
}

#[test]
fn png_16_bit_sub_filter_steps_over_whole_samples() {
    // Sub with two bytes a pixel: 0x0102, then 0x0102 + 0x0102 = 0x0204. Stepping one byte
    // back instead would give high bytes 1 and 4.
    let png = craft(2, 1, [16, 0, 0, 0, 0], &stored(&[1, 1, 2, 1, 2]));
    assert_eq!(decode_png(&png).unwrap().2, grays(&[1, 2]));
}

#[test]
fn png_row_padding_for_sub_byte_depths() {
    // 1 bit, width 3: one byte a row; the five padding bits are ignored whatever they hold.
    let png = craft(3, 1, [1, 0, 0, 0, 0], &stored(&[0, 0b1011_1111]));
    assert_eq!(decode_png(&png).unwrap().2, grays(&[255, 0, 255]));
    // 2 bits, width 5: two bytes a row. The Up filter of row 2 works on the padded rows, so
    // the filtered bytes are row 2 minus row 1 byte by byte: 0x55 - 0x1B and 0x40 - 0x00.
    let png = craft(
        5,
        2,
        [2, 0, 0, 0, 0],
        &stored(&[0, 0x1B, 0x00, 2, 0x3A, 0x40]),
    );
    assert_eq!(
        decode_png(&png).unwrap().2,
        grays(&[0, 85, 170, 255, 0, 85, 85, 85, 85, 85])
    );
}

#[test]
fn png_bad_palette_index_is_named_error() {
    // Two palette entries, but a 2-bit index 3 names a third one.
    let plte: &[u8] = &[1, 2, 3, 4, 5, 6];
    let data = stored(&[0, 0b1100_0000]);
    let png = craft_with(1, 1, [2, 3, 0, 0, 0], &[(b"PLTE", plte)], &[&data]);
    assert!(reason(&png).contains("palette entry"));
}

/// The Adam7 scanlines of `rgba` (width x height, 4 bytes a pixel): each pass holds its own
/// rows, the filters cycle 0..4 over the rows of a pass, and empty passes have no bytes.
fn adam7_raw(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    const PASSES: [(usize, usize, usize, usize); 7] = [
        (0, 0, 8, 8),
        (4, 0, 8, 8),
        (0, 4, 4, 8),
        (2, 0, 4, 4),
        (0, 2, 2, 4),
        (1, 0, 2, 2),
        (0, 1, 1, 2),
    ];
    let mut raw = Vec::new();
    for (x0, y0, dx, dy) in PASSES {
        let xs: Vec<usize> = (x0..width).step_by(dx).collect();
        let ys: Vec<usize> = (y0..height).step_by(dy).collect();
        if xs.is_empty() || ys.is_empty() {
            continue;
        }
        let mut prev = vec![0_u8; xs.len() * 4];
        for (n, &y) in ys.iter().enumerate() {
            let mut row = Vec::with_capacity(xs.len() * 4);
            for &x in &xs {
                let at = (y * width + x) * 4;
                row.extend_from_slice(&rgba[at..at + 4]);
            }
            let kind = (n % 5) as u8;
            raw.push(kind);
            for i in 0..row.len() {
                let a = if i >= 4 { row[i - 4] } else { 0 };
                let b = prev[i];
                let c = if i >= 4 { prev[i - 4] } else { 0 };
                let predicted = match kind {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => u8::midpoint(a, b),
                    _ => paeth(a, b, c),
                };
                raw.push(row[i].wrapping_sub(predicted));
            }
            prev = row;
        }
    }
    raw
}

#[test]
fn png_adam7_decodes_to_the_same_pixels_as_the_non_interlaced_file() {
    let (w, h) = (13_u32, 9_u32);
    let pixels = gradient(w, h);
    let plain = encode_png(w, h, &pixels).unwrap();
    let interlaced = craft(w, h, [8, 6, 0, 0, 1], &stored(&adam7_raw(13, 9, &pixels)));
    assert_eq!(decode_png(&plain).unwrap().2, pixels);
    assert_eq!(decode_png(&interlaced).unwrap().2, pixels);
}

#[test]
fn png_adam7_tiny_images_with_empty_passes() {
    // 1x1 has data in pass 1 only; 2x2 and 3x5 leave several passes empty.
    for (w, h) in [(1_u32, 1_u32), (2, 2), (3, 5)] {
        let pixels = gradient(w, h);
        let raw = adam7_raw(w as usize, h as usize, &pixels);
        let png = craft(w, h, [8, 6, 0, 0, 1], &stored(&raw));
        assert_eq!(decode_png(&png).unwrap().2, pixels, "{w}x{h}");
    }
}

#[test]
fn png_random_images_at_each_depth_match_pillow() {
    // tests/data/depths: images made by make_fixtures.py with random pixels at every colour
    // type and depth, plain and Adam7, with colour keys and tiny interlaced images. The
    // expected files are Pillow's RGBA reading, or the PNG rule where Pillow reads differently.
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(DATA)
        .join("depths");
    let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "png"))
        .collect();
    paths.sort();
    assert!(paths.len() >= 43, "only {} images", paths.len());
    for path in &paths {
        let (_, _, rgba) = decode_png(&std::fs::read(path).unwrap()).unwrap();
        let expected = std::fs::read(path.with_extension("rgba")).unwrap();
        assert!(rgba == expected, "{}", path.display());
    }
}

#[test]
fn compressed_png_decodes_to_expected_pixels() {
    for name in [
        "pillow_rgba",
        "pillow_rgb",
        "pillow_gray",
        "pillow_graya",
        "pillow_palette",
        "filters_rgb",
        "filters_gray",
    ] {
        let (w, h, rgba) = decode_png(&fixture(&format!("{name}.png"))).unwrap();
        assert_eq!((w, h), (37, 23), "{name}");
        assert!(rgba == fixture(&format!("{name}.rgba")), "{name}");
    }
}

#[test]
fn a_decompression_bomb_is_refused_without_the_memory() {
    // 16384 x 4096 pixels claimed, a few bytes of data: refused as short, not allocated.
    let png = craft(16_384, 4_096, [8, 6, 0, 0, 0], &stored(&[0; 5]));
    assert!(reason(&png).contains("length"));
}

#[test]
fn a_comment_is_kept_and_the_picture_is_the_same() {
    let image = crate::Image::new(3, 2, gradient(3, 2)).unwrap();
    let png = image.to_png_with_comment("why \u{e9}").unwrap(); // lang-ignore
    assert_eq!(crate::Image::from_png(&png).unwrap(), image);
    let body = "iTXtComment\0\0\0\0\0why \u{e9}".as_bytes(); // lang-ignore
    assert!(png.windows(body.len()).any(|w| w == body));
    // Outside its chunk the file is the plain one.
    let plain = image.to_png().unwrap();
    let last = plain.len() - 12;
    assert_eq!(png[..last], plain[..last]);
    assert_eq!(png[png.len() - 12..], plain[last..]);

    assert_eq!(png.len(), plain.len() + 12 + 12 + "why \u{e9}".len()); // lang-ignore
}
