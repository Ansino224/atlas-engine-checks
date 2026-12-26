//! Sample programs, group audio: domain AUDIO (the WAV reader and the mixer of `atlas-audio`).
//! The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_audio::{Bus, Clip, Mixer, MixerConfig, PlayParams, Sound};

pub(super) fn audio_0001() -> AtlasError {
    let cut = b"RIFF\x04\0\0\0WAVE";
    atlas_audio::decode("door.wav", cut)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn audio_0002() -> AtlasError {
    let mut wav = b"RIFF\x24\0\0\0WAVEfmt \x10\0\0\0".to_vec();
    // PCM, 2 channels, 48000 Hz, 288000 bytes a second, 6 bytes a frame, 12 bits.
    wav.extend_from_slice(&[1, 0, 2, 0, 0x80, 0xbb, 0, 0, 0, 0x65, 0x04, 0, 6, 0, 12, 0]);
    wav.extend_from_slice(b"data\0\0\0\0");
    atlas_audio::decode("voice.wav", &wav)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn audio_0003() -> AtlasError {
    let run = || -> Result<()> {
        let mut mixer = Mixer::new(MixerConfig::new(48_000))?;
        let clip = Clip::new(48_000, 1, vec![0.5; 480])?;
        let params = PlayParams {
            pan: 2.0,
            ..PlayParams::default()
        };
        mixer.play(Sound::Clip(clip.into()), params)?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn audio_0004() -> AtlasError {
    let run = || -> Result<()> {
        let mut mixer = Mixer::new(MixerConfig::new(48_000))?;
        let clip = Clip::new(48_000, 1, vec![0.5; 480])?;
        let voice = mixer.play(Sound::Clip(clip.into()), PlayParams::default())?;
        mixer.stop(voice);
        mixer.set_gain(voice, 0.5)
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn audio_0005() -> AtlasError {
    Bus::from_name("voices").err().unwrap_or_else(unexpected)
}

pub(super) fn audio_0009() -> AtlasError {
    // The QOA magic and 4096 samples, then the file ends.
    atlas_audio::decode("step.qoa", b"qoaf\0\0\x10\0")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn audio_0010() -> AtlasError {
    // A first Ogg page that carries a Vorbis identification header but a zero checksum.
    let mut page = b"OggS\0\x02".to_vec();
    page.extend_from_slice(&[0; 8]); // granule
    page.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]); // serial, sequence, checksum
    page.extend_from_slice(&[1, 30]); // one segment of 30 bytes
    page.extend_from_slice(b"\x01vorbis");
    page.extend_from_slice(&[0; 23]);
    atlas_audio::decode("theme.ogg", &page)
        .err()
        .unwrap_or_else(unexpected)
}

/// One Ogg page (checksum right) holding an identification header with block sizes of 2^5,
/// below the 2^6 that Vorbis allows, and empty comment and setup headers.
const BAD_IDENT: [u8; 74] = [
    0x4f, 0x67, 0x67, 0x53, 0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x21, 0x5b, 0x67, 0x06, 0x03, 0x1e, 0x07, 0x07, 0x01, 0x76,
    0x6f, 0x72, 0x62, 0x69, 0x73, 0x00, 0x00, 0x00, 0x00, 0x01, 0x44, 0xac, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x55, 0x01, 0x03, 0x76, 0x6f, 0x72,
    0x62, 0x69, 0x73, 0x05, 0x76, 0x6f, 0x72, 0x62, 0x69, 0x73,
]; // fixed: a hand-made page, its checksum computed once

pub(super) fn audio_0011() -> AtlasError {
    atlas_audio::decode("theme.ogg", &BAD_IDENT)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn audio_0012() -> AtlasError {
    atlas_audio::decode("theme.flac", b"fLaC\0\0\0\x22")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn audio_0013() -> AtlasError {
    use atlas_audio::{SoundAsset, Span};
    let steps = SoundAsset {
        volume: Span { min: 1.0, max: 0.5 },
        ..SoundAsset::plain("sounds/step.wav")
    };
    steps
        .check("sounds/steps.atl")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn audio_0014() -> AtlasError {
    use atlas_audio::{Clip, SoundSettings};
    let settings = SoundSettings {
        trim: Some([0.0, 2.0]),
        ..SoundSettings::default()
    };
    Clip::new(48_000, 1, vec![0.0; 48_000])
        .and_then(|clip| settings.apply("sounds/step.wav", &clip))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0034() -> AtlasError {
    let text = "//! atlas settings 1
{ audio: { preload: \"sounds/steps.atl\" } }
";
    atlas_project::preload_sounds_of("settings.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0037() -> AtlasError {
    let text = "//! atlas settings 1
{ pack: { include: [\"../voices/*.wav\"] } }
";
    atlas_project::pack_include_of("settings.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn import_0017() -> AtlasError {
    use atlas_import::{ImportSettings, Importer, SoundImporter};
    SoundImporter::default()
        .import(b"RIFF\x04\0\0\0WAVE", &ImportSettings::default())
        .err()
        .unwrap_or_else(unexpected)
}
