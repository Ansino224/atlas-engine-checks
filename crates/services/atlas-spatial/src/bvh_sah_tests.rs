//! Tests of the surface-area build and of the rays that read it: every answer is the one a scan
//! of all the boxes gives, bit for bit, in awkward worlds and for awkward rays.

use atlas_jobs::JobSystem;
use atlas_math::Real;

use super::{Bvh, RayHit};
use crate::test_real::real;
use crate::{BoxN, Ray};

type Item = (BoxN<3>, u32);
type Cast = ([Real; 3], [Real; 3]);

/// Small reproducible generator of the tests.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `lo..hi`.
    fn between(&mut self, lo: Real, hi: Real) -> Real {
        let unit = f64::from(u32::try_from(self.next() >> 32).unwrap()) / 4_294_967_296.0;
        lo + (hi - lo) * real(unit)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).unwrap()
    }

    fn corner(&mut self, side: Real) -> [Real; 3] {
        [(); 3].map(|()| self.between(-side, side))
    }
}

fn numbered(boxes: Vec<BoxN<3>>) -> Vec<Item> {
    boxes
        .into_iter()
        .enumerate()
        .map(|(i, b)| (b, u32::try_from(i).unwrap()))
        .collect()
}

fn sized(corner: [Real; 3], size: [Real; 3]) -> BoxN<3> {
    BoxN::new(corner, [0, 1, 2].map(|i| corner[i] + size[i]))
}

/// The awkward worlds, each with a name for the failure message.
fn worlds() -> Vec<(&'static str, Vec<Item>)> {
    let mut r = Seeded(11);
    let mut out = vec![("empty", Vec::new())];
    for n in [1, 3, 4, 5, 8, 9, 17, 400] {
        let boxes = (0..n)
            .map(|_| {
                let size = [(); 3].map(|()| r.between(0.0, 4.0));
                sized(r.corner(20.0), size)
            })
            .collect();
        out.push(("random", numbered(boxes)));
    }
    out.push(("coincident", numbered(vec![sized([1.0; 3], [2.0; 3]); 60])));
    let touching = (0..216_u32)
        .map(|i| {
            let at = [real(i % 6), real(i / 6 % 6), real(i / 36)];
            sized([0, 1, 2].map(|k| at[k] * 2.0 - 6.0), [2.0; 3])
        })
        .collect();
    out.push(("touching", numbered(touching)));
    let flat = (0..80)
        .map(|i| {
            let mut size = [(); 3].map(|()| r.between(0.0, 3.0));
            size[i % 3] = 0.0;
            sized(r.corner(10.0), size)
        })
        .collect();
    out.push(("flat", numbered(flat)));
    let mixed = (0..300)
        .map(|i| {
            let size = match i % 10 {
                0 => 1e6,
                1..=4 => 1e-6,
                _ => 1.0,
            };
            sized(r.corner(15.0), [real(size); 3])
        })
        .collect();
    out.push(("huge and tiny", numbered(mixed)));
    let far = (0..300)
        .map(|_| {
            let p = r.corner(20.0);
            sized([p[0] + 1e7, p[1] - 3e6, p[2] + 5e7], [1.5; 3])
        })
        .collect();
    out.push(("far from the origin", numbered(far)));
    // Each box is twice as far as the one before: a split by area alone peels them one by one.
    let mut at = real(1e-12);
    let chain = (0..90)
        .map(|_| {
            at *= 2.0;
            sized([at, 0.0, 0.0], [at * 0.25, 1.0, 1.0])
        })
        .collect();
    out.push(("growing chain", numbered(chain)));
    out
}

/// Rays for one world: random ones, along the axes, of length zero, from faces and corners of
/// its boxes, and with lengths from tiny to huge.
fn rays_for(items: &[Item], seed: u64) -> Vec<Cast> {
    let mut r = Seeded(seed);
    let lengths: [f64; 7] = if Real::MAX_EXP > f32::MAX_EXP {
        [1e-200, 1e-40, 1e-3, 1.0, 1e3, 1e40, 1e200]
    } else {
        [1e-30, 1e-8, 1e-3, 1.0, 1e3, 1e8, 1e30]
    };
    let mut rays = vec![([0.0; 3], [1.0, 0.0, 0.0]), ([0.0; 3], [0.0; 3])];
    for i in 0..260 {
        let Some((target, _)) = items.get(r.below(items.len().max(1))) else {
            rays.push((r.corner(5.0), r.corner(1.0)));
            continue;
        };
        let corner = [0, 1, 2].map(|k| {
            if r.below(2) == 0 {
                target.min[k]
            } else {
                target.max[k]
            }
        });
        let aim = match i % 4 {
            0 => target.center(),
            _ => corner,
        };
        let mut dir = match i % 5 {
            0 | 1 => r.corner(1.0),
            2 => {
                let mut axis = [0.0; 3];
                axis[r.below(3)] = if r.below(2) == 0 { 1.0 } else { -1.0 };
                axis
            }
            3 => [1.0, 1.0, if r.below(2) == 0 { 0.0 } else { -1.0 }],
            _ => {
                let mut thin = r.corner(1.0);
                thin[r.below(3)] *= 1e-9;
                thin
            }
        };
        let back = if i % 7 == 0 {
            0.0
        } else {
            r.between(0.0, 12.0)
        };
        let origin = [0, 1, 2].map(|k| aim[k] - dir[k] * back);
        let length = real(lengths[r.below(lengths.len())]);
        dir = dir.map(|d| d * length);
        rays.push((origin, dir));
    }
    rays
}

fn scan(items: &[Item], (o, d): Cast, max_t: Real) -> Option<RayHit> {
    let ray = Ray::new(o, d);
    items
        .iter()
        .filter_map(|(b, id)| ray.enter(b, max_t).map(|t| RayHit { id: *id, t }))
        .min_by(|a, b| a.t.total_cmp(&b.t).then(a.id.cmp(&b.id)))
}

/// A hit to compare bit for bit, in either precision.
fn bits(hit: Option<RayHit>) -> Option<(u32, Vec<u8>)> {
    hit.map(|h| (h.id, h.t.to_ne_bytes().to_vec()))
}

/// Checks one tree against the scan: the batch on 1 and on 4 threads and the single rays, both
/// before and after the batch has prepared the records.
fn check(name: &str, bvh: &Bvh<3>, items: &[Item], seed: u64) {
    let rays = rays_for(items, seed);
    for max_t in [0.0, 1.0, 9.0, 1e3, Real::MAX, Real::INFINITY, -1.0] {
        let want: Vec<_> = rays.iter().map(|r| bits(scan(items, *r, max_t))).collect();
        let cold = bvh.clone();
        for (i, (o, d)) in rays.iter().enumerate() {
            let got = bits(cold.raycast(*o, *d, max_t));
            assert_eq!(got, want[i], "{name} {o:?} {d:?} max_t {max_t}");
        }
        for threads in [1, 4] {
            let jobs = JobSystem::new(threads).unwrap();
            let batch = bvh.raycast_batch(&jobs, &rays, max_t);
            for (i, (o, d)) in rays.iter().enumerate() {
                assert_eq!(
                    bits(batch[i]),
                    want[i],
                    "{name} batch {o:?} {d:?} max_t {max_t}"
                );
                assert_eq!(bits(bvh.raycast(*o, *d, max_t)), want[i], "{name} warm");
            }
        }
    }
}

#[test]
fn sah_tree_returns_the_same_hits_as_brute_force() {
    for (seed, (name, items)) in worlds().into_iter().enumerate() {
        check(name, &Bvh::build(&items), &items, seed as u64);
    }
}

#[test]
fn boxes_of_extreme_size_keep_the_answers_of_the_scan() {
    let reach = if Real::MAX_EXP > f32::MAX_EXP {
        real(1e200)
    } else {
        real(3e37)
    };
    let mut r = Seeded(5);
    let mut boxes: Vec<_> = (0..70).map(|_| sized(r.corner(9.0), [1.0; 3])).collect();
    boxes.push(BoxN::new([-reach; 3], [-reach * 0.5, 0.0, 0.0]));
    boxes.push(BoxN::new(
        [Real::NEG_INFINITY, -3.0, Real::NEG_INFINITY],
        [Real::INFINITY, -2.0, Real::INFINITY],
    ));
    let items = numbered(boxes);
    let finite: Vec<Item> = items[..71].to_vec();
    check("finite", &Bvh::build(&finite), &finite, 21);
    // Rays of an ordinary length against an unbounded floor.
    let bvh = Bvh::build(&items);
    for (o, d) in rays_for(&items[..70], 22) {
        for max_t in [2.0, Real::INFINITY] {
            assert_eq!(
                bits(bvh.raycast(o, d, max_t)),
                bits(scan(&items, (o, d), max_t)),
                "{o:?} {d:?}"
            );
        }
    }
}

#[test]
fn sah_build_is_the_same_on_1_and_n_threads() {
    let mut r = Seeded(3);
    // Dense knots and empty space: the splits fall in uneven places.
    let boxes = (0..70_000)
        .map(|i| {
            let knot = real(u32::try_from(i % 7).unwrap()) * 40.0;
            let p = r.corner(if i % 3 == 0 { 100.0 } else { 2.0 });
            sized([p[0] + knot, p[1], p[2] - knot], [0.5; 3])
        })
        .collect();
    let items = numbered(boxes);
    let sequential = Bvh::build(&items);
    for threads in [1, 2, 5, 8] {
        let jobs = JobSystem::new(threads).unwrap();
        let parallel = Bvh::build_parallel(&jobs, &items);
        assert!(parallel == sequential, "{threads} threads");
    }
}

fn tree_order(bvh: &Bvh<3>) -> Vec<u32> {
    let mut ids = Vec::new();
    bvh.query_box(&BoxN::new([-1e9; 3], [1e9; 3]), &mut ids);
    ids
}

#[test]
fn refit_keeps_the_sah_topology() {
    let jobs = JobSystem::new(3).unwrap();
    for (seed, (name, items)) in worlds().into_iter().enumerate() {
        let mut bvh = Bvh::build(&items);
        // Rays before the refit, so what they prepared must be renewed.
        let _ = bvh.raycast_batch(&jobs, &rays_for(&items, 1), 10.0);
        let (order, depth) = (tree_order(&bvh), bvh.depth());
        let mut r = Seeded(seed as u64);
        let moved: Vec<Item> = items
            .iter()
            .map(|(b, id)| {
                let by = r.corner(3.0);
                let [min, max] = [b.min, b.max].map(|c| [0, 1, 2].map(|k| c[k] + by[k]));
                (BoxN { min, max }, *id)
            })
            .collect();
        for round in 0..2 {
            if round == 0 {
                bvh.refit(|id| moved[id as usize].0);
            } else {
                bvh.refit_parallel(&jobs, |id| moved[id as usize].0);
            }
            assert_eq!(tree_order(&bvh), order, "{name}");
            assert_eq!(bvh.depth(), depth, "{name}");
            check(name, &bvh, &moved, 100 + seed as u64);
        }
    }
}

#[test]
fn near_child_first_gives_the_same_hit() {
    let mut r = Seeded(8);
    // A row of walls: the nearest is the first from one side and the last from the other.
    let walls = numbered(
        (0..64_u32)
            .map(|i| sized([real(i) * 4.0, -5.0, -5.0], [1.0, 10.0, 10.0]))
            .collect(),
    );
    let bvh = Bvh::build(&walls);
    for _ in 0..200 {
        let (y, z) = (r.between(-4.0, 4.0), r.between(-4.0, 4.0));
        let (dy, dz) = (r.between(-0.01, 0.01), r.between(-0.01, 0.01));
        let right = ([-3.0, y, z], [1.0, dy, dz]);
        let left = ([300.0, y, z], [-1.0, dy * 0.1, dz * 0.1]);
        assert_eq!(bvh.raycast(right.0, right.1, 1e3).unwrap().id, 0);
        assert_eq!(bvh.raycast(left.0, left.1, 1e3).unwrap().id, 63);
        for ray in [right, left] {
            assert_eq!(
                bits(bvh.raycast(ray.0, ray.1, 1e3)),
                bits(scan(&walls, ray, 1e3))
            );
        }
        // The nearest walls come first, so few boxes are offered.
        let mut offered = 0;
        let _ = bvh.raycast_with(left.0, left.1, 1e3, |_, limit| {
            offered += 1;
            (limit >= 1e3).then_some(47.0)
        });
        assert!(offered <= 8, "{offered} of 64 boxes offered");
    }
}

#[test]
fn a_refined_distance_below_the_box_entry_counts_as_the_entry() {
    let items = numbered(vec![sized([2.0, 0.0, 0.0], [1.0; 3]); 3]);
    let hit = Bvh::build(&items)
        .raycast_with([0.0, 0.5, 0.5], [1.0, 0.0, 0.0], 10.0, |id, _| {
            Some(if id == 1 { 1.5 } else { 2.5 })
        })
        .unwrap();
    assert_eq!((hit.id, hit.t.to_bits()), (1, real(2.0).to_bits()));
}

#[test]
fn rays_that_are_not_numbers_or_not_finite_never_hit() {
    let items = numbered(vec![sized([-1.0; 3], [2.0; 3]); 9]);
    let bvh = Bvh::build(&items);
    let jobs = JobSystem::new(2).unwrap();
    let mut rays = Vec::new();
    for bad in [Real::NAN, Real::INFINITY, Real::NEG_INFINITY] {
        for axis in 0..3 {
            let (mut o, mut d) = ([0.0; 3], [1.0, 0.5, 0.25]);
            o[axis] = bad;
            rays.push((o, [1.0, 0.5, 0.25]));
            d[axis] = bad;
            rays.push(([0.0; 3], d));
        }
    }
    for (o, d) in &rays {
        assert_eq!(bvh.raycast(*o, *d, 10.0), None, "{o:?} {d:?}");
        assert_eq!(bvh.raycast_with(*o, *d, 10.0, |_, _| Some(0.0)), None);
    }
    assert!(bvh
        .raycast_batch(&jobs, &rays, 10.0)
        .iter()
        .all(Option::is_none));
    let good = ([0.0; 3], [1.0, 0.0, 0.0]);
    assert_eq!(bvh.raycast(good.0, good.1, Real::NAN), None);
    assert_eq!(bvh.raycast(good.0, good.1, 10.0).map(|h| h.id), Some(0));
}

#[test]
fn boxes_that_are_not_numbers_are_left_out() {
    let mut items = numbered(
        (0..20_u32)
            .map(|i| sized([real(i) * 3.0, 0.0, 0.0], [1.0; 3]))
            .collect(),
    );
    let whole = items.clone();
    items[7].0.min[1] = Real::NAN;
    let mut bvh = Bvh::build(&items);
    assert_eq!(bvh.len(), 19);
    let mut found = tree_order(&bvh);
    found.sort_unstable();
    assert_eq!(found, (0..20).filter(|&i| i != 7).collect::<Vec<_>>());
    let down = |i: u32| ([real(i) * 3.0 + 0.5, 0.5, -4.0], [0.0, 0.0, 1.0]);
    for i in 0..20 {
        let hit = bvh.raycast(down(i).0, down(i).1, 10.0).map(|h| h.id);
        assert_eq!(hit, (i != 7).then_some(i));
    }
    // A refit that gives such a box leaves the old one.
    bvh.refit(|id| {
        let mut b = whole[id as usize].0;
        if id == 3 {
            b.max[2] = Real::NAN;
        }
        b
    });
    assert_eq!(
        bvh.raycast(down(3).0, down(3).1, 10.0).map(|h| h.id),
        Some(3)
    );
    items.clear();
    items.push((
        BoxN {
            min: [Real::NAN; 3],
            max: [0.0; 3],
        },
        1,
    ));
    assert!(Bvh::build(&items).is_empty());
}

#[test]
fn a_chain_of_growing_boxes_does_not_make_the_tree_deep() {
    let mut at = real(1e-30);
    let boxes: Vec<_> = (0..4000)
        .map(|i| {
            if i % 40 == 0 {
                at *= 3.0;
            }
            // On both sides of the middle of the scene, where `f32` tells the smallest apart.
            let side = if i % 2 == 0 { at } else { at * -1.1 };
            sized([side, 0.0, 0.0], [at * 0.1, 0.0, 0.0])
        })
        .filter(|b| b.max[0].is_finite())
        .collect();
    let bvh = Bvh::build(&numbered(boxes));
    // Twice the ten halvings of a thousand leaves, the four spare levels and the leaf. The tree of
    // halves is eleven deep, so this one does use uneven splits.
    let depth = bvh.depth();
    assert!(depth > 11 && depth <= 25, "depth {depth}");
}

#[test]
fn knots_of_boxes_are_split_between_and_never_through() {
    let mut r = Seeded(21);
    let mut boxes = Vec::new();
    let mut knots = Vec::new();
    for (k, count) in [5_u32, 300, 9, 40, 700, 17, 100].into_iter().enumerate() {
        let x = real(u32::try_from(k).unwrap()) * 100.0;
        let mut knot: Option<BoxN<3>> = None;
        for _ in 0..count {
            let p = r.corner(1.0);
            let b = sized([p[0] + x, p[1], p[2]], [0.1; 3]);
            knot = Some(knot.map_or(b, |all| all.union(&b)));
            boxes.push(b);
        }
        knots.push((knot.unwrap(), count));
    }
    let bvh = Bvh::build(&numbered(boxes));
    for (bounds, count) in knots {
        assert!(
            bvh.nodes
                .iter()
                .any(|n| n.bounds == bounds && n.count == count),
            "the knot of {count} boxes is not one node"
        );
    }
}

#[test]
fn distances_below_the_range_of_the_records_keep_the_answer_of_the_scan() {
    if Real::MAX_EXP == f32::MAX_EXP {
        return; // Every coordinate is an `f32` already.
    }
    let other = sized([0.9, -1.0, -1.0], [0.1; 3]);
    // The far side is 1e-46 past the origin, which is zero in `f32`.
    let thin = BoxN::new([-1.0, real(1e-17), -1.0], [real(1e-46), 1.0, 1.0]);
    // Both distances are so small that they round to the same one, and the box counts as hit.
    let corner = BoxN::new([real(1.000_01e-20), -1.0, -1.0], [1.0, real(1e-20), 1.0]);
    let mirror = sized([-1.0, 0.9, -1.0], [0.1; 3]);
    for (items, dir, max_t) in [
        (numbered(vec![thin, other]), [real(1e-30), 1.0, 0.0], 1.0),
        (
            numbered(vec![corner, mirror]),
            [real(1e300), real(1e300), 0.0],
            1.0,
        ),
    ] {
        let want = scan(&items, ([0.0; 3], dir), max_t);
        assert_eq!(want.map(|h| h.id), Some(0));
        let bvh = Bvh::build(&items);
        let jobs = JobSystem::new(1).unwrap();
        let got = bvh.raycast_batch(&jobs, &[([0.0; 3], dir); 3], max_t);
        assert_eq!(got, [want; 3]);
    }
}
