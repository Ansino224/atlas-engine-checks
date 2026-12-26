//! The Neutral and `AgX` curves against known answers.
//!
//! Sources. Neutral: the Khronos definition (`linked-source`,
//! <https://github.com/KhronosGroup/ToneMapping/blob/main/PBR_Neutral/README.md>); it publishes
//! no table of samples, but states that `out = in - 0.04` exactly for base colours in `0.08..0.8`.
//! `AgX`: Benjamin Wrensch's minimal `AgX` (polynomial fit of Troy Sobotka's `AgX`; constants as
//! reproduced in common engines, `unverified` against the original post, which no longer shows
//! its code); no table of samples is published either. The other values below were computed
//! from those definitions with an independent Python script (double precision), not with this
//! code.

#![expect(
    clippy::float_cmp,
    reason = "a curve and its dispatch through tone_map must give the same bits"
)]

use crate::tonemap::{agx, agx_lifted, agx_punchy, neutral, tone_map, Exposure, ToneMap};

fn close(actual: [f32; 3], expected: [f32; 3], tolerance: f32) {
    for (a, e) in actual.iter().zip(expected) {
        assert!(
            (a - e).abs() <= tolerance,
            "{actual:?} against {expected:?}"
        );
    }
}

#[test]
fn neutral_curve_matches_reference_values() {
    // The published property: the base-colour range keeps its value minus 0.04.
    for v in [0.08, 0.2, 0.5, 0.75] {
        close(neutral([v; 3]), [v - 0.04; 3], 1.0e-6);
    }
    close(neutral([0.5, 0.3, 0.1]), [0.46, 0.26, 0.06], 1.0e-6);
    // Known answers from the definition.
    close(neutral([0.0; 3]), [0.0; 3], 1.0e-7);
    close(neutral([0.05; 3]), [0.015_625; 3], 1.0e-6);
    close(neutral([0.18; 3]), [0.14; 3], 1.0e-6);
    close(neutral([1.0; 3]), [0.869_090_9; 3], 1.0e-5);
    close(neutral([4.0; 3]), [0.983_255_8; 3], 1.0e-5);
    close(
        neutral([1.0, 0.5, 0.25]),
        [0.869_090_9, 0.422_528_9, 0.199_247_9],
        1.0e-5,
    );
    close(
        neutral([16.0, 1.0, 0.0]),
        [0.996_279_1, 0.708_940_2, 0.689_784_3],
        1.0e-5,
    );
    assert_eq!(tone_map([0.5; 3], ToneMap::Neutral), neutral([0.5; 3]));
}

#[test]
fn agx_curve_matches_reference_values() {
    close(agx([0.0; 3]), [0.0; 3], 1.0e-6);
    close(
        agx([0.05; 3]),
        [0.061_362_2, 0.061_375_8, 0.061_376_7],
        2.0e-5,
    );
    close(
        agx([0.18; 3]),
        [0.214_467_4, 0.214_532_7, 0.214_536_7],
        2.0e-5,
    );
    close(
        agx([0.5; 3]),
        [0.425_022_5, 0.425_174_6, 0.425_184_1],
        2.0e-5,
    );
    close(agx([1.0; 3]), [0.589_977, 0.590_207_2, 0.590_221_5], 2.0e-5);
    close(
        agx([4.0; 3]),
        [0.860_622_4, 0.861_002_9, 0.861_026_6],
        2.0e-5,
    );
    close(
        agx([1.0, 0.5, 0.25]),
        [0.610_114_2, 0.431_148_6, 0.291_675_9],
        2.0e-5,
    );
    // Very bright saturated red goes towards white, clamped to the display range.
    close(
        agx([16.0, 1.0, 0.0]),
        [1.0, 0.694_936_6, 0.488_978_6],
        2.0e-5,
    );
    assert_eq!(tone_map([0.5; 3], ToneMap::Agx), agx([0.5; 3]));
}

/// The look's power and saturation are those of the published *Punchy* look (`linked-source`
/// through `FlaxEngine` pull request 19 and the Hideout Studio documentation, which list power 1.35
/// and saturation 1.4; `unverified` against the original post). The values were computed with the
/// independent script.
#[test]
fn agx_punchy_matches_reference_values() {
    close(agx_punchy([0.0; 3]), [0.0; 3], 1.0e-6);
    close(
        agx_punchy([0.18; 3]),
        [0.125_149, 0.125_167_8, 0.125_169],
        2.0e-5,
    );
    close(
        agx_punchy([1.0; 3]),
        [0.490_569_8, 0.490_723_3, 0.490_732_9],
        2.0e-5,
    );
    close(
        agx_punchy([1.0, 0.5, 0.25]),
        [0.592_774, 0.314_860_8, 0.142_541_2],
        2.0e-5,
    );
    close(
        agx_punchy([16.0, 1.0, 0.0]),
        [1.0, 0.591_342_9, 0.289_557],
        3.0e-5,
    );
    assert_eq!(
        tone_map([0.5, 0.2, 0.1], ToneMap::AgxPunchy),
        agx_punchy([0.5, 0.2, 0.1])
    );
}

#[test]
fn both_curves_grow_with_brightness_and_stay_in_the_display_range() {
    let mut last = [-1.0_f32; 2];
    for i in 0..200 {
        let v = i as f32 * 0.1;
        for (slot, out) in [neutral([v; 3]), agx([v; 3])].iter().enumerate() {
            assert!((0.0..=1.0).contains(&out[0]), "{v}: {out:?}");
            assert!(out[0] >= last[slot], "{v}: {out:?} after {}", last[slot]);
            last[slot] = out[0];
        }
    }
}

#[test]
fn the_lift_of_the_white_grows_with_brightness_and_keeps_the_dark_and_the_hue() {
    for lift in [0.3, 0.6, 1.0] {
        let mut last = -1.0;
        for i in 0..400 {
            let v = [i as f32 * 0.05; 3];
            let (out, plain) = (agx_lifted(v, lift)[0], agx_punchy(v)[0]);
            assert!(
                out >= last && out <= 1.0,
                "{v:?} at {lift}: {out} after {last}"
            );
            assert!(out >= plain - 1.0e-6, "{v:?}: {out} under {plain}");
            last = out;
        }
        // Up to a mid grey nothing moves, and a saturated colour keeps its ratios.
        assert_eq!(agx_lifted([0.18; 3], lift), agx_punchy([0.18; 3]));
    }
    assert_eq!(
        agx_lifted([1.0, 0.4, 0.2], 0.0),
        agx_punchy([1.0, 0.4, 0.2])
    );
    let (a, b) = (
        agx_lifted([1.2, 0.8, 0.8], 0.6),
        agx_punchy([1.2, 0.8, 0.8]),
    );
    assert!(
        a[0] > b[0] + 0.03 && (a[1] / a[0] - b[1] / b[0]).abs() < 0.01,
        "{a:?} {b:?}"
    );
}

#[test]
fn exposure_presets_are_stops_from_sunlight() {
    assert_eq!(Exposure::Sunlight.compensation(), 0.0);
    assert_eq!(Exposure::Overcast.compensation(), 3.0);
    assert_eq!(Exposure::Indoor.compensation(), 8.0);
    assert!((Exposure::Blender.compensation() - 5.3).abs() < 1.0e-5);
    assert_eq!(Exposure::default(), Exposure::Sunlight);
}
