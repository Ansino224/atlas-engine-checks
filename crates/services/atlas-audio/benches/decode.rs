//! Decode speed of the own decoders (AU-P3): a whole file per iteration, from bytes in memory.
//! Samples per second = the file's samples (frames times channels) divided by the time.
//! Run: `cargo bench -p atlas-audio --bench decode`.

use atlas_audio::{decode, encode_qoa};

fn main() {
    divan::main();
}

/// Ogg Vorbis, 44100 Hz stereo, 22050 frames (44100 samples), libvorbis q4.
const CHORD_OGG: &[u8] = include_bytes!("../tests/data/chord_stereo.ogg");
/// QOA, 44100 Hz stereo, 6003 frames (12006 samples), the own encoder.
const TONE_QOA: &[u8] = include_bytes!("../tests/fixtures/formats/qoa/v1/tone_stereo.qoa");
/// IMA ADPCM WAV, 22050 Hz stereo, `FFmpeg`'s encoder.
const CHORD_ADPCM: &[u8] = include_bytes!("../tests/data/chord_ima_adpcm_stereo.wav");

#[divan::bench]
fn vorbis_stereo_44100_22050_frames() -> usize {
    decode("chord.ogg", divan::black_box(CHORD_OGG)).map_or(0, |c| c.samples().len())
}

#[divan::bench]
fn qoa_stereo_44100_6003_frames() -> usize {
    decode("tone.qoa", divan::black_box(TONE_QOA)).map_or(0, |c| c.samples().len())
}

#[divan::bench]
fn adpcm_stereo_22050() -> usize {
    decode("chord.wav", divan::black_box(CHORD_ADPCM)).map_or(0, |c| c.samples().len())
}

#[divan::bench]
fn qoa_encode_stereo_44100_6003_frames(bencher: divan::Bencher<'_, '_>) {
    let clip = decode("tone.qoa", TONE_QOA).ok();
    bencher.bench(|| {
        clip.as_ref()
            .and_then(|c| encode_qoa(divan::black_box(c)).ok())
            .map_or(0, |b| b.len())
    });
}
