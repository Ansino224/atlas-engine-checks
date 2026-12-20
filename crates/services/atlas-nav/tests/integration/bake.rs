//! The bake of a grid from colliders (NAV-2), on a fake source with exact arithmetic.

#![expect(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "a test unwraps its own data, fails loudly on a bug and compares exact values"
)]

use std::sync::atomic::{AtomicU32, Ordering};

use atlas_core::Result;
use atlas_jobs::JobSystem;
use atlas_math::{Aabb, Vec3};
use atlas_nav::{
    bake, find_path, rebake, rebake_reach, BakeSettings, Cell, NavCapsule, NavGrid, NavHit,
    NavSource, PathResult, QueryLimits, Regions, Scratch,
};
use proptest::prelude::*;

use crate::fake_source::{Fake, Solid};

/// The agent's radius and the skin the controller keeps: no cell nearer a wall is open.
const REACH: f64 = 0.32;

/// The default agent over 8 by 8 m, the floor at 0, in half-metre cells.
fn settings() -> BakeSettings {
    let bounds = Aabb::new(Vec3::new(0.0, -1.0, 0.0), Vec3::new(8.0, 5.0, 8.0));
    BakeSettings::new(bounds, 0.5)
}

fn baked(source: &Fake, settings: &BakeSettings) -> NavGrid {
    bake(&JobSystem::new(1).unwrap(), source, settings).unwrap()
}

fn open(grid: &NavGrid, x: u32, z: u32) -> bool {
    grid.cost(Cell::new(x, z)).unwrap() != 0
}

fn path(grid: &NavGrid, from: (u32, u32), to: (u32, u32)) -> Option<Vec<Cell>> {
    let (from, to) = (Cell::new(from.0, from.1), Cell::new(to.0, to.1));
    let limits = QueryLimits::default();
    match find_path(grid, from, to, &limits, &mut Scratch::new()).unwrap() {
        PathResult::Found(path) => Some(path),
        _ => None,
    }
}

/// How far a point is from a box seen from above.
fn aside(p: Vec3, min: (f64, f64), max: (f64, f64)) -> f64 {
    let dx = (min.0 - p.x).max(p.x - max.0).max(0.0);
    let dz = (min.1 - p.z).max(p.z - max.1).max(0.0);
    (dx * dx + dz * dz).sqrt()
}

#[test]
fn bake_with_a_fake_source_needs_no_physics() {
    let grid = baked(&Fake::floor(), &settings());
    assert_eq!((grid.width(), grid.height()), (16, 16));
    assert_eq!(grid.cell_size(), 0.5);
    assert_eq!(grid.origin(), Vec3::new(0.0, -1.0, 0.0));
    assert!(grid.costs().iter().all(|&c| c == 1));
    assert_eq!(grid.regions().count(), 1);
    let corner = grid.ground_at(Cell::new(0, 15)).unwrap();
    assert_eq!(corner, Vec3::new(0.25, 0.0, 7.75));
    assert_eq!(path(&grid, (0, 0), (15, 15)).unwrap().len(), 16);
    // Nothing under a cell: no ground, so nothing is open.
    let void = baked(&Fake::default(), &settings());
    assert!(void.costs().iter().all(|&c| c == 0));
    assert_eq!(void.ground_at(Cell::new(0, 0)), None);
}

#[test]
fn bake_blocks_a_box_footprint_grown_by_the_agent_radius() {
    // Two walls through the top of the bounds, and one the agent could stand on. Some cells are
    // within the skin only (0.31 m away).
    for top in [6.0, 5.2, 1.0] {
        let wall = Fake::floor().block([3.06, 0.0, 2.0], [5.0, top, 4.4]);
        let mut settings = settings();
        settings.cell_size = 0.1;
        let grid = baked(&wall, &settings);
        for z in 0..grid.height() {
            for x in 0..grid.width() {
                let d = aside(grid.center_of(Cell::new(x, z)), (3.06, 2.0), (5.0, 4.4));
                if d > 0.0 {
                    assert_eq!(open(&grid, x, z), d > REACH, "top {top}, cell {x} {z}, {d}");
                } else if top > 5.0 {
                    assert!(!open(&grid, x, z), "inside the wall at {x} {z}");
                }
            }
        }
        // The top of the low one is an island: no path climbs a metre.
        assert_eq!(path(&grid, (2, 2), (40, 30)), None);
        assert!(path(&grid, (2, 2), (75, 30)).is_some());
    }
}

#[test]
fn bake_same_scene_same_grid_hash() {
    let scene = || {
        Fake::floor()
            .block([3.0, 0.0, 2.0], [5.0, 3.0, 4.4])
            .block([0.0, 0.0, 6.0], [2.0, 0.3, 8.0])
    };
    let one = baked(&scene(), &settings());
    for threads in [1, 2, 6] {
        let jobs = JobSystem::new(threads).unwrap();
        let grid = bake(&jobs, &scene(), &settings()).unwrap();
        assert_eq!(grid.grid_hash(), one.grid_hash(), "{threads} threads");
        assert_eq!(grid.costs(), one.costs());
        assert_eq!(grid.fingerprint(), one.fingerprint());
    }
    // Every part of the grid is in the hash: a wall, a height and the place.
    let moved = scene().block([6.0, 0.0, 6.0], [7.0, 3.0, 7.0]);
    assert_ne!(
        baked(&moved, &settings()).grid_hash(),
        one.grid_hash(),
        "a wall"
    );
    let flat = baked(&Fake::floor(), &settings());
    let raised = Fake::default().below(Vec3::new(0.0, 0.1, 0.0), Vec3::Y);
    let raised = baked(&raised, &settings());
    assert_eq!(raised.costs(), flat.costs());
    assert_ne!(raised.grid_hash(), flat.grid_hash(), "a height");
    let mut shifted = settings();
    shifted.bounds.min.x += 1.0;
    shifted.bounds.max.x += 1.0;
    let shifted = baked(&Fake::floor(), &shifted);
    assert_ne!(shifted.grid_hash(), flat.grid_hash(), "the origin");
}

/// A floor for x below 4 and a ramp of `degrees` rising along x from there.
fn ramp(degrees: f64) -> Fake {
    let a = degrees.to_radians();
    Fake::floor().below(Vec3::new(4.0, 0.0, 0.0), Vec3::new(-a.sin(), a.cos(), 0.0))
}

#[test]
fn steep_ramp_blocked_gentle_ramp_open() {
    for (degrees, walks) in [(20.0, true), (44.0, true), (46.0, false), (60.0, false)] {
        // A step of 0 too: a ramp is no step.
        for step in [0.0, 0.35] {
            let mut settings = settings();
            settings.step_height = step;
            let grid = baked(&ramp(degrees), &settings);
            assert!(open(&grid, 0, 8));
            for x in 8..12 {
                assert_eq!(open(&grid, x, 8), walks, "{degrees} degrees at {x}");
            }
            let up = path(&grid, (0, 8), (11, 8));
            assert_eq!(up.is_some(), walks, "{degrees} degrees, step {step}");
        }
    }
}

#[test]
fn a_steep_slope_keeps_the_agent_off_its_foot() {
    // The capsule of a 0.32 m reach touches a 60 degree slope and the floor when its axis is
    // 0.32 * tan(30) = 0.185 m from the foot.
    let mut settings = settings();
    settings.cell_size = 0.02;
    settings.bounds = Aabb::new(Vec3::new(3.0, -1.0, 0.0), Vec3::new(4.2, 5.0, 0.1));
    let grid = baked(&ramp(60.0), &settings);
    for x in 0..grid.width() {
        let gap = 4.0 - grid.center_of(Cell::new(x, 2)).x;
        assert_eq!(open(&grid, x, 2), gap > 0.185, "{gap} m from the foot");
    }
}

#[test]
fn step_higher_than_step_height_blocks_the_edge() {
    // A platform over half the area: the cells on both sides are open, the edge decides.
    let joined = |height: f64, step: f64| {
        let mut settings = settings();
        settings.step_height = step;
        // The other way round, down along x, it is the same.
        let mirror = Fake::floor().block([0.0, 0.0, 0.0], [4.0, height, 8.0]);
        let down = path(&baked(&mirror, &settings), (2, 8), (12, 8)).is_some();
        let source = Fake::floor().block([4.0, 0.0, 0.0], [8.0, height, 8.0]);
        let grid = baked(&source, &settings);
        assert!(open(&grid, 2, 8) && open(&grid, 12, 8));
        let top = grid.ground_at(Cell::new(12, 8)).unwrap().y;
        assert!((top - height).abs() < 1e-9);
        let up = path(&grid, (2, 8), (12, 8)).is_some();
        assert_eq!(path(&grid, (12, 8), (2, 8)).is_some(), up, "both ways");
        assert_eq!(down, up, "a platform on the other side");
        assert_eq!(grid.regions().count(), if up { 1 } else { 2 });
        up
    };
    assert!(joined(0.3, 0.35));
    assert!(joined(0.35, 0.35));
    assert!(!joined(0.36, 0.35));
    assert!(!joined(0.5, 0.35));
    assert!(joined(0.5, 0.5));
    assert!(!joined(0.05, 0.0));
}

#[test]
fn an_edge_alone_can_be_blocked() {
    // A thin agent: both cells beside the step are open and only the edge between is closed.
    let mut settings = settings();
    settings.agent_radius = 0.1;
    let source = Fake::floor().block([4.0, 0.0, 0.0], [8.0, 0.5, 8.0]);
    let grid = baked(&source, &settings);
    let (low, high) = (Cell::new(7, 8), Cell::new(8, 8));
    assert!(open(&grid, 7, 8) && open(&grid, 8, 8));
    assert!(!grid.is_step_open(low, high) && !grid.is_step_open(high, low));
    assert!(
        !grid.is_step_open(low, Cell::new(8, 9)),
        "nor across a corner"
    );
    assert!(grid.is_step_open(low, Cell::new(7, 9)) && grid.is_step_open(low, Cell::new(6, 7)));
    assert!(!grid.is_step_open(low, low) && !grid.is_step_open(low, Cell::new(5, 8)));
    assert!(!grid.is_step_open(Cell::new(15, 0), Cell::new(16, 0)));
    assert_eq!(path(&grid, (7, 8), (8, 8)), None);
}

#[test]
fn stairs_are_climbed_and_lead_to_the_platform() {
    // Six steps of 0.3 m, each half a metre deep.
    let mut source = Fake::floor();
    for k in 0..6 {
        let x = 2.0 + 0.5 * f64::from(k);
        source = source.block([x, 0.0, 2.0], [8.0, 0.3 * f64::from(k + 1), 6.0]);
    }
    let grid = baked(&source, &settings());
    assert!(path(&grid, (0, 8), (14, 8)).is_some());
    let end = grid.ground_at(Cell::new(14, 8)).unwrap();
    assert!((end.y - 1.8).abs() < 1e-9);
}

#[test]
fn a_thing_thinner_than_a_cell_blocks_the_step_over_it() {
    let mut settings = settings();
    settings.cell_size = 2.0;
    // Between the centres 1 and 3, out of reach of both.
    let wall = Fake::floor().block([1.99, 0.0, 0.0], [2.01, 3.0, 8.0]);
    let grid = baked(&wall, &settings);
    assert!(grid.costs().iter().all(|&c| c == 1));
    assert!(!grid.is_step_open(Cell::new(0, 0), Cell::new(1, 0)));
    assert_eq!(path(&grid, (0, 0), (1, 0)), None);
    // The costs are those of the bare floor; the hashes are not.
    let bare = baked(&Fake::floor(), &settings);
    assert_ne!(grid.fingerprint(), bare.fingerprint());
    assert_ne!(grid.grid_hash(), bare.grid_hash());
    // A post on the corner of four cells blocks the two diagonals and no side.
    let post = Fake::floor().block([1.95, 0.0, 1.95], [2.05, 3.0, 2.05]);
    let grid = baked(&post, &settings);
    let [a, b, c, d] = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, z)| Cell::new(x, z));
    assert!(!grid.is_step_open(a, d) && !grid.is_step_open(d, a));
    assert!(!grid.is_step_open(b, c) && !grid.is_step_open(c, b));
    assert!(grid.is_step_open(a, b) && grid.is_step_open(a, c));
    assert!(grid.is_step_open(b, d) && grid.is_step_open(c, d));
    assert_eq!(path(&grid, (0, 0), (1, 1)).unwrap().len(), 3);
    // A needle beside the diagonal, 0.305 m from it: the agent touches it.
    let needle = Fake::floor().block([1.881, 0.0, 1.450], [1.884, 3.0, 1.453]);
    let grid = baked(&needle, &settings);
    assert!(!grid.is_step_open(a, d) && grid.is_step_open(b, c));
    // A post on a side step closes the two diagonals beside it, which it does not touch.
    let side = Fake::floor().block([1.95, 0.0, 0.95], [2.05, 3.0, 1.05]);
    let grid = baked(&side, &settings);
    assert!(!grid.is_step_open(a, b) && !grid.is_step_open(a, d) && !grid.is_step_open(b, c));
    assert!(grid.is_step_open(a, c) && grid.is_step_open(c, d) && grid.is_step_open(b, d));
    // A gap narrower than the agent in a floor that is there at both centres.
    let gap = Fake::default()
        .block([-1.0, -1.0, -1.0], [1.8, 0.0, 9.0])
        .block([2.2, -1.0, -1.0], [9.0, 0.0, 9.0]);
    let grid = baked(&gap, &settings);
    assert!(
        !grid.is_step_open(Cell::new(0, 0), Cell::new(1, 0)),
        "no ground"
    );
}

#[test]
fn a_ceiling_lower_than_the_agent_blocks() {
    let under = |height: f64| {
        let mut settings = settings();
        // The bounds end under the slab, so the rays start below it.
        settings.bounds.max.y = 1.5;
        let slab = Fake::floor().block([3.0, height, 0.0], [5.0, height + 0.2, 8.0]);
        path(&baked(&slab, &settings), (0, 8), (15, 8)).is_some()
    };
    assert!(under(1.9));
    assert!(!under(1.7));
    // On a slope the round end rests only a little higher than the ground below its centre.
    let mut settings = settings();
    settings.bounds.max.y = 2.0;
    let slab = ramp(20.0).block([6.0, 2.85, 0.0], [6.5, 3.0, 8.0]);
    assert!(open(&baked(&slab, &settings), 12, 8));
}

#[test]
fn bake_sees_only_the_layers_of_its_mask() {
    let wall = Solid::Box(Vec3::new(3.0, 0.0, 0.0), Vec3::new(5.0, 6.0, 8.0));
    let source = Fake::floor().solid(0b100, wall);
    let mut settings = settings();
    assert_eq!(path(&baked(&source, &settings), (0, 8), (15, 8)), None);
    settings.layers = 1;
    assert!(path(&baked(&source, &settings), (0, 8), (15, 8)).is_some());
}

/// Makes settings bad; it is given a NaN.
type Spoil = fn(&mut BakeSettings, f64);

#[test]
fn bad_bakes_are_refused_with_a_coded_error() {
    let jobs = JobSystem::new(1).unwrap();
    let nan = f64::NAN;
    let cases: [(&str, Spoil); 12] = [
        ("cell size", |s, _| s.cell_size = 0.0),
        ("cell size", |s, nan| s.cell_size = nan),
        ("bounds", |s, nan| s.bounds.max.y = nan),
        ("bounds", |s, _| s.bounds.max.x = s.bounds.min.x),
        ("bounds", |s, _| s.bounds.max.y = -2.0),
        ("cells", |s, _| s.cell_size = 1e-5),
        ("radius", |s, _| s.agent_radius = 0.0),
        ("height", |s, _| s.agent_height = 0.6),
        ("skin", |s, _| s.agent_skin = 0.0),
        ("step", |s, _| s.step_height = -0.1),
        ("slope", |s, _| s.max_slope = std::f64::consts::FRAC_PI_2),
        ("slope", |s, nan| s.max_slope = nan),
    ];
    for (what, spoil) in cases {
        let mut bad = settings();
        spoil(&mut bad, nan);
        let error = bake(&jobs, &Fake::floor(), &bad).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-NAV-0004", "{what}");
        assert!(error.to_string().contains(what), "{what}: {error}");
    }
    // An error of the source gets out, and a failed re-bake leaves the grid as it was.
    let broken = Fake {
        broken: true,
        ..Fake::floor()
    };
    assert!(bake(&jobs, &broken, &settings()).is_err());
    let mut grid = baked(&Fake::floor(), &settings());
    let before = grid.grid_hash();
    let area = settings().bounds;
    assert!(rebake(&jobs, &mut grid, &broken, area).is_err());
    let no_area = Aabb {
        min: Vec3::splat(nan),
        max: area.max,
    };
    let error = rebake(&jobs, &mut grid, &Fake::floor(), no_area).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-NAV-0004");
    assert_eq!(grid.grid_hash(), before);
    let mut by_hand = NavGrid::from_cells(Vec3::ZERO, 1.0, 2, 2, vec![1; 4]).unwrap();
    let error = rebake(&jobs, &mut by_hand, &Fake::floor(), area).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-NAV-0004");
}

#[test]
fn a_bake_covers_its_bounds_and_keeps_a_whole_number_of_cells() {
    let size = |length: f64, cell: f64| {
        let mut settings = settings();
        settings.bounds = Aabb::new(Vec3::new(0.0, -1.0, 0.0), Vec3::new(length, 1.0, 1.0));
        settings.cell_size = cell;
        baked(&Fake::floor(), &settings).width()
    };
    // 2.1 / 0.3 is a rounding above 7.
    assert_eq!(size(2.1, 0.3), 7);
    assert_eq!(size(1.0, 0.3), 4);
    assert_eq!(size(0.1, 0.3), 1);
}

fn blocks() -> impl Strategy<Value = Vec<[f64; 5]>> {
    let block = (
        0.0..8.0_f64,
        0.0..8.0_f64,
        0.1..2.0_f64,
        0.1..2.0_f64,
        0.05..2.0_f64,
    );
    prop::collection::vec(block.prop_map(<[f64; 5]>::from), 0..6)
}

/// A block on the floor: its corner (x, z), its size along x and z, its height.
fn add(source: Fake, [x, z, wide, deep, high]: [f64; 5]) -> Fake {
    source.block([x, 0.0, z], [x + wide, high, z + deep])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn rebake_of_an_area_equals_a_full_bake(
        world in blocks(),
        added in (0.0..7.0_f64, 0.0..7.0_f64, 0.1..1.5_f64, 0.1..1.5_f64, 0.05..2.0_f64),
        size in prop::sample::select(vec![0.2, 0.5, 1.5]),
    ) {
        let jobs = JobSystem::new(2).unwrap();
        let mut settings = settings();
        settings.cell_size = size;
        let added = <[f64; 5]>::from(added);
        let without = || world.iter().copied().fold(Fake::floor(), add);
        let with = || add(without(), added);
        let [x, z, wide, deep, high] = added;
        let area = Aabb::new(Vec3::new(x, 0.0, z), Vec3::new(x + wide, high, z + deep));
        let (before, after) = (baked(&without(), &settings), baked(&with(), &settings));
        let mut grid = before.clone();
        rebake(&jobs, &mut grid, &with(), area).unwrap();
        prop_assert_eq!(grid.grid_hash(), after.grid_hash());
        prop_assert_eq!(grid.fingerprint(), after.fingerprint());
        prop_assert_eq!(grid.regions(), after.regions());
        // And back: the block is taken away.
        rebake(&jobs, &mut grid, &without(), area).unwrap();
        prop_assert_eq!(grid.grid_hash(), before.grid_hash());
        // An area beside the grid changes nothing.
        let far = Aabb::new(Vec3::splat(100.0), Vec3::splat(101.0));
        rebake(&jobs, &mut grid, &with(), far).unwrap();
        prop_assert_eq!(grid.grid_hash(), before.grid_hash());
    }

    #[test]
    fn regions_of_a_baked_grid_are_what_paths_join(world in blocks(), a in 0..64_u32, b in 0..64_u32) {
        let mut settings = settings();
        settings.cell_size = 1.0;
        let grid = baked(&world.iter().copied().fold(Fake::floor(), add), &settings);
        let (from, to) = (grid.cell_at(a), grid.cell_at(b));
        // Reached by steps alone, without the regions.
        let mut reached = vec![from];
        let mut next = 0;
        while let Some(&at) = reached.get(next) {
            next += 1;
            for i in 0..64 {
                let cell = grid.cell_at(i);
                prop_assert_eq!(grid.is_step_open(at, cell), grid.is_step_open(cell, at));
                if grid.is_step_open(at, cell) && !reached.contains(&cell) {
                    reached.push(cell);
                }
            }
        }
        let joined = grid.cost(from) != Some(0) && reached.contains(&to);
        prop_assert_eq!(grid.regions().same_region(from, to), joined);
        let found = path(&grid, (from.x, from.z), (to.x, to.z));
        prop_assert_eq!(found.is_some(), joined);
        for pair in found.unwrap_or_default().windows(2) {
            prop_assert!(grid.is_step_open(pair[0], pair[1]));
        }
    }
}

/// A source without the block question: the bake tests every cell and step on its own. It is
/// the reference of the fast bake.
struct CellByCell<'a>(&'a Fake);

impl NavSource for CellByCell<'_> {
    fn ray_down(&self, from: Vec3, far: f64, layers: u32) -> Result<Option<NavHit>> {
        self.0.ray_down(from, far, layers)
    }

    fn capsule_overlaps(&self, capsule: NavCapsule, at: Vec3, layers: u32) -> Result<bool> {
        self.0.capsule_overlaps(capsule, at, layers)
    }

    fn capsule_down(
        &self,
        capsule: NavCapsule,
        from: Vec3,
        far: f64,
        layers: u32,
    ) -> Result<Option<NavHit>> {
        self.0.capsule_down(capsule, from, far, layers)
    }
}

/// Counts what the bake asks of a fake.
struct Counting<'a> {
    fake: &'a Fake,
    blocks: AtomicU32,
    answered: AtomicU32,
    fine: AtomicU32,
}

impl<'a> Counting<'a> {
    fn new(fake: &'a Fake) -> Self {
        Self {
            fake,
            blocks: AtomicU32::new(0),
            answered: AtomicU32::new(0),
            fine: AtomicU32::new(0),
        }
    }

    /// The questions about blocks, those answered, and the fine tests.
    fn counts(&self) -> (u32, u32, u32) {
        let read = |n: &AtomicU32| n.load(Ordering::Relaxed);
        (read(&self.blocks), read(&self.answered), read(&self.fine))
    }
}

impl NavSource for Counting<'_> {
    fn ray_down(&self, from: Vec3, far: f64, layers: u32) -> Result<Option<NavHit>> {
        self.fine.fetch_add(1, Ordering::Relaxed);
        self.fake.ray_down(from, far, layers)
    }

    fn capsule_overlaps(&self, capsule: NavCapsule, at: Vec3, layers: u32) -> Result<bool> {
        self.fine.fetch_add(1, Ordering::Relaxed);
        self.fake.capsule_overlaps(capsule, at, layers)
    }

    fn capsule_down(
        &self,
        capsule: NavCapsule,
        from: Vec3,
        far: f64,
        layers: u32,
    ) -> Result<Option<NavHit>> {
        self.fine.fetch_add(1, Ordering::Relaxed);
        self.fake.capsule_down(capsule, from, far, layers)
    }

    fn level_ground(&self, area: Aabb, capsule: NavCapsule, layers: u32) -> Result<Option<f64>> {
        self.blocks.fetch_add(1, Ordering::Relaxed);
        let answer = self.fake.level_ground(area, capsule, layers)?;
        self.answered
            .fetch_add(u32::from(answer.is_some()), Ordering::Relaxed);
        Ok(answer)
    }
}

/// Numbers from `low` to `high`, the same on every run.
struct Dice(u64);

impl Dice {
    fn between(&mut self, low: f64, high: f64) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        low + (high - low) * ((self.0 >> 40) as f64 / f64::from(1_u32 << 24))
    }

    /// The same on a raster of half metres half of the time, so edges lie on cell borders.
    fn place(&mut self, low: f64, high: f64) -> f64 {
        let at = self.between(low, high);
        if self.between(0.0, 1.0) < 0.5 {
            (at * 2.0).round() / 2.0
        } else {
            at
        }
    }
}

/// Floors (some overlapping at one height), low steps, walls, ceilings and a ramp, at random.
fn random_scene(seed: u64) -> Fake {
    let mut dice = Dice(seed);
    let high = dice.between(-0.5, 0.5);
    let mut scene = if seed.is_multiple_of(3) {
        // Two floors at one height, side by side or over each other.
        let seam = dice.place(2.0, 6.0);
        Fake::default()
            .block([-1.0, -1.0, -1.0], [seam, high, 9.0])
            .block([seam - dice.place(-0.1, 1.0), -0.9, -1.0], [9.0, high, 9.0])
    } else {
        Fake::default().block([-1.0, -1.0, -1.0], [9.0, high, 9.0])
    };
    for k in 0..seed % 7 {
        let (x, z) = (dice.place(-0.5, 8.0), dice.place(-0.5, 8.0));
        let (wide, deep) = (dice.place(0.1, 3.0), dice.place(0.1, 3.0));
        let (low, top) = match k % 3 {
            0 => (-1.0, high + dice.between(0.02, 0.6)),
            1 => (-1.0, high + 4.0),
            // A ceiling: under the top of the bounds it is a roof, over it only what hangs low.
            _ => (high + dice.between(1.2, 3.0), high + 3.2),
        };
        scene = scene.solid(
            1 << (k % 2),
            Solid::Box(
                Vec3::new(x, low, z),
                Vec3::new(x + wide, top.max(low + 0.1), z + deep),
            ),
        );
    }
    if seed % 4 == 1 {
        let (a, turn) = (dice.between(0.1, 1.0), dice.between(0.0, 6.0));
        let normal = Vec3::new(a.sin() * turn.cos(), a.cos(), a.sin() * turn.sin());
        let foot = Vec3::new(dice.place(1.0, 7.0), high, dice.place(1.0, 7.0));
        scene = scene.below(foot, normal);
    }
    scene
}

#[test]
fn block_bake_equals_the_cell_by_cell_bake() {
    let threads = [1, 3].map(|n| JobSystem::new(n).unwrap());
    let mut answered = 0;
    for seed in 0..500_u64 {
        let scene = random_scene(seed);
        let mut settings = settings();
        // 16, 27 and 12 cells a side: blocks whole and cut short.
        settings.cell_size = [0.5, 0.3, 0.7][seed as usize % 3];
        settings.bounds.max.y = [5.0, 2.4][seed as usize % 2];
        settings.layers = [u32::MAX, 1][seed as usize / 2 % 2];
        let slow = bake(&threads[0], &CellByCell(&scene), &settings).unwrap();
        for jobs in &threads {
            let counted = Counting::new(&scene);
            let fast = bake(jobs, &counted, &settings).unwrap();
            assert_eq!(fast.costs(), slow.costs(), "seed {seed}");
            let cells = fast.width() as usize * fast.height() as usize;
            assert_eq!(fast.cell_count(), cells, "seed {seed}");
            assert_eq!(fast.fingerprint(), slow.fingerprint(), "seed {seed}: steps");
            assert_eq!(fast.grid_hash(), slow.grid_hash(), "seed {seed}: heights");
            answered += counted.counts().1;
        }
    }
    assert!(answered > 10_000, "the fast way was taken {answered} times");
}

#[test]
fn a_source_without_the_block_question_bakes_as_before() {
    let scene = Fake::floor().block([3.0, 0.0, 2.0], [5.0, 3.0, 4.4]);
    let slow = baked(&scene, &settings());
    let plain = CellByCell(&scene);
    let whole = settings().bounds;
    let capsule = NavCapsule {
        half_height: 0.6,
        radius: REACH,
    };
    assert_eq!(plain.level_ground(whole, capsule, u32::MAX).unwrap(), None);
    let grid = bake(&JobSystem::new(1).unwrap(), &plain, &settings()).unwrap();
    assert_eq!(grid.grid_hash(), slow.grid_hash());
}

#[test]
fn open_floor_asks_one_question_a_block() {
    let jobs = JobSystem::new(1).unwrap();
    let count = |scene: &Fake, side: f64| {
        let counted = Counting::new(scene);
        let mut settings = settings();
        settings.bounds.max.x = side;
        settings.bounds.max.z = side;
        bake(&jobs, &counted, &settings).unwrap();
        counted.counts()
    };
    let floor = Fake::floor();
    assert_eq!(count(&floor, 8.0), (4, 4, 0), "16 by 16 cells");
    assert_eq!(count(&floor, 16.0), (16, 16, 0), "a tile of 32 by 32");
    assert_eq!(count(&floor, 8.5), (9, 9, 0), "a border of one cell");
    // A post touches one block of 8 cells, one of 4, one of 2 and one cell in it.
    let post = Fake::floor().block([0.5, 0.0, 0.5], [0.6, 3.0, 0.6]);
    let (blocks, answered, fine) = count(&post, 8.0);
    assert!(blocks == 4 + 3 * 4 && answered >= 9, "{blocks} {answered}");
    assert!((1..120).contains(&fine), "{fine} fine tests near the post");
}

#[test]
fn a_rebake_asks_only_inside_its_reach() {
    let grid = baked(&Fake::floor(), &settings());
    let area = Aabb::new(Vec3::new(3.0, 0.0, 4.0), Vec3::new(3.4, 1.0, 4.2));
    let reach = rebake_reach(&grid, area).unwrap().unwrap();
    // The agent's reach and a cell round the area, cut to the grid, and its reach again.
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{reach:?}");
    near(reach.min.x, 2.0 - 0.341);
    near(reach.max.x, 4.5 + 0.341);
    near(reach.min.z, 3.0 - 0.341);
    near(reach.max.z, 5.5 + 0.341);
    // From under the bounds to the head of an agent raised at their top.
    assert!(reach.min.y < -1.0 && reach.max.y > 5.0 + 1.8 + 0.35);
    let far = Aabb::new(Vec3::splat(100.0), Vec3::splat(101.0));
    assert_eq!(rebake_reach(&grid, far).unwrap(), None);
    // Nothing outside it counts.
    let outside = Fake::floor().block([4.9, 0.0, 0.0], [5.1, 3.0, 8.0]);
    let mut again = grid.clone();
    rebake(&JobSystem::new(1).unwrap(), &mut again, &outside, area).unwrap();
    assert_eq!(again.grid_hash(), grid.grid_hash());
}

/// A world of 35 by 20 m: 70 by 40 cells of half a metre, over six tiles.
fn wide() -> BakeSettings {
    let bounds = Aabb::new(Vec3::new(0.0, -1.0, 0.0), Vec3::new(35.0, 5.0, 20.0));
    BakeSettings::new(bounds, 0.5)
}

/// Puts walls in a world and takes them away, 100 times, and gives `check` the grid baked again
/// and the one of a full bake.
fn edits(seed: u64, threads: usize, check: impl Fn(&NavGrid, &NavGrid)) {
    let jobs = JobSystem::new(threads).unwrap();
    let mut dice = Dice(seed);
    let mut walls: Vec<(Vec3, Vec3)> = Vec::new();
    let world = |walls: &[(Vec3, Vec3)]| {
        let add = |scene: Fake, &(min, max): &(Vec3, Vec3)| scene.solid(1, Solid::Box(min, max));
        walls.iter().fold(Fake::floor(), add)
    };
    let mut grid = bake(&jobs, &world(&walls), &wide()).unwrap();
    for k in 0..100 {
        // Long thin walls, so that regions are cut and joined; one in three goes again.
        let changed = if k % 3 == 2 {
            walls.remove(dice.between(0.0, walls.len() as f64) as usize)
        } else {
            let (x, z) = (dice.place(0.0, 33.0), dice.place(0.0, 18.0));
            let long = dice.place(1.0, 14.0);
            let size = if k % 2 == 0 { (0.3, long) } else { (long, 0.3) };
            let max = Vec3::new(x + size.0, 3.0, z + size.1);
            walls.push((Vec3::new(x, 0.0, z), max));
            (Vec3::new(x, 0.0, z), max)
        };
        let scene = world(&walls);
        rebake(&jobs, &mut grid, &scene, Aabb::new(changed.0, changed.1)).unwrap();
        check(&grid, &bake(&jobs, &scene, &wide()).unwrap());
    }
    assert!(grid.regions().count() > 1, "seed {seed}: nothing was cut");
}

#[test]
fn rebaked_regions_equal_a_full_build() {
    for seed in 0..5 {
        edits(seed, [1, 3][seed as usize % 2], |grid, full| {
            assert_eq!(grid.regions(), full.regions());
            assert_eq!(*grid.regions(), Regions::build(grid));
        });
    }
}

#[test]
fn rebaked_fingerprint_equals_a_full_build() {
    for seed in 5..10 {
        edits(seed, [1, 3][seed as usize % 2], |grid, full| {
            assert_eq!(grid.fingerprint(), full.fingerprint());
            assert_eq!(grid.grid_hash(), full.grid_hash());
        });
    }
}

#[test]
fn a_wall_that_cuts_a_region_makes_two() {
    let jobs = JobSystem::new(1).unwrap();
    let mut grid = baked(&Fake::floor(), &wide());
    let (left, right) = (Cell::new(1, 1), Cell::new(68, 38));
    assert_eq!(grid.regions().count(), 1);
    // Along the border of two tiles, at x 16.
    let wall = Fake::floor().block([15.9, 0.0, -1.0], [16.1, 3.0, 21.0]);
    let area = Aabb::new(Vec3::new(15.9, 0.0, 0.0), Vec3::new(16.1, 3.0, 20.0));
    rebake(&jobs, &mut grid, &wall, area).unwrap();
    assert_eq!(grid.regions().count(), 2);
    assert!(!grid.regions().same_region(left, right));
    assert_eq!(path(&grid, (1, 1), (68, 38)), None);
    rebake(&jobs, &mut grid, &Fake::floor(), area).unwrap();
    assert_eq!(grid.regions().count(), 1);
}

#[test]
fn an_opened_door_joins_two_regions() {
    let jobs = JobSystem::new(1).unwrap();
    let frame = || {
        Fake::floor()
            .block([20.0, 0.0, -1.0], [20.2, 3.0, 15.0])
            .block([20.0, 0.0, 17.0], [20.2, 3.0, 21.0])
    };
    let shut = frame().block([20.0, 0.0, 15.0], [20.2, 3.0, 17.0]);
    let door = Aabb::new(Vec3::new(20.0, 0.0, 15.0), Vec3::new(20.2, 3.0, 17.0));
    let mut grid = baked(&shut, &wide());
    let (left, right) = (Cell::new(1, 1), Cell::new(68, 1));
    assert!(!grid.regions().same_region(left, right));
    rebake(&jobs, &mut grid, &frame(), door).unwrap();
    assert!(grid.regions().same_region(left, right));
    assert!(path(&grid, (1, 1), (68, 1)).is_some());
    rebake(&jobs, &mut grid, &shut, door).unwrap();
    assert!(!grid.regions().same_region(left, right));
}

#[test]
fn a_closed_step_over_a_tile_border_parts_two_regions() {
    // Cells of 2 m, so a thin wall between two centres leaves both cells open. The border of
    // the first two tiles is at 64 m.
    let thin = (63.99, 64.01);
    let along_x = Fake::floor().block([thin.0, 0.0, -1.0], [thin.1, 3.0, 9.0]);
    let along_z = Fake::floor().block([-1.0, 0.0, thin.0], [9.0, 3.0, thin.1]);
    for (wall, (wide, deep)) in [(along_x, (80.0, 8.0)), (along_z, (8.0, 80.0))] {
        let bounds = Aabb::new(Vec3::new(0.0, -1.0, 0.0), Vec3::new(wide, 5.0, deep));
        let grid = baked(&wall, &BakeSettings::new(bounds, 2.0));
        assert!(grid.costs().iter().all(|&c| c == 1));
        assert_eq!(grid.regions().count(), 2, "{wide} by {deep}");
    }
}
