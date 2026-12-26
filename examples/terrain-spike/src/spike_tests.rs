//! The four proofs of TER-1 on small fields. What needs a graphics card says so and is skipped
//! without one.

use atlas_jobs::JobSystem;
use atlas_math::Vec3;
use atlas_rhi::Gpu;

use crate::bake::{bake, drop_of, Mesh, ERRORS, TILE};
use crate::bench::{Bench, Way};
use crate::field::{Field, STEP};
use crate::grid;
use crate::reference::cast;
use crate::report::{Figures, Report, Totals, LEVEL_COLUMNS, TOTAL_COLUMNS, VIEW_COLUMNS};
use crate::view::views;

const SIZE: (u32, u32) = (480, 270);

fn jobs() -> JobSystem {
    JobSystem::new(2).unwrap()
}

fn gpu() -> Option<Gpu> {
    Gpu::headless()
        .inspect_err(|e| eprintln!("skipping the GPU part: {e}"))
        .ok()
}

/// The height in steps of a level of a tile at each of its samples, from the triangles alone.
fn surface(mesh: &Mesh, level: usize) -> Vec<f64> {
    let side = TILE + 1;
    let mut heights = vec![f64::NAN; side * side];
    let point = |i: u32| {
        let [x, z, h] = Mesh::unpack(mesh.vertices[i as usize]);
        [f64::from(x), f64::from(z), f64::from(h)]
    };
    for t in mesh.ground(level).chunks_exact(3) {
        let [a, b, c] = [point(t[0]), point(t[1]), point(t[2])];
        let area = (b[1] - a[1]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[1] - a[1]);
        assert!(area > 0.0, "a triangle faces down: {a:?} {b:?} {c:?}");
        let low = |i: usize| a[i].min(b[i]).min(c[i]) as usize;
        let high = |i: usize| a[i].max(b[i]).max(c[i]) as usize;
        for z in low(1)..=high(1) {
            for x in low(0)..=high(0) {
                let (px, pz) = (x as f64, z as f64);
                let part = |p: [f64; 3], q: [f64; 3]| {
                    ((q[1] - p[1]) * (px - p[0]) - (q[0] - p[0]) * (pz - p[1])) / area
                };
                let w = [part(b, c), part(c, a), part(a, b)];
                if w.iter().all(|w| *w >= 0.0) {
                    heights[z * side + x] = w[0] * a[2] + w[1] * b[2] + w[2] * c[2];
                }
            }
        }
    }
    heights
}

#[test]
fn both_ways_stay_under_the_same_error() {
    let jobs = jobs();
    let field = Field::generate(512, 7, &jobs);
    let mesh = bake(&field, [1, 2], 0, true);
    assert_eq!(mesh.levels.len(), ERRORS.len());
    for (level, error) in ERRORS.iter().enumerate() {
        for (i, height) in surface(&mesh, level).iter().enumerate() {
            let (x, z) = (TILE + i % (TILE + 1), 2 * TILE + i / (TILE + 1));
            let off = (height - f64::from(field.sample(x, z))).abs() * STEP;
            assert!(
                off <= error + 1.0e-6,
                "level {level} is {off} m off at {x} {z}"
            );
        }
    }
    let Some(gpu) = gpu() else { return };
    let mut bench = Bench::new(&gpu, field, SIZE, &jobs).unwrap();
    let views = views(bench.field(), SIZE);
    bench.calibrate(&views, 0.5).unwrap();
    for way in Way::BOTH {
        let worst = bench.worst_error(way, &views).unwrap();
        assert!(worst > 0.0 && worst <= 0.5, "{way:?}: {worst} pixels");
    }
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn tiles_join_without_a_crack() {
    let jobs = jobs();
    let field = Field::generate(512, 7, &jobs);
    // Baked tiles: at each pair of levels the drop of the skirt covers the gap.
    let (left, right) = (bake(&field, [1, 1], 0, true), bake(&field, [2, 1], 0, true));
    let sides = |mesh: &Mesh, x: usize| -> Vec<Vec<f64>> {
        (0..ERRORS.len())
            .map(|level| {
                surface(mesh, level)
                    .into_iter()
                    .skip(x)
                    .step_by(TILE + 1)
                    .collect()
            })
            .collect()
    };
    for a in sides(&left, TILE) {
        for b in &sides(&right, 0) {
            for (a, b) in a.iter().zip(b) {
                assert!((a - b).abs() <= f64::from(drop_of()), "{a} and {b}");
            }
        }
    }
    // The grid: on each shared edge the finer side has taken the shape of the coarser one, and
    // the coarser one has not begun to change.
    let range = grid::least_range(&field);
    for (_, view) in views(&field, SIZE) {
        assert_eq!(grid::open_edge(&field, view.eye, range), None);
    }
    let Some(gpu) = gpu() else { return };
    let mut bench = Bench::new(&gpu, field, SIZE, &jobs).unwrap();
    let views = views(bench.field(), SIZE);
    let cracks = |bench: &mut Bench<'_>, way| -> usize {
        let all = views
            .iter()
            .map(|(_, v)| bench.look(way, v, v.eye).unwrap().cracks);
        all.sum()
    };
    bench.set_grid(range);
    assert_eq!(cracks(&mut bench, Way::Grid), 0);
    bench.set_tiles(0, 4.0);
    assert_eq!(cracks(&mut bench, Way::Tiles), 0);
    bench.bake_without_skirts().unwrap();
    assert!(
        cracks(&mut bench, Way::Tiles) > 0,
        "the search for cracks sees them"
    );
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn the_reference_ray_hits_a_known_slope() {
    let jobs = jobs();
    // 64 m high at x = 0 and one metre higher every four.
    let slope = Field::from_fn(256, &jobs, |x, _| (64 * 128 + x * 32) as u16);
    let eye = Vec3::new(10.0, 200.0, 100.3);
    let down = cast(&slope, eye, -Vec3::Y).unwrap();
    assert!((down - (200.0 - 66.5)).abs() < 1.0e-9, "{down}");
    // Along +x at 45 degrees down: 200 - t = 64 + (10 + t) / 4 in metres along x.
    let along = cast(&slope, eye, Vec3::new(1.0, -1.0, 0.0).normalize()).unwrap();
    let expected = 133.5 / 1.25 * 2.0_f64.sqrt();
    assert!((along - expected).abs() < 1.0e-9, "{along} and {expected}");
    assert_eq!(cast(&slope, eye, Vec3::Y), None);
    assert_eq!(cast(&slope, eye, Vec3::new(-1.0, 0.0, 0.0)), None);

    // On rough ground: the ray ends on the ground and was above it all the way.
    let field = Field::generate(256, 3, &jobs);
    let mut hits = 0;
    for (_, view) in views(&field, (24, 14)) {
        for i in 0..24 * 14 {
            let dir = view.direction(f64::from(i % 24) + 0.5, f64::from(i / 24) + 0.5);
            let end = cast(&field, view.eye, dir);
            hits += usize::from(end.is_some());
            let inside = |p: Vec3| (0.0..=256.0).contains(&p.x) && (0.0..=256.0).contains(&p.z);
            for step in 0..4000 {
                let t = f64::from(step) * 0.1;
                let p = view.eye + dir * t;
                if end.is_some_and(|end| t >= end) || !inside(p) {
                    break;
                }
                assert!(
                    p.y >= field.height(p.x, p.z) - 1.0e-9,
                    "passed the ground at {p}"
                );
            }
            if let Some(t) = end {
                let p = view.eye + dir * t;
                assert!(
                    (p.y - field.height(p.x, p.z)).abs() < 1.0e-6,
                    "ended off the ground"
                );
            }
        }
    }
    assert!(hits > 1000, "{hits}");
}

#[test]
fn the_report_has_every_column() {
    let report = Report {
        machine: "a card".to_owned(),
        setup: "a field".to_owned(),
        totals: vec![Totals::default(); 2],
        views: vec![Figures::default(); 24],
        levels: vec![[1.0; 3]; 3],
    };
    let text = report.to_string();
    for columns in [&TOTAL_COLUMNS[..], &VIEW_COLUMNS, &LEVEL_COLUMNS] {
        assert!(
            text.contains(&format!("| {} |", columns.join(" | "))),
            "{columns:?}"
        );
    }
    let mut cells = 0;
    let mut rows = 0;
    for line in text.lines() {
        let here = line.matches('|').count();
        assert!(
            cells == 0 || here == 0 || here == cells,
            "a row of another length: {line}"
        );
        cells = here;
        rows += usize::from(here > 0);
    }
    assert_eq!(rows, (2 + 2) + (2 + 24) + (2 + 3));
    // What the design asks for (terrain-and-world-editor.md, TER-1).
    for asked in [
        "GPU ms",
        "CPU ms",
        "GPU MB",
        "CPU MB",
        "Bake s",
        "Cracks",
        "pop",
        "Crater",
        "Ground missing",
        "Sky covered",
        "Distance error",
        "Error p99.9",
        "Triangles",
    ] {
        assert!(text.contains(asked), "{asked} is missing");
    }
}
