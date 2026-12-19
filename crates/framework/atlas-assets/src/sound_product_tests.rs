//! The sound product: round trip, every cut, and the refusal of damaged bytes (fuzz-lite).

use atlas_audio::{encode_qoa, encode_wav16, Clip, LoadType};
use atlas_core::fuzz::mutations;
use proptest::prelude::*;

use super::{decode_sound_product, encode_sound_product, SoundProduct};

const FILE: &str = "sounds/step.wav.sound";

fn clip(frames: u16) -> Clip {
    let samples = (0..frames).map(|n| f32::from(n % 50) / 100.0).collect();
    Clip::new(22_050, 1, samples).unwrap()
}

fn product(load: LoadType, loop_points: Option<[u64; 2]>, data: Vec<u8>) -> SoundProduct {
    SoundProduct {
        rate: 22_050,
        channels: 1,
        frames: 300,
        load,
        loop_points,
        data,
    }
}

fn sample() -> SoundProduct {
    let data = encode_qoa(&clip(300)).unwrap();
    product(LoadType::Compressed, Some([10, 290]), data)
}

#[test]
fn a_product_reads_back() {
    for load in [LoadType::Decoded, LoadType::Compressed, LoadType::Streamed] {
        for points in [None, Some([0, 300])] {
            let written = product(load, points, encode_wav16(&clip(300)));
            let bytes = encode_sound_product(&written);
            assert_eq!(decode_sound_product(FILE, &bytes).unwrap(), written);
        }
    }
}

#[test]
fn a_truncated_sound_product_is_a_coded_error() {
    let bytes = encode_sound_product(&sample());
    assert!(decode_sound_product(FILE, &bytes).is_ok());
    for end in 0..bytes.len() {
        let error = decode_sound_product(FILE, &bytes[..end]).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PACK-0013", "cut at {end}");
        assert!(error.to_string().contains(FILE), "{error}");
    }
    let mut longer = bytes;
    longer.push(0);
    let error = decode_sound_product(FILE, &longer).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PACK-0013");
}

#[test]
fn a_product_that_contradicts_its_sound_is_refused() {
    let good = sample();
    for (bad, reason) in [
        (
            SoundProduct {
                rate: 22_051,
                ..good.clone()
            },
            "another rate",
        ),
        (
            SoundProduct {
                channels: 2,
                ..good.clone()
            },
            "another rate",
        ),
        (
            SoundProduct {
                frames: 299,
                ..good.clone()
            },
            "another rate",
        ),
        (
            SoundProduct {
                loop_points: Some([10, 301]),
                ..good.clone()
            },
            "loop",
        ),
        (
            SoundProduct {
                loop_points: Some([10, 10]),
                ..good.clone()
            },
            "loop",
        ),
        (
            SoundProduct {
                frames: u64::MAX,
                ..good.clone()
            },
            "longer",
        ),
    ] {
        let bytes = encode_sound_product(&bad);
        let error = decode_sound_product(FILE, &bytes).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PACK-0013", "{error}");
        assert!(error.to_string().contains(reason), "{error}");
    }
    // The mark, the version, the load type and the loop flag.
    for (at, reason) in [(0, "mark"), (8, "version"), (26, "load"), (27, "flag")] {
        let mut bytes = encode_sound_product(&good);
        bytes[at] = 9;
        let error = decode_sound_product(FILE, &bytes).unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
    }
}

/// Damaged bytes are refused with a code, or read into a product that says what it holds.
#[test]
fn damaged_sound_products_never_panic() {
    let bytes = encode_sound_product(&sample());
    let mut read = 0;
    for damaged in mutations(&bytes, 20_000) {
        match decode_sound_product(FILE, &damaged) {
            Ok(product) => {
                assert_eq!(encode_sound_product(&product), damaged);
                read += 1;
            }
            Err(error) => {
                let code = error.code().to_string();
                assert!(
                    code == "ATL-PACK-0013" || code.starts_with("ATL-AUDIO-"),
                    "{error}"
                );
            }
        }
    }
    assert!(read > 50, "only {read} damaged products read");
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic_the_sound_product(
        bytes in prop::collection::vec(any::<u8>(), 0..200),
    ) {
        prop_assert!(decode_sound_product(FILE, &bytes).is_err());
        let mut with = b"ATLSOUND\x01\0\0\0".to_vec();
        with.extend(bytes);
        let _ = decode_sound_product(FILE, &with);
    }
}
