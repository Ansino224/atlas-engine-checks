//! Performance of the spatial structures with one million elements in 3D.

use atlas_jobs::JobSystem;
use atlas_math::Real;
use atlas_spatial::{BoxN, Bvh, SpatialHash, UniformGrid};

const N: usize = 1 << 20;

fn main() {
    divan::main();
}

/// Reproducible pseudo-random position inside a cube of side 1000.
fn point(i: usize) -> [Real; 3] {
    let h = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let f = |shift: u32| ((h >> shift) & 0xFFFF) as Real / 65.535;
    [f(0), f(16), f(32)]
}

fn jobs() -> Option<JobSystem> {
    JobSystem::new(12).ok()
}

fn hash() -> Option<SpatialHash<3, u32>> {
    let mut h = SpatialHash::new(8.0).ok()?;
    for i in 0..N {
        h.insert(u32::try_from(i).ok()?, point(i));
    }
    Some(h)
}

fn boxes() -> Vec<(BoxN<3>, u32)> {
    (0..N)
        .map(|i| {
            let p = point(i);
            (
                BoxN::new(p, [p[0] + 2.0, p[1] + 2.0, p[2] + 2.0]),
                u32::try_from(i).unwrap_or(u32::MAX),
            )
        })
        .collect()
}

#[divan::bench]
fn hash_insert_one_million() -> Option<SpatialHash<3, u32>> {
    hash()
}

#[divan::bench]
fn hash_radius_batch_one_million_queries(bencher: divan::Bencher<'_, '_>) {
    let (Some(h), Some(jobs)) = (hash(), jobs()) else {
        return;
    };
    let centers: Vec<[Real; 3]> = (0..N).map(|i| point(i + 7)).collect();
    bencher.bench_local(|| h.query_radius_batch(&jobs, &centers, 4.0));
}

#[divan::bench]
fn bvh_build_one_million_sequential(bencher: divan::Bencher<'_, '_>) {
    let items = boxes();
    bencher.bench_local(|| Bvh::build(&items));
}

#[divan::bench(args = [4, 12])]
fn bvh_build_one_million_parallel(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let Ok(jobs) = JobSystem::new(threads) else {
        return;
    };
    let items = boxes();
    bencher.bench_local(|| Bvh::build_parallel(&jobs, &items));
}

#[divan::bench]
fn bvh_refit_one_million(bencher: divan::Bencher<'_, '_>) {
    let items = boxes();
    let mut bvh = Bvh::build(&items);
    let lookup: Vec<BoxN<3>> = items.iter().map(|(b, _)| *b).collect();
    bencher.bench_local(|| bvh.refit(|id| lookup[id as usize]));
}

/// Query sizes as the side of a cube in the 1000-wide scene: small (2% of the volume side),
/// medium (a fifth of the side) and large (half of the side, an eighth of the volume).
#[divan::bench(args = [20.0, 200.0, 500.0])]
fn bvh_query_box_one_million(bencher: divan::Bencher<'_, '_>, side: Real) {
    let bvh = Bvh::build(&boxes());
    let query = BoxN::new([100.0; 3], [100.0 + side; 3]);
    let mut out = Vec::new();
    bencher.bench_local(|| {
        out.clear();
        bvh.query_box(&query, &mut out);
        out.len()
    });
}

#[divan::bench]
fn bvh_raycast_100k_rays(bencher: divan::Bencher<'_, '_>) {
    let bvh = Bvh::build(&boxes());
    bencher.bench_local(|| {
        let mut hits = 0_u32;
        for i in 0..100_000 {
            if bvh
                .raycast(point(i), [0.577, 0.577, 0.577], 500.0)
                .is_some()
            {
                hits += 1;
            }
        }
        hits
    });
}

fn grid() -> Option<UniformGrid<3, u32>> {
    let items: Vec<(u32, [Real; 3])> = (0..N)
        .map(|i| (u32::try_from(i).unwrap_or(u32::MAX), point(i)))
        .collect();
    UniformGrid::build(BoxN::new([0.0; 3], [1000.0; 3]), 8.0, &items).ok()
}

#[divan::bench]
fn grid_build_one_million() -> Option<UniformGrid<3, u32>> {
    grid()
}

#[divan::bench]
fn grid_radius_batch_one_million_queries(bencher: divan::Bencher<'_, '_>) {
    let (Some(g), Some(jobs)) = (grid(), jobs()) else {
        return;
    };
    let centers: Vec<[Real; 3]> = (0..N).map(|i| point(i + 7)).collect();
    bencher.bench_local(|| g.query_radius_batch(&jobs, &centers, 4.0));
}

#[divan::bench]
fn grid_radius_single_thread_100k_queries(bencher: divan::Bencher<'_, '_>) {
    let Some(g) = grid() else {
        return;
    };
    let centers: Vec<[Real; 3]> = (0..100_000).map(|i| point(i + 7)).collect();
    let mut out = Vec::new();
    bencher.bench_local(|| {
        let mut total = 0;
        for c in &centers {
            out.clear();
            g.query_radius(*c, 4.0, &mut out);
            total += out.len();
        }
        total
    });
}

#[divan::bench]
fn grid_radius_single_thread_one_million_queries(bencher: divan::Bencher<'_, '_>) {
    let Some(g) = grid() else {
        return;
    };
    let centers: Vec<[Real; 3]> = (0..N).map(|i| point(i + 7)).collect();
    let mut out = Vec::new();
    bencher.bench_local(|| {
        let mut total = 0;
        for c in &centers {
            out.clear();
            g.query_radius(*c, 4.0, &mut out);
            total += out.len();
        }
        total
    });
}

#[divan::bench(args = [4, 12])]
fn grid_build_one_million_parallel(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let Ok(jobs) = JobSystem::new(threads) else {
        return;
    };
    let items: Vec<(u32, [Real; 3])> = (0..N)
        .map(|i| (u32::try_from(i).unwrap_or(u32::MAX), point(i)))
        .collect();
    bencher.bench_local(|| {
        UniformGrid::build_parallel(&jobs, BoxN::new([0.0; 3], [1000.0; 3]), 8.0, &items)
    });
}

#[divan::bench]
fn grid_radius_all_elements_one_million(bencher: divan::Bencher<'_, '_>) {
    let (Some(g), Some(jobs)) = (grid(), jobs()) else {
        return;
    };
    bencher.bench_local(|| g.query_radius_all(&jobs, 4.0));
}

#[divan::bench]
fn bvh_raycast_batch_one_million_rays_on_100k_boxes(bencher: divan::Bencher<'_, '_>) {
    let Some(jobs) = jobs() else {
        return;
    };
    let items: Vec<(BoxN<3>, u32)> = boxes().into_iter().take(100_000).collect();
    let bvh = Bvh::build_parallel(&jobs, &items);
    let rays: Vec<([Real; 3], [Real; 3])> =
        (0..N).map(|i| (point(i), [0.577, 0.577, 0.577])).collect();
    bencher.bench_local(|| bvh.raycast_batch(&jobs, &rays, 200.0));
}

#[divan::bench(args = [1_000, 10_000, 100_000, 1_000_000])]
fn bvh_raycast_batch_by_scene_size(bencher: divan::Bencher<'_, '_>, scene: usize) {
    let Some(jobs) = jobs() else {
        return;
    };
    // Constant-size boxes; the domain grows with the cube root to keep the density.
    let side = 1000.0 * (scene as Real / 100_000.0).cbrt();
    let items: Vec<(BoxN<3>, u32)> = (0..scene)
        .map(|i| {
            let p = point(i);
            let p = [
                p[0] * side / 1000.0,
                p[1] * side / 1000.0,
                p[2] * side / 1000.0,
            ];
            (
                BoxN::new(p, [p[0] + 2.0, p[1] + 2.0, p[2] + 2.0]),
                u32::try_from(i).unwrap_or(u32::MAX),
            )
        })
        .collect();
    let bvh = Bvh::build_parallel(&jobs, &items);
    let rays: Vec<([Real; 3], [Real; 3])> = (0..1_000_000)
        .map(|i| {
            let p = point(i);
            (
                [
                    p[0] * side / 1000.0,
                    p[1] * side / 1000.0,
                    p[2] * side / 1000.0,
                ],
                [0.577, 0.577, 0.577],
            )
        })
        .collect();
    bencher.bench_local(|| bvh.raycast_batch(&jobs, &rays, 50.0));
}

#[divan::bench(args = [1_000, 100_000])]
fn bvh_raycast_single_thread_by_scene_size(bencher: divan::Bencher<'_, '_>, scene: usize) {
    let side = 1000.0 * (scene as Real / 100_000.0).cbrt();
    let items: Vec<(BoxN<3>, u32)> = (0..scene)
        .map(|i| {
            let p = point(i);
            let p = [
                p[0] * side / 1000.0,
                p[1] * side / 1000.0,
                p[2] * side / 1000.0,
            ];
            (
                BoxN::new(p, [p[0] + 2.0, p[1] + 2.0, p[2] + 2.0]),
                u32::try_from(i).unwrap_or(u32::MAX),
            )
        })
        .collect();
    let bvh = Bvh::build(&items);
    let rays: Vec<([Real; 3], [Real; 3])> = (0..100_000)
        .map(|i| {
            let p = point(i);
            (
                [
                    p[0] * side / 1000.0,
                    p[1] * side / 1000.0,
                    p[2] * side / 1000.0,
                ],
                [0.577, 0.577, 0.577],
            )
        })
        .collect();
    bencher.bench_local(|| {
        let mut hits = 0_u32;
        for (o, d) in &rays {
            if bvh.raycast(*o, *d, 50.0).is_some() {
                hits += 1;
            }
        }
        hits
    });
}

/// Same batch as above with other cell sizes: the cell should be chosen from the radius (4).
#[divan::bench(args = [4, 6, 8, 10, 12, 14, 16, 24])]
fn grid_radius_batch_one_million_queries_by_cell_size(
    bencher: divan::Bencher<'_, '_>,
    cell: usize,
) {
    let items: Vec<(u32, [Real; 3])> = (0..N)
        .map(|i| (u32::try_from(i).unwrap_or(u32::MAX), point(i)))
        .collect();
    let (Ok(g), Some(jobs)) = (
        UniformGrid::build(BoxN::new([0.0; 3], [1000.0; 3]), cell as Real, &items),
        jobs(),
    ) else {
        return;
    };
    let centers: Vec<[Real; 3]> = (0..N).map(|i| point(i + 7)).collect();
    bencher.bench_local(|| g.query_radius_batch(&jobs, &centers, 4.0));
}
