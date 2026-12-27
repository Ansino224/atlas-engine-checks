#![expect(
    clippy::float_cmp,
    reason = "kept values, exact ends and slopes are compared bit for bit"
)]

use std::f64::consts::PI;

use proptest::prelude::*;

use super::{Curve, CurveError, Ease, EaseDirection, EaseStyle, Interp, Key, TangentMode, MAX};

const STYLES: [EaseStyle; 12] = [
    EaseStyle::Linear,
    EaseStyle::Constant,
    EaseStyle::Sine,
    EaseStyle::Quad,
    EaseStyle::Cubic,
    EaseStyle::Quart,
    EaseStyle::Quint,
    EaseStyle::Expo,
    EaseStyle::Circ,
    EaseStyle::Back,
    EaseStyle::Elastic,
    EaseStyle::Bounce,
];
const DIRECTIONS: [EaseDirection; 3] =
    [EaseDirection::In, EaseDirection::Out, EaseDirection::InOut];

fn eases() -> impl Iterator<Item = Ease> {
    STYLES
        .into_iter()
        .flat_map(|style| DIRECTIONS.map(|direction| Ease { style, direction }))
}

/// A key with an interpolation and a tangent mode; its slopes are zero.
fn key(time: f64, value: f64, interp: Interp, tangent: TangentMode) -> Key {
    Key {
        interp,
        tangent,
        ..Key::new(time, value)
    }
}

fn hermite(time: f64, value: f64, tangent: TangentMode) -> Key {
    key(time, value, Interp::Hermite, tangent)
}

fn linear(time: f64, value: f64) -> Key {
    key(time, value, Interp::Linear, TangentMode::Auto)
}

fn curve(keys: Vec<Key>) -> Curve {
    Curve::new(keys).unwrap()
}

fn slopes(curve: &Curve) -> Vec<[f64; 2]> {
    let pair = |k: &Key| [k.slope_in, k.slope_out];
    curve.keys().iter().map(pair).collect()
}

// The references: the closed forms of each preset, in and out written apart, with the system's
// `sin`, `cos` and `powf`. The code under test has one `in` form and turns it around.

fn reference_in(style: EaseStyle, u: f64) -> f64 {
    match style {
        EaseStyle::Linear => u,
        EaseStyle::Constant => 0.0,
        EaseStyle::Sine => 1.0 - (u * PI / 2.0).cos(),
        EaseStyle::Quad => u.powf(2.0),
        EaseStyle::Cubic => u.powf(3.0),
        EaseStyle::Quart => u.powf(4.0),
        EaseStyle::Quint => u.powf(5.0),
        EaseStyle::Expo => (2_f64.powf(10.0 * u) - 1.0) / 1023.0,
        EaseStyle::Circ => 1.0 - (1.0 - u * u).sqrt(),
        EaseStyle::Back => 2.701_58 * u.powf(3.0) - 1.701_58 * u.powf(2.0),
        EaseStyle::Elastic => {
            let turn = (10.0 * u - 10.75) * 2.0 * PI / 3.0;
            -(2_f64.powf(10.0 * u) - 1.0) / 1023.0 * turn.sin()
        }
        EaseStyle::Bounce => 1.0 - reference_out(style, 1.0 - u),
    }
}

fn reference_out(style: EaseStyle, u: f64) -> f64 {
    let rest = 1.0 - u;
    match style {
        EaseStyle::Linear => u,
        EaseStyle::Constant => 1.0,
        EaseStyle::Sine => (u * PI / 2.0).sin(),
        EaseStyle::Quad => u * (2.0 - u),
        EaseStyle::Cubic => 1.0 - rest.powf(3.0),
        EaseStyle::Quart => 1.0 - rest.powf(4.0),
        EaseStyle::Quint => 1.0 - rest.powf(5.0),
        EaseStyle::Expo => 1024.0 / 1023.0 * (1.0 - 2_f64.powf(-10.0 * u)),
        EaseStyle::Circ => (u * (2.0 - u)).sqrt(),
        EaseStyle::Back => 1.0 - 2.701_58 * rest.powf(3.0) + 1.701_58 * rest.powf(2.0),
        EaseStyle::Elastic => {
            let turn = (10.0 * u + 0.75) * 2.0 * PI / 3.0;
            1.0 - (2_f64.powf(10.0 - 10.0 * u) - 1.0) / 1023.0 * turn.sin()
        }
        EaseStyle::Bounce => {
            let t = 2.75 * u;
            if t < 1.0 {
                t * t
            } else if t < 2.0 {
                (t - 1.5).powf(2.0) + 0.75
            } else if t < 2.5 {
                (t - 2.25).powf(2.0) + 0.937_5
            } else {
                (t - 2.625).powf(2.0) + 0.984_375
            }
        }
    }
}

fn reference(ease: Ease, u: f64) -> f64 {
    match ease.direction {
        EaseDirection::In => reference_in(ease.style, u),
        EaseDirection::Out => reference_out(ease.style, u),
        EaseDirection::InOut if u < 0.5 => reference_in(ease.style, 2.0 * u) / 2.0,
        EaseDirection::InOut => 0.5 + reference_out(ease.style, 2.0 * u - 1.0) / 2.0,
    }
}

/// The Hermite form of a segment, with its slopes, in the usual basis.
fn reference_hermite(from: (f64, f64, f64), to: (f64, f64, f64), time: f64) -> f64 {
    let h = to.0 - from.0;
    let u = (time - from.0) / h;
    let (u2, u3) = (u * u, u * u * u);
    from.1 * (2.0 * u3 - 3.0 * u2 + 1.0)
        + h * from.2 * (u3 - 2.0 * u2 + u)
        + to.1 * (3.0 * u2 - 2.0 * u3)
        + h * to.2 * (u3 - u2)
}

#[test]
fn ease_presets_match_reference_curves() {
    let near_the_ends = [1e-300, 1e-16, 1e-9, 1e-5, 1.0 - 1e-9, 1.0 - f64::EPSILON];
    for ease in eases() {
        let inside = (1..1000).map(|i| f64::from(i) / 1000.0);
        for u in inside.chain(near_the_ends) {
            let (got, want) = (ease.eval(u), reference(ease, u));
            assert!(
                (got - want).abs() <= 1e-12,
                "{ease:?} at {u}: {got} against {want}"
            );
        }
    }
}

#[test]
fn ease_ends_are_exact_zero_and_one() {
    for ease in eases() {
        for before in [0.0, -0.0, -1.0, f64::NEG_INFINITY, f64::NAN] {
            assert_eq!(ease.eval(before).to_bits(), 0, "{ease:?} at {before}");
        }
        for after in [1.0, 1.5, f64::INFINITY] {
            assert_eq!(ease.eval(after), 1.0, "{ease:?} at {after}");
        }
        // Every preset but the jump arrives without a step at its ends.
        if ease.style != EaseStyle::Constant {
            assert!(ease.eval(1e-12).abs() < 1e-5, "{ease:?} starts with a step");
            assert!((ease.eval(1.0 - 1e-12) - 1.0).abs() < 1e-5, "{ease:?} ends");
        }
    }
}

#[test]
fn an_eased_segment_runs_from_its_key_to_the_next() {
    for ease in eases() {
        let c = curve(vec![
            key(2.0, 0.1, Interp::Ease(ease), TangentMode::Auto),
            Key::new(6.0, 0.3),
        ]);
        assert_eq!(c.eval(2.0), 0.1);
        assert_eq!(c.eval(6.0), 0.3);
        let want = 0.1 + 0.2 * reference(ease, 0.25);
        assert!((c.eval(3.0) - want).abs() < 1e-12, "{ease:?}");
    }
    // A jump lands on the next value itself, not on a rounded one.
    let jump = Interp::Ease(Ease {
        style: EaseStyle::Constant,
        direction: EaseDirection::Out,
    });
    let c = curve(vec![
        key(0.0, 0.1, jump, TangentMode::Auto),
        Key::new(1.0, 0.3),
    ]);
    assert_eq!(c.eval(0.5), 0.3);
}

#[test]
fn constant_holds_and_linear_is_the_straight_line() {
    let c = curve(vec![
        key(0.0, 1.0, Interp::Constant, TangentMode::Auto),
        linear(1.0, 3.0),
        linear(3.0, -1.0),
    ]);
    for (time, want) in [
        (0.0, 1.0),
        (0.999, 1.0),
        (1.0, 3.0),
        (1.5, 2.0),
        (2.0, 1.0),
        (2.5, 0.0),
        (3.0, -1.0),
    ] {
        assert_eq!(c.eval(time), want, "at {time}");
    }
}

#[test]
fn outside_its_keys_a_curve_holds_the_end_values() {
    let c = curve(vec![linear(-1.0, 4.0), linear(1.0, 8.0)]);
    for before in [-1.0, -2.0, f64::NEG_INFINITY, f64::NAN] {
        assert_eq!(c.eval(before), 4.0, "at {before}");
    }
    for after in [1.0, 2.0, f64::INFINITY] {
        assert_eq!(c.eval(after), 8.0, "at {after}");
    }
    let one = curve(vec![Key::new(5.0, 7.0)]);
    for time in [f64::NAN, f64::NEG_INFINITY, 4.0, 5.0, 6.0] {
        assert_eq!(one.eval(time), 7.0);
    }
    assert_eq!(slopes(&one), [[0.0, 0.0]]);
    for mode in [TangentMode::Smooth, TangentMode::Linear] {
        assert_eq!(slopes(&curve(vec![hermite(0.0, 1.0, mode)])), [[0.0, 0.0]]);
    }
}

#[test]
fn a_curve_that_makes_no_sense_is_refused_with_its_key() {
    let good = Key::new(0.0, 0.0);
    let refused = |keys: Vec<Key>, want: CurveError| {
        assert_eq!(Curve::new(keys), Err(want));
    };
    refused(vec![], CurveError::Empty);
    for time in [0.0, -0.0, -1.0] {
        let keys = vec![good, Key::new(time, 0.0)];
        refused(keys, CurveError::NotIncreasing { key: 1 });
    }
    for bad in [f64::NAN, f64::INFINITY, -f64::INFINITY, 1.1 * MAX] {
        let out = CurveError::OutOfRange { key: 1 };
        refused(vec![good, Key::new(bad, 0.0)], out);
        refused(vec![good, Key::new(1.0, bad)], out);
        for tangent in [TangentMode::Free, TangentMode::Broken] {
            let steep = Key {
                slope_out: bad,
                ..hermite(1.0, 0.0, tangent)
            };
            refused(vec![good, steep], out);
        }
        let steep = Key {
            slope_in: bad,
            ..hermite(1.0, 0.0, TangentMode::Broken)
        };
        refused(vec![good, steep], out);
        // A mode that works its slopes out does not read what was there.
        let stale = Key {
            slope_in: bad,
            slope_out: bad,
            ..Key::new(1.0, 0.0)
        };
        assert_eq!(slopes(&curve(vec![good, stale])), [[0.0; 2]; 2]);
    }
    for weights in [[-0.1, 0.5], [0.5, 1.1], [f32::NAN, 0.5], [0.5, f32::NAN]] {
        let heavy = Key {
            weights: Some(weights),
            ..Key::new(1.0, 0.0)
        };
        refused(vec![good, heavy], CurveError::BadWeight { key: 1 });
    }
    let edge = Key {
        weights: Some([0.0, 1.0]),
        ..Key::new(MAX, -MAX)
    };
    assert!(Curve::new(vec![good, edge]).is_ok());
}

#[test]
fn the_largest_and_closest_keys_still_give_finite_values() {
    let tiny = f64::from_bits(1);
    for mode in [TangentMode::Auto, TangentMode::Smooth, TangentMode::Linear] {
        let c = curve(vec![
            hermite(-MAX, MAX, mode),
            hermite(0.0, -MAX, mode),
            hermite(tiny, MAX, mode),
            hermite(MAX, -MAX, mode),
        ]);
        for time in [-MAX, -0.5 * MAX, -1.0, 0.0, tiny, 1.0, 0.3 * MAX, MAX] {
            assert!(c.eval(time).is_finite(), "{mode:?} at {time}");
        }
    }
}

#[test]
fn each_tangent_mode_gives_its_slopes() {
    // Unevenly spaced: slopes 1 and 4 either side of the middle key, 3 across it.
    let through = |mode| {
        curve(vec![
            hermite(0.0, 0.0, mode),
            hermite(1.0, 1.0, mode),
            hermite(3.0, 9.0, mode),
        ])
    };
    assert_eq!(slopes(&through(TangentMode::Flat)), [[0.0; 2]; 3]);
    assert_eq!(
        slopes(&through(TangentMode::Smooth)),
        [[1.0; 2], [3.0; 2], [4.0; 2]]
    );
    assert_eq!(
        slopes(&through(TangentMode::Linear)),
        [[1.0; 2], [1.0, 4.0], [4.0; 2]]
    );
    // Flat at the ends, where the curve holds; the middle one within three times the smaller.
    assert_eq!(
        slopes(&through(TangentMode::Auto)),
        [[0.0; 2], [3.0; 2], [0.0; 2]]
    );
}

#[test]
fn auto_is_flat_at_a_turn_and_limited_beside_a_shallow_side() {
    let middle = |values: [f64; 3]| {
        let keys = (0_i32..)
            .zip(values)
            .map(|(i, v)| Key::new(f64::from(i), v));
        slopes(&curve(keys.collect()))[1]
    };
    assert_eq!(middle([0.0, 2.0, 1.0]), [0.0; 2]);
    assert_eq!(middle([0.0, -2.0, 1.0]), [0.0; 2]);
    assert_eq!(middle([0.0, 0.0, 1.0]), [0.0; 2]);
    assert_eq!(middle([0.0, 1.0, 1.0]), [0.0; 2]);
    // Slopes 0.25 and 15.75: their mean 8 is over 3 * 0.25.
    for sign in [1.0, -1.0] {
        let [a, b] = middle([0.0, 0.25 * sign, 16.0 * sign]);
        assert_eq!(a, b);
        assert!((a - 0.75 * sign).abs() < 1e-15, "{a}");
    }
    assert_eq!(
        middle([16.0, 0.25, 0.0])[0],
        -middle([-16.0, -0.25, 0.0])[0]
    );
}

#[test]
fn free_keeps_one_slope_and_overrides_the_other_side() {
    let free = Key {
        slope_in: 9.0,
        slope_out: 2.0,
        ..hermite(1.0, 1.0, TangentMode::Free)
    };
    let c = curve(vec![Key::new(0.0, 0.0), free, Key::new(2.0, 0.0)]);
    assert_eq!(slopes(&c)[1], [2.0, 2.0]);
}

#[test]
fn broken_tangents_keep_both_sides() {
    let broken = Key {
        slope_in: -2.0,
        slope_out: 5.0,
        ..hermite(1.0, 1.0, TangentMode::Broken)
    };
    let c = curve(vec![Key::new(0.0, 0.0), broken, Key::new(3.0, 0.0)]);
    assert_eq!(slopes(&c)[1], [-2.0, 5.0]);
    for i in 0..=100 {
        let left = f64::from(i) / 100.0;
        let want = reference_hermite((0.0, 0.0, 0.0), (1.0, 1.0, -2.0), left);
        assert!((c.eval(left) - want).abs() < 1e-12, "at {left}");
        let right = 1.0 + 2.0 * left;
        let want = reference_hermite((1.0, 1.0, 5.0), (3.0, 0.0, 0.0), right);
        assert!((c.eval(right) - want).abs() < 1e-12, "at {right}");
    }
}

/// A weighted segment by its definition: the time of the Bezier curve found by halving alone.
fn reference_weighted(inner: [f64; 2], values: [f64; 4], u: f64) -> f64 {
    let bezier = |p: [f64; 4], s: f64| {
        let r = 1.0 - s;
        r * r * r * p[0] + 3.0 * r * r * s * p[1] + 3.0 * r * s * s * p[2] + s * s * s * p[3]
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..200 {
        let middle = 0.5 * (lo + hi);
        if bezier([0.0, inner[0], inner[1], 1.0], middle) < u {
            lo = middle;
        } else {
            hi = middle;
        }
    }
    bezier(values, lo)
}

#[test]
fn hermite_matches_reference() {
    let from = Key {
        slope_out: 3.0,
        ..hermite(1.0, -2.0, TangentMode::Free)
    };
    let to = Key {
        slope_out: -1.5,
        ..hermite(3.5, 4.0, TangentMode::Free)
    };
    let plain = curve(vec![from, to]);
    let weights = [[0.25, 0.75], [0.5, 0.125]];
    let weighted = curve(vec![
        Key {
            weights: Some(weights[0]),
            ..from
        },
        Key {
            weights: Some(weights[1]),
            ..to
        },
    ]);
    let one_side = curve(vec![
        from,
        Key {
            weights: Some(weights[1]),
            ..to
        },
    ]);
    for i in 0..=1000 {
        let u = f64::from(i) / 1000.0;
        let time = 1.0 + 2.5 * u;
        let want = reference_hermite((1.0, -2.0, 3.0), (3.5, 4.0, -1.5), time);
        assert!((plain.eval(time) - want).abs() < 1e-12, "at {time}");
        // Handles of 0.75 and 0.5 of the segment are 1.875 and 1.25 long in time.
        let y = [-2.0, -2.0 + 3.0 * 1.875, 4.0 + 1.5 * 1.25, 4.0];
        let want = reference_weighted([0.75, 0.5], y, u);
        assert!((weighted.eval(time) - want).abs() < 1e-9, "at {time}");
        let y = [-2.0, 0.5, 4.0 + 1.5 * 1.25, 4.0];
        let want = reference_weighted([1.0 / 3.0, 0.5], y, u);
        assert!((one_side.eval(time) - want).abs() < 1e-9, "at {time}");
    }
}

/// Hermite keys in `auto` mode, some with weights, some with repeated values.
fn auto_keys() -> impl Strategy<Value = Vec<Key>> {
    let weight = prop_oneof![Just(0.0_f32), Just(1.0_f32), 0.0_f32..1.0];
    let one = (
        1e-6..2.0_f64,
        prop_oneof![Just(0.0), Just(1.0), -1e3..1e3_f64],
        proptest::option::of([weight.clone(), weight]),
    );
    proptest::collection::vec(one, 2..12).prop_map(|parts| {
        let mut time = 0.0;
        let keys = parts.into_iter().map(|(gap, value, weights)| {
            time += gap;
            Key {
                weights,
                ..Key::new(time, value)
            }
        });
        keys.collect()
    })
}

/// Keys of every interpolation and tangent mode, near each other so that many can go.
fn any_keys() -> impl Strategy<Value = Vec<Key>> {
    let back = Interp::Ease(Ease {
        style: EaseStyle::Back,
        direction: EaseDirection::InOut,
    });
    let interp = prop_oneof![
        4 => Just(Interp::Hermite),
        2 => Just(Interp::Linear),
        1 => Just(Interp::Constant),
        1 => Just(back),
    ];
    let tangent = prop_oneof![
        Just(TangentMode::Auto),
        Just(TangentMode::Smooth),
        Just(TangentMode::Flat),
        Just(TangentMode::Linear),
        Just(TangentMode::Free),
        Just(TangentMode::Broken),
    ];
    let one = (
        0.01..1.0_f64,
        prop_oneof![Just(0.0), -0.05..0.05_f64, -1.0..1.0_f64],
        interp,
        tangent,
        [-0.5..0.5_f64, -0.5..0.5_f64],
        prop_oneof![9 => Just(None::<[f32; 2]>), 1 => Just(Some([0.5_f32, 0.25]))],
    );
    proptest::collection::vec(one, 1..40).prop_map(|parts| {
        let mut time = 0.0;
        let keys = parts.into_iter().map(
            |(gap, value, interp, tangent, [slope_in, slope_out], weights)| {
                time += gap;
                Key {
                    time,
                    value,
                    interp,
                    tangent,
                    slope_in,
                    slope_out,
                    weights,
                }
            },
        );
        keys.collect()
    })
}

proptest! {
    #[test]
    fn auto_tangent_never_overshoots(keys in auto_keys()) {
        let c = curve(keys);
        for pair in c.keys().windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (lo, hi) = (a.value.min(b.value), a.value.max(b.value));
            for i in 0..=64 {
                let time = a.time + (b.time - a.time) * f64::from(i) / 64.0;
                let value = c.eval(time.clamp(a.time, b.time));
                prop_assert!(lo <= value && value <= hi, "{value} outside {lo} to {hi}");
            }
        }
    }

    #[test]
    fn reduce_keys_stays_within_error(
        keys in any_keys(),
        max_error in prop_oneof![Just(0.0), 1e-4..0.3_f64],
    ) {
        let whole = curve(keys);
        let less = whole.reduce(max_error).unwrap();
        let (first, last) = (whole.keys()[0], whole.keys()[whole.keys().len() - 1]);
        prop_assert!(less.keys().len() <= whole.keys().len());
        for i in 0..=2000 {
            let time = first.time + (last.time - first.time) * f64::from(i) / 2000.0;
            let off = (whole.eval(time) - less.eval(time)).abs();
            prop_assert!(off <= max_error + 1e-12, "{off} at {time}");
        }
        for k in less.keys() {
            prop_assert_eq!(whole.eval(k.time), k.value);
        }
    }

    #[test]
    fn a_curve_made_again_from_its_keys_is_the_same(keys in any_keys()) {
        let once = curve(keys);
        prop_assert_eq!(&curve(once.keys().to_vec()), &once);
    }
}

#[test]
fn reduce_drops_what_a_line_a_hold_and_a_smooth_curve_do_not_need() {
    let line = curve(
        (0..33)
            .map(|i| linear(f64::from(i) / 8.0, f64::from(i) * 0.25))
            .collect(),
    );
    let ends = |c: &Curve| c.keys().iter().map(|k| k.time).collect::<Vec<_>>();
    assert_eq!(ends(&line.reduce(1e-12).unwrap()), [0.0, 4.0]);

    let bend = curve(vec![linear(0.0, 0.0), linear(1.0, 1.0), linear(2.0, 0.0)]);
    assert_eq!(bend.reduce(0.999).unwrap(), bend);
    assert_eq!(ends(&bend.reduce(1.0).unwrap()), [0.0, 2.0]);

    let wave = |i: i32| Key::new(f64::from(i) / 60.0, crate::det::sin(f64::from(i) / 60.0));
    let wave = curve((0..601).map(wave).collect());
    assert_eq!(wave.reduce(1e-3).unwrap().keys().len(), 13);
    assert_eq!(wave.reduce(1e-4).unwrap().keys().len(), 23);
}

#[test]
fn reduce_measures_the_error_inside_a_segment_not_only_at_its_keys() {
    // Two Hermite arcs with equal ends: without the middle key the values at the three keys
    // still agree and the bulge between them does not.
    let slope = |time, slope| Key {
        slope_out: slope,
        ..hermite(time, 0.0, TangentMode::Free)
    };
    let c = curve(vec![slope(0.0, 0.0), slope(1.0, 1.0), slope(2.0, 0.0)]);
    // The bulge is u (1 - u)^2 at its highest, 4 / 27.
    assert_eq!(c.reduce(0.148).unwrap(), c);
    assert_eq!(c.reduce(0.149).unwrap().keys().len(), 2);
}

#[test]
fn reduce_keeps_the_slopes_of_the_keys_it_leaves() {
    let hold = |i: i32| Key::new(f64::from(i), 0.0);
    let mut keys: Vec<Key> = (0..4).map(hold).collect();
    keys.extend([linear(4.0, 1.0), Key::new(5.0, 2.0), Key::new(6.0, 5.0)]);
    keys[1].tangent = TangentMode::Smooth;
    keys[3].tangent = TangentMode::Linear;
    let whole = curve(keys);
    let less = whole.reduce(1e-9).unwrap();
    let kept: Vec<f64> = less.keys().iter().map(|k| k.time).collect();
    assert_eq!(kept, [0.0, 3.0, 4.0, 5.0, 6.0]);
    let modes: Vec<TangentMode> = less.keys().iter().map(|k| k.tangent).collect();
    assert_eq!(
        modes,
        [
            TangentMode::Free,
            TangentMode::Broken,
            TangentMode::Auto,
            TangentMode::Auto,
            TangentMode::Auto
        ]
    );
    assert_eq!(slopes(&less)[1..], slopes(&whole)[3..]);
}

#[test]
fn reduce_leaves_eased_and_weighted_segments_and_drops_eased_holds() {
    let ease = Interp::Ease(Ease {
        style: EaseStyle::Quad,
        direction: EaseDirection::In,
    });
    let eased = |time, value| key(time, value, ease, TangentMode::Auto);
    let ramp = curve(vec![eased(0.0, 0.0), eased(1.0, 1e-9), eased(2.0, 2e-9)]);
    assert_eq!(ramp.reduce(1.0).unwrap(), ramp);
    let hold = curve(vec![eased(0.0, 5.0), eased(1.0, 5.0), eased(2.0, 5.0)]);
    assert_eq!(hold.reduce(0.0).unwrap().keys().len(), 2);
    let heavy = |time| Key {
        weights: Some([0.5, 0.5]),
        ..Key::new(time, 0.0)
    };
    let weighted = curve(vec![heavy(0.0), heavy(1.0), heavy(2.0)]);
    assert_eq!(weighted.reduce(1.0).unwrap(), weighted);
}

#[test]
fn reduce_refuses_an_error_that_is_not_a_size() {
    let c = curve(vec![Key::new(0.0, 0.0)]);
    for bad in [f64::NAN, -1e-9, f64::INFINITY] {
        assert_eq!(c.reduce(bad), Err(CurveError::BadTolerance));
    }
    assert_eq!(c.reduce(0.0), Ok(c.clone()));
}

#[test]
fn a_long_hold_is_reduced_in_steps_that_double() {
    // One step at a time would compare 2 * 10^10 segments here and never come back.
    let hold = curve((0..200_000).map(|i| Key::new(f64::from(i), 2.0)).collect());
    assert_eq!(hold.reduce(0.0).unwrap().keys().len(), 2);
}

#[test]
fn a_key_is_at_most_48_bytes() {
    assert!(std::mem::size_of::<Key>() <= 48);
}

fn mix(h: u64, bits: u64) -> u64 {
    (h ^ bits)
        .wrapping_mul(0x0000_0100_0000_01b3)
        .rotate_left(23)
}

/// A curve with every interpolation, tangent mode and kind of weight.
fn mixed_curve() -> Curve {
    let eased = |style, direction| Interp::Ease(Ease { style, direction });
    let weighted = |weights, key| Key {
        weights: Some(weights),
        ..key
    };
    let elastic = eased(EaseStyle::Elastic, EaseDirection::InOut);
    let circ = eased(EaseStyle::Circ, EaseDirection::Out);
    curve(vec![
        Key::new(0.0, 1.0),
        weighted([0.2, 0.7], Key::new(1.0, 3.0)),
        hermite(1.5, 3.5, TangentMode::Smooth),
        weighted([0.9, 0.0], hermite(2.5, -1.0, TangentMode::Linear)),
        Key {
            slope_out: 1.5,
            ..hermite(3.0, -2.0, TangentMode::Free)
        },
        Key {
            slope_in: -2.0,
            slope_out: 4.0,
            ..hermite(4.0, 0.25, TangentMode::Broken)
        },
        key(4.75, 0.3, Interp::Linear, TangentMode::Flat),
        key(5.5, 2.0, Interp::Constant, TangentMode::Auto),
        key(6.0, -4.0, elastic, TangentMode::Auto),
        key(7.0, 1.0 / 3.0, circ, TangentMode::Auto),
        Key::new(8.0, -0.7),
    ])
}

/// The bits of every preset and of a curve with every kind of segment. The number comes from
/// a second implementation (a line-by-line port of `curve.rs` and of the kernels of `det.rs` to
/// Python doubles, 2026-12-24), so it is the same in both precisions and on every machine.
#[test]
fn curve_eval_uses_only_det_math() {
    let mut h = 0;
    for ease in eases() {
        for i in 0..=256 {
            h = mix(h, ease.eval(f64::from(i) / 256.0).to_bits());
        }
    }
    let c = mixed_curve();
    for i in 0..=2000 {
        h = mix(h, c.eval(f64::from(i) * 0.005 - 1.0).to_bits());
    }
    assert_eq!(h, 0x58ce_6ce7_765c_5c73, "{h:#018x}");

    // The golden number cannot tell `det` from a system library that rounds alike.
    let source = include_str!("curve.rs");
    for call in ["sin", "cos", "exp", "exp2", "powf", "powi", "mul_add"] {
        assert!(!source.contains(&format!(".{call}(")), "calls {call}");
        assert!(!source.contains(&format!("f64::{call}(")), "calls {call}");
    }
}
