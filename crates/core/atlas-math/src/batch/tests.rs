//! Every kernel against its scalar reference, bit for bit, on random data of every length.

use proptest::prelude::*;

use super::{
    aabb_overlap, bounds, dist2_filter, dot_sum, points_in_aabb, reference, transform_points,
    Affine, Lane, SoaVec3, LANES,
};

fn bits64(p: [f64; 3]) -> [u64; 3] {
    p.map(f64::to_bits)
}

fn bits32(p: [f32; 3]) -> [u32; 3] {
    p.map(f32::to_bits)
}

macro_rules! equivalence {
    ($module:ident, $t:ty, $bits:ident) => {
        mod $module {
            use super::*;

            fn value() -> impl Strategy<Value = $t> {
                (-1000.0..1000.0_f64).prop_map(|v| v as $t)
            }

            fn point() -> impl Strategy<Value = [$t; 3]> {
                [value(), value(), value()]
            }

            fn points(max: usize) -> impl Strategy<Value = Vec<[$t; 3]>> {
                prop::collection::vec(point(), 0..max)
            }

            fn affine() -> impl Strategy<Value = Affine<$t>> {
                [point(), point(), point(), point()].prop_map(|columns| Affine { columns })
            }

            proptest! {
                #![proptest_config(ProptestConfig::with_cases(200))]

                #[test]
                fn transform_matches(m in affine(), src in points(70)) {
                    let mut expected = Vec::new();
                    reference::transform_points(&m, &src, &mut expected);
                    let mut dst = SoaVec3::new();
                    transform_points(&m, &SoaVec3::from_points(&src), &mut dst);
                    prop_assert_eq!(dst.len(), expected.len());
                    for (got, want) in dst.iter().zip(&expected) {
                        prop_assert_eq!($bits(got), $bits(*want));
                    }
                }

                #[test]
                fn sphere_filter_matches(src in points(70), c in point(), r in 0.0..1500.0_f64) {
                    let r2 = (r * r) as $t;
                    let (mut want, mut got) = (Vec::new(), Vec::new());
                    reference::dist2_filter(&src, c, r2, &mut want);
                    dist2_filter(&SoaVec3::from_points(&src), c, r2, &mut got);
                    prop_assert_eq!(got, want);
                }

                #[test]
                fn box_filter_matches(src in points(70), a in point(), b in point()) {
                    let min = [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])];
                    let max = [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])];
                    let (mut want, mut got) = (Vec::new(), Vec::new());
                    reference::points_in_aabb(&src, min, max, &mut want);
                    points_in_aabb(&SoaVec3::from_points(&src), min, max, &mut got);
                    prop_assert_eq!(got, want);
                }

                #[test]
                fn overlap_matches(
                    centres in points(70),
                    half in 0.0..300.0_f64,
                    a in point(),
                    b in point(),
                ) {
                    let h = half as $t;
                    let mins: Vec<[$t; 3]> = centres.iter().map(|c| [c[0] - h, c[1] - h, c[2] - h]).collect();
                    let maxs: Vec<[$t; 3]> = centres.iter().map(|c| [c[0] + h, c[1] + h, c[2] + h]).collect();
                    let qmin = [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])];
                    let qmax = [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])];
                    let (mut want, mut got) = (Vec::new(), Vec::new());
                    reference::aabb_overlap(&mins, &maxs, qmin, qmax, &mut want);
                    aabb_overlap(
                        &SoaVec3::from_points(&mins),
                        &SoaVec3::from_points(&maxs),
                        qmin,
                        qmax,
                        &mut got,
                    );
                    prop_assert_eq!(got, want);
                }

                #[test]
                fn dot_sum_matches(pairs in prop::collection::vec((point(), point()), 0..70)) {
                    let (a, b): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
                    let want = reference::dot_sum(&a, &b);
                    let got = dot_sum(&SoaVec3::from_points(&a), &SoaVec3::from_points(&b));
                    prop_assert_eq!(got.to_bits(), want.to_bits());
                }

                #[test]
                fn bounds_match(src in points(70)) {
                    let want = reference::bounds(&src);
                    let got = bounds(&SoaVec3::from_points(&src));
                    prop_assert_eq!(got.map(|(lo, hi)| ($bits(lo), $bits(hi))), want.map(|(lo, hi)| ($bits(lo), $bits(hi))));
                }
            }
        }
    };
}

equivalence!(f64_kernels, f64, bits64);
equivalence!(f32_kernels, f32, bits32);

fn line(n: usize) -> Vec<[f64; 3]> {
    (0..n).map(|i| [i as f64, 0.0, 0.0]).collect()
}

#[test]
fn the_container_keeps_points_in_order_across_block_boundaries() {
    for n in [0, 1, 7, 8, 9, 16, 17, 100] {
        let soa = SoaVec3::from_points(&line(n));
        assert_eq!(soa.len(), n);
        assert_eq!(soa.is_empty(), n == 0);
        assert_eq!(soa.iter().collect::<Vec<_>>(), line(n));
        assert_eq!(soa.get(n), None);
        if n > 0 {
            assert_eq!(soa.get(n - 1), Some([(n - 1) as f64, 0.0, 0.0]));
        }
    }
}

#[test]
fn blocks_are_aligned_to_32_bytes_without_padding() {
    // 32-byte alignment: a block of `f64` is 64 bytes and a block of `f32` is 32, neither padded
    // (a 64-byte alignment doubled the memory of `f32` blocks and halved their speed).
    assert_eq!(std::mem::align_of::<super::Block<f64>>(), 32);
    assert_eq!(std::mem::size_of::<super::Block<f64>>(), 64);
    assert_eq!(std::mem::align_of::<super::Block<f32>>(), 32);
    assert_eq!(std::mem::size_of::<super::Block<f32>>(), 32);
    assert_eq!(LANES, 8);
}

#[test]
fn kernels_ignore_the_padding_lanes() {
    // 9 points: the second block has one valid lane; the other seven hold the transform's output
    // for zero inputs, which must not leak into filters, sums or bounds.
    let src = line(9);
    let m = Affine {
        columns: [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [500.0, 500.0, 500.0],
        ],
    };
    let mut moved = SoaVec3::new();
    transform_points(&m, &SoaVec3::from_points(&src), &mut moved);
    let mut hits = Vec::new();
    points_in_aabb(&moved, [499.0; 3], [510.0; 3], &mut hits);
    assert_eq!(hits.len(), 9, "{hits:?}");
    dist2_filter(&moved, [500.0; 3], 1e9, &mut hits);
    assert_eq!(hits.len(), 9);
    let (lo, hi) = bounds(&moved).unwrap();
    assert_eq!((lo[0], hi[0]), (500.0, 508.0));
    assert!(
        (dot_sum(&moved, &moved)
            - moved
                .iter()
                .map(|p| p[0] * p[0] + p[1] * p[1] + p[2] * p[2])
                .sum::<f64>())
        .abs()
            < 1e-6
    );
}

#[test]
fn outputs_reuse_their_memory() {
    let src = SoaVec3::from_points(&line(1000));
    let m = Affine {
        columns: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]],
    };
    let mut dst = SoaVec3::new();
    transform_points(&m, &src, &mut dst);
    let capacity = dst.capacity();
    let mut hits = Vec::new();
    dist2_filter(&src, [0.0; 3], 1e12, &mut hits);
    let hit_capacity = hits.capacity();
    for _ in 0..5 {
        transform_points(&m, &src, &mut dst);
        dist2_filter(&src, [0.0; 3], 1e12, &mut hits);
    }
    assert_eq!(dst.capacity(), capacity, "the destination was reallocated");
    assert_eq!(
        hits.capacity(),
        hit_capacity,
        "the index buffer was reallocated"
    );
}

#[test]
fn the_edges_of_a_box_and_of_a_sphere_are_included() {
    let src = vec![[1.0, 1.0, 1.0], [2.0, 2.0, 2.0], [3.0, 3.0, 3.0]];
    let soa = SoaVec3::from_points(&src);
    let mut hits = Vec::new();
    points_in_aabb(&soa, [1.0; 3], [2.0; 3], &mut hits);
    assert_eq!(hits, vec![0, 1]);
    dist2_filter(&soa, [0.0; 3], 3.0, &mut hits);
    assert_eq!(
        hits,
        vec![0],
        "squared distance equal to the radius is a hit"
    );
    let lows = SoaVec3::from_points(&[[0.0; 3], [2.0; 3], [5.0; 3]]);
    let highs = SoaVec3::from_points(&[[1.0; 3], [3.0; 3], [6.0; 3]]);
    aabb_overlap(&lows, &highs, [1.0; 3], [2.0; 3], &mut hits);
    assert_eq!(hits, vec![0, 1], "touching boxes overlap");
}

#[test]
fn empty_inputs_give_empty_results() {
    let empty = SoaVec3::<f64>::new();
    let mut hits = vec![9];
    dist2_filter(&empty, [0.0; 3], 1.0, &mut hits);
    assert!(hits.is_empty());
    assert_eq!(bounds(&empty), None);
    assert_eq!(dot_sum(&empty, &empty).to_bits(), 0.0_f64.to_bits());
}

#[test]
fn a_reduction_has_the_same_shape_whatever_the_length() {
    // 0.1 added in a fixed 8-lane tree differs from a left-to-right sum; the definition is the
    // tree, so the kernel must equal it and not the naive sum.
    let src: Vec<[f64; 3]> = (0..100).map(|_| [0.1, 0.0, 0.0]).collect();
    let ones: Vec<[f64; 3]> = (0..100).map(|_| [1.0, 0.0, 0.0]).collect();
    let got = dot_sum(&SoaVec3::from_points(&src), &SoaVec3::from_points(&ones));
    assert_eq!(got.to_bits(), reference::dot_sum(&src, &ones).to_bits());
    let naive: f64 = src.iter().map(|p| p[0]).sum();
    assert_ne!(
        got.to_bits(),
        naive.to_bits(),
        "this input must tell the two shapes apart"
    );
}

fn lanes_are_f32_and_f64<T: Lane>() {}
const _: fn() = lanes_are_f32_and_f64::<f32>;
const _: fn() = lanes_are_f32_and_f64::<f64>;

#[test]
fn boxes_beyond_the_shorter_list_are_ignored() {
    let lows: Vec<[f64; 3]> = (0..20).map(|i| [f64::from(i); 3]).collect();
    let highs: Vec<[f64; 3]> = lows[..11].iter().map(|p| [p[0] + 1.0; 3]).collect();
    for (a, b) in [(&lows, &highs), (&highs, &lows)] {
        let (mut want, mut got) = (Vec::new(), Vec::new());
        reference::aabb_overlap(a, b, [0.0; 3], [100.0; 3], &mut want);
        aabb_overlap(
            &SoaVec3::from_points(a),
            &SoaVec3::from_points(b),
            [0.0; 3],
            [100.0; 3],
            &mut got,
        );
        assert_eq!(got, want);
        assert_eq!(got.len(), 11, "only the boxes both lists have");
    }
}
