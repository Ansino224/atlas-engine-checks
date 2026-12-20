//! Old files keep loading (docs/design/foundations/format-upgrades.md): every QOA fixture under
//! `tests/fixtures/formats/qoa/v1/` decodes, with its layout and length checked.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

fn fixture(format: &str, version: u32, file: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(format)
        .join(format!("v{version}"))
        .join(file);
    std::fs::read(&path).unwrap()
}

#[test]
fn old_qoa_fixtures_load() {
    let tone =
        atlas_audio::decode("tone_stereo.qoa", &fixture("qoa", 1, "tone_stereo.qoa")).unwrap();
    assert_eq!(
        (tone.rate(), tone.channels(), tone.frames()),
        (44_100, 2, 6003)
    );
    let burst =
        atlas_audio::decode("burst_mono.qoa", &fixture("qoa", 1, "burst_mono.qoa")).unwrap();
    assert_eq!(
        (burst.rate(), burst.channels(), burst.frames()),
        (22_050, 1, 6000)
    );
    // The burst is full scale: the 16-bit clamp held.
    let peak = burst.samples().iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(peak > 0.9, "peak {peak}");
}
