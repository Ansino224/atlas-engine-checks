//! The sound importer (AU-P3): effects are cooked to QOA (or 16-bit PCM) at import, so a replay
//! mixes the same samples on every machine; long Vorbis music is kept for decoding at run time;
//! damaged sounds are coded errors.

use std::sync::Arc;

use atlas_audio::{Mixer, MixerConfig, PlayParams, Sound};
use atlas_core::fuzz::mutations;

use crate::{
    ImportSettings, Imported, Importer, ImporterSet, SoundAsset, SoundCook, SoundEncoding,
    SoundImporter,
};

const SWEEP: &[u8] = include_bytes!("../tests/data/sweep_mono.ogg");

/// A 16-bit mono WAV of a 660 Hz tone at 32000 Hz with a decaying envelope, 0.2 s.
fn effect_wav() -> Vec<u8> {
    let frames: i32 = 6400;
    let mut data = Vec::new();
    let mut phase: i32 = 0;
    for n in 0..frames {
        // A triangle wave (integer maths only, so the source is the same everywhere).
        phase = (phase + 660 * 65_536 / 32_000) % 65_536;
        let tri = if phase < 32_768 {
            phase - 16_384
        } else {
            49_152 - phase
        };
        let s = i16::try_from(tri * (frames - n) / frames).unwrap_or(0);
        data.extend_from_slice(&s.to_le_bytes());
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&[1, 0, 1, 0]);
    out.extend_from_slice(&32_000u32.to_le_bytes());
    out.extend_from_slice(&64_000u32.to_le_bytes());
    out.extend_from_slice(&[2, 0, 16, 0]);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

fn sound(imported: Imported) -> SoundAsset {
    let Imported::Sound(sound) = imported else {
        unreachable!("the sound importer makes sounds");
    };
    sound
}

fn fnv(bits: impl Iterator<Item = u8>) -> u64 {
    bits.fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

#[test]
fn cooked_effect_mixes_the_same_on_every_target() {
    let set = ImporterSet::standard();
    let cooked = sound(
        set.import("sounds/hit.wav", &effect_wav(), &ImportSettings::default())
            .unwrap(),
    );
    assert_eq!(cooked.encoding, SoundEncoding::Qoa);
    assert_eq!(
        (cooked.rate, cooked.channels, cooked.frames),
        (32_000, 1, 6400)
    );
    // The cooked bytes come from integer maths only: the same file on every target.
    assert_eq!(
        fnv(cooked.data.iter().copied()),
        0xf59c_2862_88de_8325,
        "cooked bytes {:#x}",
        fnv(cooked.data.iter().copied())
    );

    // Mixed at another rate and pitch, the render is the same bits wherever it runs (the mixer's
    // own determinism, measured on x86_64; aarch64 is the cross-check build only).
    let clip = Arc::new(atlas_audio::decode("hit.qoa", &cooked.data).unwrap());
    let mut mixer = Mixer::new(MixerConfig::new(48_000)).unwrap();
    let params = PlayParams {
        pitch: 1.25,
        pan: -0.3,
        ..PlayParams::default()
    };
    mixer.play(Sound::Clip(clip), params).unwrap();
    let mut out = vec![0.0f32; 2 * 4096];
    mixer.render(&mut out).unwrap();
    let hash = fnv(out.iter().flat_map(|s| s.to_bits().to_le_bytes()));
    assert_eq!(hash, 0x71b2_57e8_466c_f013, "mix {hash:#x}");
    let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(peak > 0.1, "the mix is silent: {peak}");
}

#[test]
fn sound_importer_cooks_effects_and_keeps_music() {
    let settings = ImportSettings::default();
    // A short Vorbis sound is decoded once and cooked.
    let short = sound(SoundImporter::default().import(SWEEP, &settings).unwrap());
    assert_eq!(
        (short.encoding, short.channels, short.frames),
        (SoundEncoding::Qoa, 1, 13_230)
    );
    // Above the length limit it stays Vorbis, decoded at run time.
    let music = SoundImporter {
        stream_above_seconds: 0.5,
        ..SoundImporter::default()
    };
    let long = sound(music.import(SWEEP, &settings).unwrap());
    assert_eq!(long.encoding, SoundEncoding::Vorbis);
    assert_eq!(long.data, SWEEP);
    // 16-bit PCM when the project wants lossless effects.
    let pcm = SoundImporter {
        cook: SoundCook::Pcm16,
        ..SoundImporter::default()
    };
    let lossless = sound(pcm.import(&effect_wav(), &settings).unwrap());
    assert_eq!(lossless.encoding, SoundEncoding::Pcm16);
    let decoded = atlas_audio::decode("hit.wav", &lossless.data).unwrap();
    let source = atlas_audio::decode("hit.wav", &effect_wav()).unwrap();
    assert_eq!(decoded, source);
    // The same input gives the same asset, hash included.
    let again = sound(SoundImporter::default().import(SWEEP, &settings).unwrap());
    assert_eq!(again, short);
    assert_ne!(short.content_hash, lossless.content_hash);
    // The standard set finds it by extension.
    for name in ["a.wav", "b.QOA", "c.ogg"] {
        assert_eq!(
            ImporterSet::standard().find(name).unwrap().id(),
            "atlas.sound"
        );
    }
}

#[test]
fn damaged_sounds_are_import_errors() {
    let importer = SoundImporter::default();
    let settings = ImportSettings::default();
    let error = importer.import(&SWEEP[..200], &settings).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-IMPORT-0017");
    assert!(error.to_string().contains("ATL-AUDIO-"), "{error}");
    for bytes in mutations(&effect_wav()[..400], 2_000) {
        if let Err(error) = importer.import(&bytes, &settings) {
            assert_eq!(error.code().to_string(), "ATL-IMPORT-0017", "{error}");
        }
    }
}
