//! The bake of a navigation grid from the static bodies of a scene (NAV-2) through Rapier, and
//! the promise of the grid: where it opens a step, the character controller walks it.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::PathBuf;

use atlas_core::Result;
use atlas_jobs::JobSystem;
use atlas_math::{Aabb, Quat, Vec3};
use atlas_nav::{
    bake, rebake, rebake_reach, BakeSettings, Cell, NavCapsule, NavGrid, NavHit, NavSource,
};
use atlas_physics::{
    BodyDesc, BodyKind, CharacterController, CharacterMove, CharacterSettings, CharacterState,
    QueryFilter, Shape,
};

use crate::nav::{agent_settings, NavColliders};
use crate::project::run_project;

fn slab(kind: BodyKind, center: [f64; 3], half: [f64; 3]) -> BodyDesc {
    let shape = Shape::Box {
        half_extents: half.into(),
    };
    BodyDesc::new(kind, shape, center.into())
}

fn solid(center: [f64; 3], half: [f64; 3]) -> BodyDesc {
    slab(BodyKind::Static, center, half)
}

/// A floor whose top is at height 0, wider than the bounds.
fn floor() -> BodyDesc {
    solid([0.0, -0.5, 0.0], [20.0, 0.5, 20.0])
}

/// The default character over 8 by 8 m round the origin, in half-metre cells.
fn settings() -> BakeSettings {
    let bounds = Aabb::new(Vec3::new(-4.0, -1.0, -4.0), Vec3::new(4.0, 6.0, 4.0));
    agent_settings(bounds, 0.5, &CharacterSettings::default()).unwrap()
}

fn baked(bodies: &[BodyDesc], settings: &BakeSettings) -> NavGrid {
    let world = NavColliders::new(bodies).unwrap();
    bake(&JobSystem::new(2).unwrap(), &world, settings).unwrap()
}

fn open_cells(grid: &NavGrid) -> usize {
    grid.costs().iter().filter(|&&c| c != 0).count()
}

#[test]
fn the_default_agent_is_the_default_character() {
    let from = settings();
    let own = BakeSettings::new(from.bounds, from.cell_size);
    assert!((own.agent_height - from.agent_height).abs() < 1e-12);
    let same = BakeSettings {
        agent_height: from.agent_height,
        ..own
    };
    assert_eq!(same, from);
    let sideways = CharacterSettings {
        up: Vec3::X,
        ..CharacterSettings::default()
    };
    let error = agent_settings(from.bounds, 0.5, &sideways).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PHYS-0002");
}

#[test]
fn bake_ignores_dynamic_bodies_by_layer() {
    let empty = baked(&[floor()], &settings());
    assert_eq!(open_cells(&empty), 256);
    let wall = |kind| slab(kind, [0.0, 1.0, 0.0], [0.5, 1.0, 4.0]);
    // Only what never moves is ground or a wall, whatever its layer.
    for kind in [BodyKind::Dynamic, BodyKind::Kinematic] {
        let grid = baked(&[floor(), wall(kind)], &settings());
        assert_eq!(grid.grid_hash(), empty.grid_hash(), "{kind:?}");
    }
    let mut sensor = wall(BodyKind::Static);
    sensor.colliders[0].sensor = true;
    let grid = baked(&[floor(), sensor], &settings());
    assert_eq!(grid.grid_hash(), empty.grid_hash(), "a sensor");
    // And of that, only what is on the layers of the mask.
    let mut other = wall(BodyKind::Static);
    other.colliders[0].layers = 0b100;
    let bodies = [floor(), other];
    assert!(open_cells(&baked(&bodies, &settings())) < 256);
    let mut first = settings();
    first.layers = 1;
    assert_eq!(baked(&bodies, &first).grid_hash(), empty.grid_hash());
}

#[test]
fn a_running_scene_is_baked_from_its_static_bodies() {
    let body = |id: &str, kind: &str, at: &str, half: &str| {
        format!(
            "{{ id: \"{id}\", transform: {{ position: [{at}] }}, \
             RigidBody: {{ kind: \"{kind}\", ccd: false }}, \
             Collider: {{ shape: \"box\", half_extents: {{ {half} }}, radius: 0.0, \
             half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, density: 1000.0 }} }},\n"
        )
    };
    let entities = [
        body(
            "ent_floor",
            "static",
            "0.0, -0.5, 0.0",
            "x: 20.0, y: 0.5, z: 20.0",
        ),
        body(
            "ent_wall1",
            "static",
            "0.0, 1.0, 0.0",
            "x: 0.5, y: 1.0, z: 2.0",
        ),
        body(
            "ent_crate",
            "dynamic",
            "2.0, 3.0, 0.0",
            "x: 0.5, y: 0.5, z: 0.5",
        ),
    ];
    let folder = Folder::new(&entities.concat());
    let mut run = run_project(&folder.0, |_| {}).unwrap();
    run.step().unwrap();
    let hash = |run: &crate::project::ProjectRun| {
        let world = NavColliders::of(run.physics().unwrap()).unwrap();
        let jobs = JobSystem::new(2).unwrap();
        bake(&jobs, &world, &settings()).unwrap().grid_hash()
    };
    let first = hash(&run);
    let same = [floor(), solid([0.0, 1.0, 0.0], [0.5, 1.0, 2.0])];
    assert_eq!(first, baked(&same, &settings()).grid_hash());
    // The crate falls and lies there: the grid does not change.
    for _ in 0..90 {
        run.step().unwrap();
    }
    assert_eq!(hash(&run), first);
}

/// A project folder in the temporary directory, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(entities: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("atlas-runtime-nav-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        let project = "//! atlas project 1\n{ name: \"level\", engine_api: \"0.1..0.2\", \
                       trust: \"full\", entry_scene: \"scenes/main.atl\", \
                       settings: \"settings.atl\" }\n";
        std::fs::write(dir.join("project.atl"), project).unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        let scene = format!("//! atlas scene 1\n{{ entities: [\n{entities}] }}\n");
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Numbers from 0 to 1, the same on every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 40) as f64 / f64::from(1_u32 << 24)
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.roll()
    }
}

/// A floor with low and high boxes and ramps of 10 to 60 degrees at random.
fn random_level(seed: u64) -> Vec<BodyDesc> {
    let mut dice = Dice(seed);
    let mut bodies = vec![floor()];
    for k in 0..9 {
        let (x, z) = (dice.between(-4.0, 4.0), dice.between(-4.0, 4.0));
        let (w, d) = (dice.between(0.1, 1.5), dice.between(0.1, 1.5));
        bodies.push(match k % 3 {
            0 => solid([x, 0.0, z], [w, dice.between(0.05, 0.5), d]),
            1 => solid([x, 1.0, z], [w, 1.0, d]),
            _ => {
                let mut ramp = solid([x, 0.0, z], [w + 0.5, 0.1, d + 1.0]);
                let turn = Quat::from_rotation_y(dice.between(0.0, 6.0));
                let rise = dice.between(10.0, 60.0).to_radians();
                ramp.rotation = (turn * Quat::from_rotation_x(rise)).normalize();
                ramp
            }
        });
    }
    bodies
}

#[test]
fn the_controller_walks_every_step_the_grid_opens() {
    let agent = CharacterSettings::default();
    let mover = CharacterController::new(agent).unwrap();
    let stands = Vec3::Y * (agent.half_height + agent.radius + agent.skin);
    let (filter, dt) = (QueryFilter::default(), 1.0 / 60.0);
    let (mut walked, mut climbed) = (0, 0);
    for seed in 0..12_u64 {
        let world = NavColliders::new(&random_level(seed)).unwrap();
        let mut settings = settings();
        settings.cell_size = [0.5, 0.3, 1.0][seed as usize % 3];
        let grid = bake(&JobSystem::new(2).unwrap(), &world, &settings).unwrap();
        let cells = grid.width() * grid.height();
        for from in (0..cells).map(|i| grid.cell_at(i)) {
            for to in (0..cells).map(|i| grid.cell_at(i)) {
                if !grid.is_step_open(from, to) {
                    continue;
                }
                let (start, end) = (grid.ground_at(from).unwrap(), grid.ground_at(to).unwrap());
                // A little above the ground, so it settles on what is under it.
                let mut state = CharacterState::new(start + stands + Vec3::Y * 0.1);
                for _ in 0..30 {
                    mover
                        .step(
                            world.backend(),
                            &mut state,
                            CharacterMove::default(),
                            dt,
                            filter,
                        )
                        .unwrap();
                }
                let mut left = f64::INFINITY;
                for _ in 0..90 {
                    let mut way = end - state.position;
                    way.y = 0.0;
                    left = way.length();
                    if left < 0.04 {
                        break;
                    }
                    let wanted = CharacterMove {
                        velocity: way / left * 2.0_f64.min(left / dt),
                        jump_speed: 0.0,
                        ..CharacterMove::default()
                    };
                    mover
                        .step(world.backend(), &mut state, wanted, dt, filter)
                        .unwrap();
                }
                assert!(
                    left < 0.04,
                    "seed {seed}: {from:?} to {to:?} stops {left} m short"
                );
                walked += 1;
                climbed += usize::from((end.y - start.y).abs() > 0.05);
            }
        }
    }
    assert!(
        walked > 10_000 && climbed > 1000,
        "{walked} walked, {climbed} climbed"
    );
}

#[test]
fn rebake_of_a_moved_wall_equals_a_full_bake() {
    let level = random_level(3);
    let mut moved = level.clone();
    let from = moved[2].position;
    moved[2].position = Vec3::new(-from.x, from.y, from.z + 0.7);
    let grid = baked(&level, &settings());
    let mut again = grid.clone();
    let (jobs, world) = (
        JobSystem::new(2).unwrap(),
        NavColliders::new(&moved).unwrap(),
    );
    let half = Vec3::new(1.5, 1.0, 1.5);
    for place in [from, moved[2].position] {
        rebake(
            &jobs,
            &mut again,
            &world,
            Aabb::from_center_half(place, half),
        )
        .unwrap();
    }
    let full = baked(&moved, &settings());
    assert_ne!(grid.grid_hash(), full.grid_hash());
    assert_eq!(again.grid_hash(), full.grid_hash());
}

#[test]
fn a_cell_under_the_open_sky_stands_on_the_roof() {
    // One level per cell: the top surface inside the bounds.
    let roof = solid([0.0, 3.0, 0.0], [4.0, 0.1, 4.0]);
    let grid = baked(&[floor(), roof.clone()], &settings());
    assert!((grid.ground_at(Cell::new(8, 8)).unwrap().y - 3.1).abs() < 1e-6);
    let mut below = settings();
    below.bounds.max.y = 2.5;
    let grid = baked(&[floor(), roof], &below);
    assert!(grid.ground_at(Cell::new(8, 8)).unwrap().y.abs() < 1e-6);
}

/// The static world without its answer about blocks: every cell and step is tested on its own.
struct CellByCell<'a>(&'a NavColliders);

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

#[test]
fn block_bake_on_rapier_equals_the_cell_by_cell_bake() {
    let threads = [1, 3].map(|n| JobSystem::new(n).unwrap());
    for seed in 0..120_u64 {
        let mut dice = Dice(seed);
        let mut level = random_level(seed);
        // The first pieces only, so there is open floor; some at one height with the floor.
        level.truncate(1 + seed as usize % 6);
        if seed.is_multiple_of(4) {
            let (x, z) = (dice.between(-3.0, 3.0), dice.between(-3.0, 3.0));
            level.push(solid([x, -0.25, z], [1.3, 0.25, 0.8]));
            // A roof the agent may or may not fit under.
            level.push(solid([z, dice.between(1.5, 2.5), x], [1.0, 0.1, 1.0]));
        }
        if seed % 5 == 1 {
            // A turned floor is level, and not a box along the axes.
            level[0].rotation = Quat::from_rotation_y(dice.between(0.1, 1.5));
        }
        let mut settings = settings();
        settings.cell_size = [0.5, 0.3, 0.7][seed as usize % 3];
        settings.bounds.max.y = [6.0, 1.4][seed as usize / 2 % 2];
        let world = NavColliders::new(&level).unwrap();
        let slow = bake(&threads[0], &CellByCell(&world), &settings).unwrap();
        for jobs in &threads {
            let fast = bake(jobs, &world, &settings).unwrap();
            assert_eq!(fast.costs(), slow.costs(), "seed {seed}");
            assert_eq!(fast.grid_hash(), slow.grid_hash(), "seed {seed}");
        }
    }
}

/// The answer of a world of `bodies` about the middle `half` metres round the origin.
fn level(bodies: &[BodyDesc], half: f64, layers: u32) -> Option<f64> {
    let area = Aabb::new(Vec3::new(-half, -1.0, -half), Vec3::new(half, 1.5, half));
    let agent = NavCapsule {
        half_height: 0.6,
        radius: 0.32,
    };
    let world = NavColliders::new(bodies).unwrap();
    world.level_ground(area, agent, layers).unwrap()
}

#[test]
fn a_low_ceiling_over_a_level_floor_is_not_open() {
    assert_eq!(level(&[floor()], 2.0, 1), Some(0.0));
    // Over the top of the rays too: the agent's head is at 1.84 m.
    for (low, open) in [(1.2, false), (1.6, false), (1.83, false), (1.9, true)] {
        let roof = solid([0.0, low + 0.1, 0.0], [0.2, 0.1, 0.2]);
        let answer = level(&[floor(), roof], 2.0, 1);
        assert_eq!(answer.is_some(), open, "a roof at {low}");
    }
    // Beside the area, nearer than the agent's reach and further.
    for (gap, open) in [(0.3, false), (0.4, true)] {
        let post = solid([2.0 + gap + 0.1, 1.0, 0.0], [0.1, 1.0, 0.1]);
        let answer = level(&[floor(), post], 2.0, 1);
        assert_eq!(answer.is_some(), open, "a post at {gap}");
    }
}

#[test]
fn two_floors_at_one_height_are_not_one_block() {
    let half = |x: f64| solid([x, -0.5, 0.0], [5.0, 0.5, 5.0]);
    assert_eq!(level(&[half(-5.0), half(5.0)], 2.0, 1), None);
    // Nor over each other, nor two colliders of one body.
    assert_eq!(level(&[floor(), half(0.0)], 2.0, 1), None);
    let mut both = floor();
    both.colliders.extend(half(0.0).colliders);
    assert_eq!(level(&[both.clone()], 2.0, 1), None);
    // One that ends under the floor does not count.
    both.colliders[1].position = Vec3::Y * -0.5;
    assert_eq!(level(&[both], 2.0, 1), Some(0.0));
}

#[test]
fn only_an_unturned_box_wider_than_the_area_is_level_ground() {
    let wide = |half: f64| [solid([0.0, -0.5, 0.0], [half, 0.5, half])];
    assert_eq!(level(&wide(2.4), 2.0, 1), Some(0.0));
    assert_eq!(level(&wide(2.3), 2.0, 1), None, "the agent reaches over it");
    let mut turned = floor();
    turned.rotation = Quat::from_rotation_y(0.1);
    assert_eq!(level(&[turned], 2.0, 1), None);
    let mut inner = floor();
    inner.colliders[0].rotation = Quat::from_rotation_x(0.1);
    assert_eq!(level(&[inner], 2.0, 1), None);
    let ball = BodyDesc::new(
        BodyKind::Static,
        Shape::Sphere { radius: 50.0 },
        Vec3::Y * -50.0,
    );
    assert_eq!(level(&[ball], 0.1, 1), None);
    // A floor over the top of the bounds, or under them, is none.
    let at = |y: f64| [solid([0.0, y, 0.0], [5.0, 0.5, 5.0])];
    assert_eq!(level(&at(1.2), 2.0, 1), None);
    assert_eq!(level(&at(-1.6), 2.0, 1), None);
    assert_eq!(level(&[], 2.0, 1), None);
}

#[test]
fn a_body_on_another_layer_does_not_spoil_a_block() {
    let mut post = solid([0.0, 1.0, 0.0], [0.1, 1.0, 0.1]);
    post.colliders[0].layers = 0b100;
    let mut both = floor();
    both.colliders.extend(post.colliders.clone());
    both.colliders[1].position = Vec3::Y * 1.5;
    for bodies in [vec![floor(), post.clone()], vec![both]] {
        assert_eq!(level(&bodies, 2.0, 1), Some(0.0));
        assert_eq!(level(&bodies, 2.0, 0b101), None);
        assert_eq!(level(&bodies, 2.0, 0b10), None, "no floor there");
    }
    post.colliders[0].layers = 1;
    post.colliders[0].sensor = true;
    assert_eq!(level(&[floor(), post.clone()], 2.0, 1), Some(0.0));
    let mut both = floor();
    both.colliders.extend(post.colliders);
    assert_eq!(level(&[both], 2.0, 1), Some(0.0), "a sensor of the floor");
}

#[test]
fn a_tile_reads_only_the_bodies_that_touch_it() {
    // A post in every two metres of a floor.
    let mut bodies = vec![floor()];
    for i in 0..400 {
        let (x, z) = (f64::from(i % 20) - 10.0, f64::from(i / 20) - 10.0);
        bodies.push(solid([x * 2.0, 1.0, z * 2.0], [0.1, 1.0, 0.1]));
    }
    let mut wide = settings();
    wide.bounds = Aabb::new(Vec3::new(-16.0, -1.0, -16.0), Vec3::new(16.0, 6.0, 16.0));
    let mut grid = baked(&bodies, &wide);
    bodies[1 + 10 * 20 + 10].position.x += 0.4;
    let area = Aabb::new(Vec3::new(-0.1, 0.0, -0.1), Vec3::new(0.5, 2.0, 0.1));
    let reach = rebake_reach(&grid, area).unwrap().unwrap();
    let world = NavColliders::touching(&bodies, reach).unwrap();
    // Those at x 0 (moved to 0.4), and the floor; the posts round them are 2 m away.
    assert_eq!(world.bodies(), 2);
    assert_eq!(NavColliders::new(&bodies).unwrap().bodies(), 401);
    let jobs = JobSystem::new(2).unwrap();
    rebake(&jobs, &mut grid, &world, area).unwrap();
    assert_eq!(grid.grid_hash(), baked(&bodies, &wide).grid_hash());
}

#[test]
fn rebake_over_the_bodies_of_the_tile_equals_a_full_bake() {
    let jobs = JobSystem::new(2).unwrap();
    for seed in 0..60_u64 {
        let mut dice = Dice(seed);
        let before = random_level(seed);
        let mut after = before.clone();
        after[1].position.x = dice.between(-4.0, 4.0);
        after[1].position.z = dice.between(-4.0, 4.0);
        let mut grid = baked(&before, &settings());
        let half = Vec3::new(1.5, 1.0, 1.5);
        let old = Aabb::from_center_half(before[1].position, half);
        let area = old.union(&Aabb::from_center_half(after[1].position, half));
        let reach = rebake_reach(&grid, area).unwrap().unwrap();
        let world = NavColliders::touching(&after, reach).unwrap();
        rebake(&jobs, &mut grid, &world, area).unwrap();
        let full = baked(&after, &settings());
        assert_eq!(grid.grid_hash(), full.grid_hash(), "seed {seed}");
    }
}
