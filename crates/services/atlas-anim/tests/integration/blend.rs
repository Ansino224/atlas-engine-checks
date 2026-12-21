//! Blending poses with weights normalised per bone, bone masks and additive layers.

#![expect(
    clippy::unwrap_used,
    clippy::float_cmp,
    clippy::many_single_char_names,
    reason = "a test unwraps its own data, compares exact values and names poses and \
              quaternion parts by one letter"
)]

use atlas_anim::{
    add_delta, blend, delta_pose, BoneDesc, BoneMask, BoneTransform, Layer, Pose, Skeleton,
    IDENTITY_MATRIX,
};
use proptest::prelude::*;

/// Bones: root (0), spine (1, under root), arm (2, under spine), hand (3, under arm), leg (4,
/// under root), each with its own rest transform.
fn body() -> Skeleton {
    let parents = [None, Some(0), Some(1), Some(2), Some(0)];
    let names = ["root", "spine", "arm", "hand", "leg"];
    let descs: Vec<BoneDesc> = (0..5)
        .map(|i| {
            let f = i as f32;
            let (x, w) = (0.1 * f, 1.0 - 0.01 * f * f);
            let length = (x * x + w * w).sqrt();
            BoneDesc {
                name: names[i].to_owned(),
                parent: parents[i],
                rest: BoneTransform {
                    translation: [7.0 + f, 8.0, -9.0],
                    rotation: [x / length, 0.0, 0.0, w / length],
                    scale: [1.0 + 0.5 * f, 2.0, 0.75],
                },
                inverse_bind: IDENTITY_MATRIX,
            }
        })
        .collect();
    Skeleton::new(&descs).unwrap()
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, low: f32, high: f32) -> f32 {
        let unit = (self.next() >> 40) as f32 / (1_u64 << 24) as f32;
        low + (high - low) * unit
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn rotation(&mut self) -> [f32; 4] {
        loop {
            let q = [
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
            ];
            let length = q.iter().map(|v| v * v).sum::<f32>().sqrt();
            if length > 0.1 {
                return q.map(|v| v / length);
            }
        }
    }

    fn pose(&mut self, bones: usize) -> Pose {
        let mut pose = Pose::new(bones);
        for b in 0..bones {
            let transform = BoneTransform {
                translation: [
                    self.range(-2.0, 2.0),
                    self.range(-2.0, 2.0),
                    self.range(-2.0, 2.0),
                ],
                rotation: self.rotation(),
                scale: [
                    self.range(0.5, 2.0),
                    self.range(0.5, 2.0),
                    self.range(0.5, 2.0),
                ],
            };
            assert!(pose.set_bone(b, transform));
        }
        pose
    }

    /// A weight that is zero, one or between, a third of the time each.
    fn weight(&mut self, high: f32) -> f32 {
        match self.below(3) {
            0 => 0.0,
            1 => 1.0,
            _ => self.range(0.0, high),
        }
    }

    fn mask(&mut self, bones: usize) -> Option<BoneMask> {
        if self.below(4) == 0 {
            return None;
        }
        let weights = (0..bones).map(|_| self.weight(1.0)).collect();
        Some(BoneMask::from_weights(weights).unwrap())
    }
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

fn bone_bits(pose: &Pose, bone: usize) -> Vec<u32> {
    let t = pose.bone(bone).unwrap();
    t.translation
        .iter()
        .chain(&t.rotation)
        .chain(&t.scale)
        .map(|v| v.to_bits())
        .collect()
}

fn bits(pose: &Pose) -> Vec<Vec<u32>> {
    (0..pose.len()).map(|b| bone_bits(pose, b)).collect()
}

fn layer<'a>(pose: &'a Pose, weight: f32, mask: Option<&'a BoneMask>) -> Layer<'a> {
    Layer { pose, weight, mask }
}

/// Whether `got` is `want` or its negation (the same rotation), within `tolerance`.
fn same_rotation(got: [f32; 4], want: [f32; 4], tolerance: f32) -> bool {
    let near = |sign: f32| (0..4).all(|i| (got[i] - sign * want[i]).abs() < tolerance);
    near(1.0) || near(-1.0)
}

fn norm(q: [f32; 4]) -> f32 {
    q.iter().map(|v| v * v).sum::<f32>().sqrt()
}

#[test]
fn blend_at_zero_and_one_equals_the_inputs_bitwise() {
    let skeleton = body();
    let mut out = Pose::new(5);
    for seed in 0..20 {
        let mut rng = Rng(seed);
        let (a, b) = (rng.pose(5), rng.pose(5));
        blend(
            &skeleton,
            &[layer(&a, 1.0, None), layer(&b, 0.0, None)],
            &mut out,
        )
        .unwrap();
        assert_eq!(bits(&out), bits(&a), "seed {seed}");
        blend(
            &skeleton,
            &[layer(&a, 0.0, None), layer(&b, 1.0, None)],
            &mut out,
        )
        .unwrap();
        assert_eq!(bits(&out), bits(&b), "seed {seed}");
        blend(
            &skeleton,
            &[layer(&a, 0.0, None), layer(&b, 2.5, None)],
            &mut out,
        )
        .unwrap();
        assert_eq!(bits(&out), bits(&b), "seed {seed}");
        // A layer at weight zero takes no part, whatever its pose holds.
        let mut poisoned = Pose::new(5);
        poisoned.set_bone(
            2,
            BoneTransform {
                translation: [f32::NAN; 3],
                rotation: [f32::INFINITY; 4],
                scale: [f32::NAN; 3],
            },
        );
        let mut mixed = Pose::new(5);
        blend(
            &skeleton,
            &[layer(&a, 0.3, None), layer(&b, 0.7, None)],
            &mut mixed,
        )
        .unwrap();
        blend(
            &skeleton,
            &[
                layer(&a, 0.3, None),
                layer(&poisoned, 0.0, None),
                layer(&b, 0.7, None),
            ],
            &mut out,
        )
        .unwrap();
        assert_eq!(bits(&out), bits(&mixed), "seed {seed}");
        // An additive layer at weight zero leaves every bit, negative zeros included.
        let mut base = a.clone();
        base.set_bone(
            0,
            BoneTransform {
                translation: [-0.0; 3],
                ..a.bone(0).unwrap()
            },
        );
        let mut added = base.clone();
        add_delta(&mut added, &poisoned, 0.0, None).unwrap();
        add_delta(&mut added, &b, 0.0, None).unwrap();
        assert_eq!(bits(&added), bits(&base), "seed {seed}");
    }
}

#[test]
fn blend_of_no_weight_is_the_rest_pose() {
    let skeleton = body();
    let mut rng = Rng(3);
    let a = rng.pose(5);
    let mut out = rng.pose(5);
    blend(&skeleton, &[layer(&a, 0.0, None)], &mut out).unwrap();
    assert_eq!(bits(&out), bits(skeleton.rest_pose()));
    blend(&skeleton, &[], &mut out).unwrap();
    assert_eq!(bits(&out), bits(skeleton.rest_pose()));
}

#[test]
fn blend_mixes_each_channel_by_the_weights() {
    let skeleton = body();
    let mut a = Pose::new(5);
    let mut b = Pose::new(5);
    let half = 0.5_f32.sqrt();
    for bone in 0..5 {
        a.set_bone(
            bone,
            BoneTransform {
                translation: [1.0, 2.0, 3.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 2.0],
            },
        );
        b.set_bone(
            bone,
            BoneTransform {
                translation: [5.0, -2.0, 3.0],
                rotation: [half, 0.0, 0.0, half],
                scale: [3.0, 1.0, 4.0],
            },
        );
    }
    let mut out = Pose::new(5);
    blend(
        &skeleton,
        &[layer(&a, 3.0, None), layer(&b, 1.0, None)],
        &mut out,
    )
    .unwrap();
    for bone in 0..5 {
        let t = out.bone(bone).unwrap();
        assert_eq!(t.translation, [2.0, 1.0, 3.0]);
        assert_eq!(t.scale, [1.5, 1.0, 2.5]);
        // Three quarters of the identity and a quarter of 90 degrees about x, normalised.
        let (x, w) = (0.25 * half, 0.75 + 0.25 * half);
        let length = (x * x + w * w).sqrt();
        assert!(
            same_rotation(t.rotation, [x / length, 0.0, 0.0, w / length], 1e-6),
            "{t:?}"
        );
    }
}

#[test]
fn masked_bones_are_bit_identical_to_the_source() {
    let skeleton = body();
    let upper = BoneMask::branch(&skeleton, 1).unwrap();
    assert_eq!(upper.weights(), [0.0, 1.0, 1.0, 1.0, 0.0]);
    assert_eq!(upper.inverse().weights(), [1.0, 0.0, 0.0, 0.0, 1.0]);
    assert_eq!(
        BoneMask::branch(&skeleton, 3).unwrap().weights(),
        [0.0, 0.0, 0.0, 1.0, 0.0]
    );
    assert_eq!(BoneMask::all(3).weights(), [1.0; 3]);
    assert_eq!(BoneMask::none(2).weights(), [0.0; 2]);
    let lower = upper.inverse();
    let mut out = Pose::new(5);
    for seed in 0..20 {
        let mut rng = Rng(100 + seed);
        let (a, b) = (rng.pose(5), rng.pose(5));
        let weight = rng.range(0.1, 3.0);
        blend(
            &skeleton,
            &[
                layer(&a, 1.0, Some(&lower)),
                layer(&b, weight, Some(&upper)),
            ],
            &mut out,
        )
        .unwrap();
        for bone in [0, 4] {
            assert_eq!(bone_bits(&out, bone), bone_bits(&a, bone), "seed {seed}");
        }
        for bone in 1..4 {
            assert_eq!(bone_bits(&out, bone), bone_bits(&b, bone), "seed {seed}");
        }
        blend(
            &skeleton,
            &[layer(&a, 1.0, None), layer(&b, weight, Some(&upper))],
            &mut out,
        )
        .unwrap();
        for bone in [0, 4] {
            assert_eq!(bone_bits(&out, bone), bone_bits(&a, bone), "seed {seed}");
        }
        for bone in 1..4 {
            assert_ne!(bone_bits(&out, bone), bone_bits(&a, bone), "seed {seed}");
        }
        let mut delta = Pose::new(5);
        delta_pose(skeleton.rest_pose(), &b, &mut delta).unwrap();
        let mut added = a.clone();
        add_delta(&mut added, &delta, 0.8, Some(&upper)).unwrap();
        for bone in [0, 4] {
            assert_eq!(bone_bits(&added, bone), bone_bits(&a, bone), "seed {seed}");
        }
        for bone in 1..4 {
            assert_ne!(bone_bits(&added, bone), bone_bits(&a, bone), "seed {seed}");
        }
    }
}

#[test]
fn additive_of_a_rest_delta_is_identity() {
    let skeleton = body();
    let rest = skeleton.rest_pose();
    let mut delta = Pose::new(5);
    delta_pose(rest, rest, &mut delta).unwrap();
    for bone in 0..5 {
        assert_eq!(
            delta.bone(bone).unwrap(),
            BoneTransform::IDENTITY,
            "bone {bone}"
        );
    }
    let mask = BoneMask::from_weights(vec![1.0, 0.5, 0.0, 0.25, 1.0]).unwrap();
    for seed in 0..10 {
        let mut rng = Rng(200 + seed);
        let base = rng.pose(5);
        for weight in [0.25, 0.5, 1.0] {
            let mut added = base.clone();
            add_delta(&mut added, &delta, weight, None).unwrap();
            assert_eq!(added, base, "seed {seed} weight {weight}");
            add_delta(&mut added, &delta, weight, Some(&mask)).unwrap();
            assert_eq!(added, base, "seed {seed} weight {weight}");
        }
    }
}

#[test]
fn additive_of_a_full_delta_recovers_the_pose() {
    let skeleton = body();
    let rest = skeleton.rest_pose();
    for seed in 0..20 {
        let mut rng = Rng(300 + seed);
        let target = rng.pose(5);
        let mut delta = Pose::new(5);
        delta_pose(rest, &target, &mut delta).unwrap();
        let mut full = rest.clone();
        add_delta(&mut full, &delta, 1.0, None).unwrap();
        let mut half = rest.clone();
        add_delta(&mut half, &delta, 0.5, None).unwrap();
        for bone in 0..5 {
            let (got, want, r) = (
                full.bone(bone).unwrap(),
                target.bone(bone).unwrap(),
                rest.bone(bone).unwrap(),
            );
            for i in 0..3 {
                assert!((got.translation[i] - want.translation[i]).abs() < 1e-5);
                assert!(
                    (got.scale[i] - want.scale[i]).abs() < 1e-5,
                    "{got:?} {want:?}"
                );
            }
            assert!(
                same_rotation(got.rotation, want.rotation, 1e-5),
                "{got:?} {want:?}"
            );
            let h = half.bone(bone).unwrap();
            for i in 0..3 {
                let mid = r.translation[i] + 0.5 * (want.translation[i] - r.translation[i]);
                assert!((h.translation[i] - mid).abs() < 1e-5, "{h:?}");
                let scale = r.scale[i] * (0.5 + 0.5 * want.scale[i] / r.scale[i]);
                assert!((h.scale[i] - scale).abs() < 1e-5, "{h:?}");
            }
        }
    }
}

#[test]
fn delta_of_a_zero_reference_scale_is_one() {
    let mut reference = Pose::new(1);
    reference.set_bone(
        0,
        BoneTransform {
            scale: [0.0, 2.0, 0.0],
            ..BoneTransform::IDENTITY
        },
    );
    let mut pose = Pose::new(1);
    pose.set_bone(
        0,
        BoneTransform {
            scale: [3.0, 3.0, 0.0],
            ..BoneTransform::IDENTITY
        },
    );
    let mut delta = Pose::new(1);
    delta_pose(&reference, &pose, &mut delta).unwrap();
    assert_eq!(delta.scales()[0], [1.0, 1.5, 1.0]);
}

#[test]
fn blend_takes_the_shortest_arc() {
    let skeleton = Skeleton::new(&[BoneDesc {
        name: "root".to_owned(),
        parent: None,
        rest: BoneTransform::IDENTITY,
        inverse_bind: IDENTITY_MATRIX,
    }])
    .unwrap();
    let half = 0.5_f32.sqrt();
    // A quarter turn about z, written in the other hemisphere.
    let turned = BoneTransform {
        rotation: [0.0, 0.0, -half, -half],
        ..BoneTransform::IDENTITY
    };
    let still = Pose::new(1);
    let mut far = Pose::new(1);
    far.set_bone(0, turned);
    // An eighth of a turn about z: sin and cos of 22.5 degrees.
    let eighth = [0.0, 0.0, 0.382_683_43, 0.923_879_5];
    let mut out = Pose::new(1);
    blend(
        &skeleton,
        &[layer(&still, 1.0, None), layer(&far, 1.0, None)],
        &mut out,
    )
    .unwrap();
    assert!(same_rotation(out.rotations()[0], eighth, 1e-6), "{out:?}");
    // The sum stays in the hemisphere of the first layer that reaches the bone.
    assert!(out.rotations()[0][3] > 0.0, "{out:?}");
    blend(
        &skeleton,
        &[layer(&far, 1.0, None), layer(&still, 1.0, None)],
        &mut out,
    )
    .unwrap();
    assert!(same_rotation(out.rotations()[0], eighth, 1e-6), "{out:?}");
    assert!(out.rotations()[0][3] < 0.0, "{out:?}");
    let mut added = Pose::new(1);
    add_delta(&mut added, &far, 0.5, None).unwrap();
    assert!(
        same_rotation(added.rotations()[0], eighth, 1e-6),
        "{added:?}"
    );
}

#[test]
fn blend_and_masks_refuse_bad_input_with_coded_errors() {
    let skeleton = body();
    let pose = Pose::new(5);
    let small = Pose::new(4);
    let mut out = Pose::new(5);
    for weight in [-0.5, f32::NAN, f32::INFINITY] {
        let error = blend(&skeleton, &[layer(&pose, weight, None)], &mut out).unwrap_err();
        assert_eq!(code(&error), "ATL-ANIM-0006", "{weight}");
    }
    let huge = [layer(&pose, f32::MAX, None), layer(&pose, f32::MAX, None)];
    assert_eq!(
        code(&blend(&skeleton, &huge, &mut out).unwrap_err()),
        "ATL-ANIM-0006"
    );
    for weight in [-0.5, 1.5, f32::NAN] {
        let error = add_delta(&mut out, &pose, weight, None).unwrap_err();
        assert_eq!(code(&error), "ATL-ANIM-0006", "{weight}");
    }
    for weights in [vec![0.0, 1.5], vec![-0.25], vec![f32::NAN]] {
        let error = BoneMask::from_weights(weights).unwrap_err();
        assert_eq!(code(&error), "ATL-ANIM-0006");
    }
    assert_eq!(
        code(&BoneMask::branch(&skeleton, 5).unwrap_err()),
        "ATL-ANIM-0006"
    );
    let short = BoneMask::all(4);
    let errors = [
        blend(&skeleton, &[layer(&small, 1.0, None)], &mut out).unwrap_err(),
        blend(&skeleton, &[layer(&pose, 1.0, None)], &mut Pose::new(4)).unwrap_err(),
        blend(&skeleton, &[layer(&pose, 1.0, Some(&short))], &mut out).unwrap_err(),
        delta_pose(&pose, &small, &mut out).unwrap_err(),
        delta_pose(&pose, &pose, &mut Pose::new(4)).unwrap_err(),
        add_delta(&mut out, &small, 1.0, None).unwrap_err(),
        add_delta(&mut out, &pose, 1.0, Some(&short)).unwrap_err(),
    ];
    for error in &errors {
        assert_eq!(code(error), "ATL-ANIM-0004");
    }
}

#[test]
fn blend_and_additive_keep_buffer_capacity() {
    let skeleton = body();
    let mut rng = Rng(7);
    let (a, b) = (rng.pose(5), rng.pose(5));
    let mut out = Pose::new(5);
    let mut delta = Pose::new(5);
    let pointers = |p: &Pose| {
        (
            p.translations().as_ptr() as usize,
            p.rotations().as_ptr() as usize,
            p.scales().as_ptr() as usize,
        )
    };
    let (before, delta_before) = (pointers(&out), pointers(&delta));
    for _ in 0..10 {
        blend(
            &skeleton,
            &[layer(&a, 0.4, None), layer(&b, 0.6, None)],
            &mut out,
        )
        .unwrap();
        delta_pose(&a, &b, &mut delta).unwrap();
        add_delta(&mut out, &delta, 0.5, None).unwrap();
    }
    assert_eq!(pointers(&out), before);
    assert_eq!(pointers(&delta), delta_before);
}

proptest! {
    #[test]
    fn blend_weights_sum_to_one_per_bone(seed in any::<u64>()) {
        let skeleton = body();
        let mut rng = Rng(seed);
        let count = 1 + rng.below(3) as usize;
        // Layer `i` moves every bone to the unit vector `i`, so the blended translation is the
        // normalised weight of each layer at that bone.
        let poses: Vec<Pose> = (0..count)
            .map(|i| {
                let mut pose = Pose::new(5);
                for bone in 0..5 {
                    let mut translation = [0.0; 3];
                    translation[i] = 1.0;
                    pose.set_bone(bone, BoneTransform { translation, ..BoneTransform::IDENTITY });
                }
                pose
            })
            .collect();
        let weights: Vec<f32> = (0..count).map(|_| rng.weight(4.0)).collect();
        let masks: Vec<Option<BoneMask>> = (0..count).map(|_| rng.mask(5)).collect();
        let layers: Vec<Layer<'_>> = (0..count)
            .map(|i| layer(&poses[i], weights[i], masks[i].as_ref()))
            .collect();
        let mut out = rng.pose(5);
        blend(&skeleton, &layers, &mut out).unwrap();
        for bone in 0..5 {
            let per_layer: Vec<f64> = (0..count)
                .map(|i| {
                    let mask = masks[i].as_ref().map_or(1.0, |m| m.weights()[bone]);
                    f64::from(weights[i] * mask)
                })
                .collect();
            let total: f64 = per_layer.iter().sum();
            let got = out.bone(bone).unwrap();
            if total == 0.0 {
                prop_assert_eq!(bone_bits(&out, bone), bone_bits(skeleton.rest_pose(), bone));
                continue;
            }
            let mut sum = 0.0;
            for i in 0..count {
                let share = f64::from(got.translation[i]);
                prop_assert!((share - per_layer[i] / total).abs() < 1e-6, "bone {bone}: {got:?} {per_layer:?}");
                sum += share;
            }
            prop_assert!((sum - 1.0).abs() < 1e-6, "bone {bone}: {got:?}");
            for i in count..3 {
                prop_assert_eq!(got.translation[i], 0.0);
            }
            for s in got.scale {
                prop_assert!((s - 1.0).abs() < 1e-6, "bone {bone}: {got:?}");
            }
        }
    }

    #[test]
    fn blend_keeps_rotation_norm_one(seed in any::<u64>()) {
        let skeleton = body();
        let mut rng = Rng(seed);
        let count = 1 + rng.below(4) as usize;
        let poses: Vec<Pose> = (0..count).map(|_| rng.pose(5)).collect();
        let weights: Vec<f32> = (0..count).map(|_| rng.weight(4.0)).collect();
        let masks: Vec<Option<BoneMask>> = (0..count).map(|_| rng.mask(5)).collect();
        let layers: Vec<Layer<'_>> = (0..count)
            .map(|i| layer(&poses[i], weights[i], masks[i].as_ref()))
            .collect();
        let mut out = Pose::new(5);
        blend(&skeleton, &layers, &mut out).unwrap();
        for q in out.rotations() {
            prop_assert!((norm(*q) - 1.0).abs() < 1e-5, "{q:?}");
        }
        let delta = rng.pose(5);
        let weight = rng.weight(1.0);
        let mask = rng.mask(5);
        add_delta(&mut out, &delta, weight, mask.as_ref()).unwrap();
        for q in out.rotations() {
            prop_assert!((norm(*q) - 1.0).abs() < 1e-5, "{q:?}");
        }
    }
}
