//! The `sound` block of a settings document: its text, and what the importer makes of it.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_audio::{
    decode, encode_qoa, encode_wav16, Clip, LoadType, SoundSettings, StoredAs, AUTO_DECODED_BYTES,
};
use atlas_core::fuzz::mutations;
use proptest::prelude::*;

use crate::sound::{sound_of, sound_settings_of, SoundAsset, SoundEncoding};
use crate::ImportSettings;

const SWEEP: &[u8] = include_bytes!("../tests/data/sweep_mono.ogg");
const NAME: &str = "sounds/tone.wav";

/// Every key, with a value that is not the default.
pub(crate) fn every_setting() -> SoundSettings {
    SoundSettings {
        gain_db: -6.5,
        trim: Some([0.25, 1.5]),
        fade_in: 0.125,
        fade_out: 0.25,
        loop_points: Some([12_000, 60_000]),
        force_mono: true,
        load: LoadType::Compressed,
        encoding: StoredAs::Pcm16,
    }
}

const TEXT: &str = "//! atlas import 1
{ sound: { gain_db: -6.5, trim: [0.25, 1.5], fade_in: 0.125, fade_out: 0.25, loop: [12000, 60000], force_mono: true, load: \"compressed\", encoding: \"pcm16\" } }
";

fn block(text: &str) -> String {
    format!("//! atlas import 1\n{{ sound: {{ {text} }} }}\n")
}

fn read(text: &str) -> Result<SoundSettings, String> {
    sound_settings_of(NAME, Some(&block(text))).map_err(|e| e.to_string())
}

fn clip(frames: usize) -> Clip {
    let samples = (0..frames).map(|n| (n % 100) as f32 / 200.0).collect();
    Clip::new(48_000, 1, samples).unwrap()
}

fn cooked(bytes: &[u8], text: &str) -> SoundAsset {
    sound_of(NAME, bytes, Some(&block(text))).unwrap()
}

#[test]
fn every_key_of_a_sound_reads_and_writes() {
    assert_eq!(
        sound_settings_of(NAME, Some(TEXT)).unwrap(),
        every_setting()
    );
    let written = ImportSettings {
        sound: every_setting(),
        ..ImportSettings::default()
    };
    let text = written.to_text().unwrap();
    assert_eq!(ImportSettings::parse("a.atl", &text).unwrap(), written);
    let plain = ImportSettings::default().to_text().unwrap();
    assert!(!plain.contains("sound"), "{plain}");
    assert_eq!(sound_settings_of(NAME, None).unwrap(), read("").unwrap());
    // Whole numbers are numbers, and no loop can be said.
    let whole = read("gain_db: 6, trim: [0, 2], loop: \"none\"").unwrap();
    assert_eq!((whole.gain_db, whole.trim), (6.0, Some([0.0, 2.0])));
    assert_eq!(whole.loop_points, None);
    for (name, load) in [
        ("auto", LoadType::Auto),
        ("decoded", LoadType::Decoded),
        ("compressed", LoadType::Compressed),
        ("streamed", LoadType::Streamed),
    ] {
        assert_eq!(read(&format!("load: \"{name}\"")).unwrap().load, load);
    }
    for (name, encoding) in [
        ("auto", StoredAs::Auto),
        ("qoa", StoredAs::Qoa),
        ("pcm16", StoredAs::Pcm16),
        ("vorbis_kept", StoredAs::VorbisKept),
    ] {
        let found = read(&format!("encoding: \"{name}\"")).unwrap();
        assert_eq!(found.encoding, encoding);
    }
}

#[test]
fn bad_sound_settings_name_the_key() {
    for (text, reason) in [
        ("gain: 3", "sound.gain"),
        ("gain_db: \"loud\"", "sound.gain_db"),
        ("gain_db: 24.5", "gain_db is -60 to 24"),
        ("trim: 1.0", "sound.trim"),
        ("trim: [1.0]", "sound.trim"),
        ("trim: [1.0, 2.0, 3.0]", "sound.trim"),
        ("trim: [2.0, 1.0]", "start first"),
        ("fade_in: true", "sound.fade_in"),
        ("fade_out: -1.0", "0 to 86400"),
        ("loop: \"all\"", "sound.loop"),
        ("loop: [1.5, 2.5]", "sound.loop"),
        ("loop: [-1, 5]", "sound.loop"),
        ("loop: [5, 5]", "start first"),
        ("force_mono: 1", "sound.force_mono"),
        ("load: \"lazy\"", "sound.load"),
        ("load: 1", "sound.load"),
        ("encoding: \"mp3\"", "sound.encoding"),
    ] {
        let error = read(text).unwrap_err();
        assert!(
            error.contains("ATL-IMPORT-0005") && error.contains("tone.wav.atl"),
            "{error}"
        );
        assert!(error.contains(reason), "{text}: {error}");
    }
    let error = sound_settings_of(NAME, Some("//! atlas import 1\n{ sound: 3 }\n"));
    assert_eq!(error.unwrap_err().code().to_string(), "ATL-IMPORT-0005");
    let invalid = ImportSettings {
        sound: SoundSettings {
            gain_db: f64::NAN,
            ..SoundSettings::default()
        },
        ..ImportSettings::default()
    };
    let error = invalid.to_text().unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-IMPORT-0005");
}

#[test]
fn the_settings_are_applied_before_the_sound_is_stored() {
    let clip = clip(96_000);
    let wav = encode_wav16(&clip);
    let asset = sound_of(NAME, &wav, Some(TEXT)).unwrap();
    let applied = every_setting()
        .apply(NAME, &decode(NAME, &wav).unwrap())
        .unwrap();
    assert_eq!(asset.data, encode_wav16(&applied));
    assert_eq!(
        (asset.encoding, asset.load),
        (SoundEncoding::Pcm16, LoadType::Compressed)
    );
    assert_eq!(
        (asset.rate, asset.channels, asset.frames),
        (48_000, 1, 60_000)
    );
    assert_eq!(asset.loop_points, Some([0, 48_000]));
    let product = asset.product();
    assert_eq!(
        (product.rate, product.channels, product.frames),
        (48_000, 1, 60_000)
    );
    assert_eq!(
        (product.load, product.loop_points, &product.data),
        (LoadType::Compressed, Some([0, 48_000]), &asset.data)
    );
    let louder = cooked(&wav, "gain_db: 6.0");
    assert_ne!(louder.content_hash, cooked(&wav, "").content_hash);
    // What is kept beside the samples is in the hash too.
    let hashes: Vec<_> = [
        "",
        "load: \"compressed\"",
        "load: \"streamed\", encoding: \"qoa\"",
        "loop: [0, 5]",
        "loop: [0, 6]",
    ]
    .iter()
    .map(|text| cooked(&wav, text).content_hash)
    .collect();
    for (n, hash) in hashes.iter().enumerate() {
        assert!(!hashes[..n].contains(hash), "{n}");
    }
    let error = sound_of(NAME, &wav, Some(&block("trim: [0.0, 2.1]"))).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-AUDIO-0014");
    assert!(error.to_string().contains(NAME), "{error}");
}

#[test]
fn what_is_stored_follows_the_load_type_and_the_encoding() {
    let short = encode_wav16(&clip(4_800));
    let qoa = encode_qoa(&clip(4_800)).unwrap();
    for (bytes, text, encoding, load) in [
        (&short, "", SoundEncoding::Qoa, LoadType::Decoded),
        (
            &short,
            "load: \"streamed\"",
            SoundEncoding::Source,
            LoadType::Streamed,
        ),
        (
            &qoa,
            "load: \"streamed\"",
            SoundEncoding::Source,
            LoadType::Streamed,
        ),
        (
            &short,
            "load: \"compressed\"",
            SoundEncoding::Qoa,
            LoadType::Compressed,
        ),
        (
            &short,
            "load: \"streamed\", gain_db: 1.0",
            SoundEncoding::Qoa,
            LoadType::Streamed,
        ),
        (
            &short,
            "load: \"streamed\", encoding: \"pcm16\"",
            SoundEncoding::Pcm16,
            LoadType::Streamed,
        ),
        (
            &short,
            "encoding: \"pcm16\"",
            SoundEncoding::Pcm16,
            LoadType::Decoded,
        ),
    ] {
        let asset = cooked(bytes, text);
        assert_eq!((asset.encoding, asset.load), (encoding, load), "{text}");
        if encoding == SoundEncoding::Source {
            assert_eq!(asset.data, *bytes, "{text}");
        }
    }
    let vorbis = cooked(SWEEP, "encoding: \"vorbis_kept\", loop: [10, 20]");
    assert_eq!(
        (vorbis.encoding, vorbis.load),
        (SoundEncoding::Vorbis, LoadType::Decoded)
    );
    assert_eq!(vorbis.data, SWEEP);
    assert_eq!(vorbis.loop_points, Some([10, 20]));
    let streamed = cooked(SWEEP, "load: \"streamed\"");
    assert_eq!(streamed.encoding, SoundEncoding::Vorbis);
    for (bytes, text) in [
        (short.as_slice(), "encoding: \"vorbis_kept\""),
        (SWEEP, "encoding: \"vorbis_kept\", fade_in: 0.01"),
    ] {
        let error = sound_of(NAME, bytes, Some(&block(text))).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-AUDIO-0014", "{text}");
        assert!(error.to_string().contains("vorbis_kept"), "{error}");
    }
}

#[test]
fn auto_streams_a_file_over_one_mib_and_keeps_it() {
    let frames = (AUTO_DECODED_BYTES as usize - 44) / 2;
    let least = encode_wav16(&clip(frames));
    let over = encode_wav16(&clip(frames + 1));
    assert_eq!(least.len() as u64, AUTO_DECODED_BYTES);
    let least = cooked(&least, "");
    assert_eq!(
        (least.load, least.encoding),
        (LoadType::Decoded, SoundEncoding::Qoa)
    );
    let asset = cooked(&over, "");
    assert_eq!(
        (asset.load, asset.encoding),
        (LoadType::Streamed, SoundEncoding::Source)
    );
    assert_eq!(asset.data, over);
}

/// Damaged settings are refused with a code, or read into settings that write back the same.
#[test]
fn damaged_sound_settings_never_panic() {
    let mut accepted = 0;
    for bytes in mutations(TEXT.as_bytes(), 10_000) {
        let text = String::from_utf8_lossy(&bytes);
        let Ok(settings) = ImportSettings::parse("a.atl", &text) else {
            continue;
        };
        accepted += 1;
        let written = settings.to_text().unwrap();
        assert_eq!(ImportSettings::parse("a.atl", &written).unwrap(), settings);
    }
    assert!(accepted > 50, "only {accepted} damaged copies still read");
}

proptest! {
    #[test]
    fn arbitrary_sound_blocks_never_panic(text in "[ -~]{0,120}") {
        let _ = read(&text);
    }
}
