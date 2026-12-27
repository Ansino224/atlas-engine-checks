//! The sample rows of the `AUDIO` domain: the code, a one-line title and the program that
//! provokes it. One file per error domain, rows in code order, so packages adding codes of
//! different domains add rows in different files. The `sample!` macro is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the rows name every program of the domain and a list of names would hide them"
    )
)]
use super::*;

pub(super) const ROWS: &[Sample] = &[
    sample!(
        "ATL-AUDIO-0001",
        "A WAV file cut after its header",
        audio_0001
    ),
    sample!("ATL-AUDIO-0002", "A 12-bit WAV file", audio_0002),
    sample!("ATL-AUDIO-0003", "A pan beyond the right side", audio_0003),
    sample!(
        "ATL-AUDIO-0004",
        "Changing a voice after stopping it",
        audio_0004
    ),
    sample!("ATL-AUDIO-0005", "A bus that does not exist", audio_0005),
    sample!(
        "ATL-AUDIO-0009",
        "A QOA file cut after its header",
        audio_0009
    ),
    sample!(
        "ATL-AUDIO-0010",
        "An Ogg page whose checksum does not match",
        audio_0010
    ),
    sample!(
        "ATL-AUDIO-0011",
        "A Vorbis stream with block sizes below the minimum",
        audio_0011
    ),
    sample!("ATL-AUDIO-0012", "A FLAC file", audio_0012),
    sample!(
        "ATL-AUDIO-0013",
        "A sound asset whose volume range is the wrong way round",
        audio_0013
    ),
    sample!(
        "ATL-AUDIO-0014",
        "A trim that ends after the sound",
        audio_0014
    ),
];
