//! What a row of our solver should hold, and in which precision (PH-23). Not part of the product.
//!
//! It runs the contacts and the method of the `own` backend, for cubes on one ground, with the
//! solver written once for any precision and any number of contacts side by side, and compares it
//! with that backend, whose rows are today's. Bodies keep their places in `Real` in every build;
//! what a row holds is a difference, so only that is narrowed.
//!
//! `cargo run --release -p atlas-physics --example precision_spike -- <speed | small | error>
//! [part of a name] [smooth]`; the answer is in `docs/design/space-physics/physics-engine.md` section 8.

#![expect(
    clippy::many_single_char_names,
    clippy::inline_always,
    reason = "short names are those of the formulas, and a call would undo the wide instructions"
)]

use std::sync::atomic::{AtomicU32, AtomicU64};
use std::time::Duration;

use atlas_core::Result;
use atlas_math::{Real, Vec3};
use atlas_physics::own::{OwnBackend, Stage};
use atlas_physics::{BodyDesc, BodyKind, PhysicsBackend, PhysicsSettings, Shape};

#[path = "precision_spike/framed.rs"]
mod framed;
#[path = "precision_spike/lanes.rs"]
mod lanes;
#[path = "precision_spike/movers.rs"]
mod movers;
#[path = "../tests/own/pile_scene.rs"]
mod pile_scene;
#[path = "precision_spike/rows.rs"]
mod rows;
#[path = "precision_spike/world.rs"]
mod world;

use framed::Framed;
use movers::{Pairs, Plain, Words};
use rows::{solve, Row, Solve, PARTS};
use world::{Place, World, PER_METRE};

type Wide64 = Plain<f64>;
type Narrow = Plain<f32>;

/// The solvers that are compared, by name.
const KINDS: [(&str, Solve); 17] = [
    ("f64 x1", solve::<f64, Wide64, Row<f64, 1>, 1>),
    ("f64 x4", solve::<f64, Wide64, Row<f64, 4>, 4>),
    ("f64 x8", solve::<f64, Wide64, Row<f64, 8>, 8>),
    ("f32 x1", solve::<f32, Narrow, Row<f32, 1>, 1>),
    ("f32 x4", solve::<f32, Narrow, Row<f32, 4>, 4>),
    ("f32 x8", solve::<f32, Narrow, Row<f32, 8>, 8>),
    ("f64 x1 framed", solve::<f64, Wide64, Framed<f64, 1>, 1>),
    ("f64 x4 framed", solve::<f64, Wide64, Framed<f64, 4>, 4>),
    ("f64 x8 framed", solve::<f64, Wide64, Framed<f64, 8>, 8>),
    ("f32 x1 framed", solve::<f32, Narrow, Framed<f32, 1>, 1>),
    ("f32 x4 framed", solve::<f32, Narrow, Framed<f32, 4>, 4>),
    ("f32 x8 framed", solve::<f32, Narrow, Framed<f32, 8>, 8>),
    (
        "f64 x4 framed, words",
        solve::<f64, Words<AtomicU64>, Framed<f64, 4>, 4>,
    ),
    (
        "f32 x4 framed, words",
        solve::<f32, Words<AtomicU32>, Framed<f32, 4>, 4>,
    ),
    (
        "f32 x8 framed, words",
        solve::<f32, Words<AtomicU32>, Framed<f32, 8>, 8>,
    ),
    (
        "f32 x4 framed, pairs",
        solve::<f32, Pairs, Framed<f32, 4>, 4>,
    ),
    (
        "f32 x8 framed, pairs",
        solve::<f32, Pairs, Framed<f32, 8>, 8>,
    ),
]; // fixed: the rows of the table

/// The steps a pile makes before it is measured, and those that are: as `benches/pile.rs`.
const START: usize = 30; // fixed: by then it slumps, in full contact
const TIMED: usize = 30; // fixed: steps 31 to 60
/// Ten seconds.
const LONG: usize = 600; // fixed: what the package asks for
/// By what part of itself a gap is closed too far, or not far enough, to see what the solver
/// makes of a rounding in `f64`.
const NOISE: Real = 1.0e-12; // fixed: some thousand roundings of `f64`

/// Unit cubes of these densities, each on the one before, on a ground.
fn tower(densities: &[Real]) -> Vec<BodyDesc> {
    let slab = Shape::Box {
        half_extents: Vec3::new(50.0, 0.5, 50.0),
    };
    let mut descs = vec![BodyDesc::new(BodyKind::Static, slab, -0.5 * Vec3::Y)];
    let mut height = 0.5;
    for density in densities {
        let cube = Shape::Box {
            half_extents: Vec3::splat(0.5),
        };
        let mut desc = BodyDesc::new(BodyKind::Dynamic, cube, height * Vec3::Y);
        desc.colliders[0].material.density = *density;
        descs.push(desc);
        height += 1.0;
    }
    descs
}

/// The solvers whose errors are told.
const WIDE_KIND: &str = "f64 x4 framed"; // fixed: a name of `KINDS`
const NARROW_KIND: &str = "f32 x8 framed"; // fixed: a name of `KINDS`

/// The solver of a name; the first for a name that is none, which the tests refuse.
fn solver(name: &str) -> Solve {
    let named = KINDS.iter().find(|kind| kind.0 == name);
    named.unwrap_or(&KINDS[0]).1
}

/// The world after so many steps, its bodies told from `origin`.
fn run(mut world: World, origin: Vec3, solve: Solve, steps: usize) -> Result<World> {
    for _ in 0..steps {
        world.step(solve)?;
    }
    for place in &mut world.places {
        place.position -= origin;
    }
    Ok(world)
}

/// The farthest any body is from where it is in the other.
fn farthest(a: &[Place], b: &[Place]) -> Real {
    let apart = |(a, b): (&Place, &Place)| ((a.position - b.position) + (a.rest - b.rest)).length();
    a.iter().zip(b).map(apart).fold(0.0, Real::max)
}

fn ms(times: &[Duration]) -> f64 {
    times.iter().sum::<Duration>().as_secs_f64() * 1e3 / times.len() as f64
}

/// The mean over the timed steps of the fastest of `rounds`, in ms. Every solver solves the same
/// steps from the same state, in turns.
fn speed((across, along): (u8, u8), rounds: usize, only: &str, smooth: bool) -> Result<()> {
    let descs = pile_scene::descs(across, along, false);
    let mut world = World::new(&descs, Vec3::ZERO)?;
    world.smooth = smooth;
    let lead = solver(WIDE_KIND);
    for _ in 0..START {
        world.step(lead)?;
    }
    let mut fastest = vec![[[Duration::MAX; TIMED]; PARTS.len()]; KINDS.len()];
    let mut contacts = 0;
    for step in 0..TIMED {
        world.find_contacts()?;
        contacts = world.contacts.len();
        let saved = (world.places.clone(), world.contacts.clone());
        for _ in 0..rounds {
            for (least, (name, solve)) in fastest.iter_mut().zip(KINDS) {
                if !name.contains(only) {
                    continue;
                }
                for (least, part) in least.iter_mut().zip(solve(&mut world)) {
                    least[step] = least[step].min(part);
                }
                world.places.clone_from(&saved.0);
                world.contacts.clone_from(&saved.1);
            }
        }
        lead(&mut world);
    }
    let mut stages = [[Duration::MAX; TIMED]; 2];
    for _ in 0..rounds.div_ceil(2) {
        let mut engine = OwnBackend::with_threads(PhysicsSettings::default(), 1)?;
        for desc in &descs {
            engine.add_body(desc)?;
        }
        for step in 0..START + TIMED {
            engine.step()?;
            for (least, stage) in stages.iter_mut().zip([Stage::Solve, Stage::Contacts]) {
                if let Some(least) = step.checked_sub(START).map(|step| &mut least[step]) {
                    *least = engine.stage_time(stage).min(*least);
                }
            }
        }
    }
    println!(
        "{} bodies, {contacts} contacts; the backend: solve {:.2} ms, contacts {:.2} ms",
        descs.len(),
        ms(&stages[0]),
        ms(&stages[1])
    );
    println!("  {:20}      all, of it {}", "", PARTS.join(", "));
    for (least, (name, _)) in fastest.iter().zip(KINDS) {
        if name.contains(only) {
            let parts = least.each_ref().map(|part| ms(part));
            let all: f64 = parts.iter().sum();
            let parts = parts.map(|part| format!("{part:7.2}")).concat();
            println!("  {name:20} {all:8.2}{parts}");
        }
    }
    Ok(())
}

/// What a scene ends as, and how far from the end in `f64` that is.
fn end(name: &str, world: &World, other: &World) {
    let bodies = &world.places[1..];
    let mean = bodies.iter().map(|p| p.position.y).sum::<Real>() / bodies.len() as Real;
    let fast = bodies.iter().map(|p| p.linear.length());
    let deep = world.contacts.iter().flat_map(|c| &c.points[..c.len]);
    println!("  {name:16} farthest {:9.2e} m, mean height {mean:.9} m, fastest {:8.1e} m/s, deepest {:.3e} m",
        farthest(&world.places, &other.places),
        fast.fold(0.0, Real::max),
        deep.map(|p| -p.separation).fold(0.0, Real::max),
    );
}

/// How far the velocity of any body is from that of [`WIDE_KIND`] after one step from the same
/// state, in the middle one and the worst of the first steps of a pile: no chaos, only what the
/// solver makes of a rounding.
fn one_step(descs: &[BodyDesc], name: &str, noise: Real, smooth: bool) -> Result<[Real; 2]> {
    let (wide, solve) = (solver(WIDE_KIND), solver(name));
    let mut world = World::new(descs, Vec3::ZERO)?;
    world.smooth = smooth;
    let mut speeds = Vec::new();
    for _ in 0..START + TIMED {
        world.find_contacts()?;
        let saved = (world.places.clone(), world.contacts.clone());
        world.noise = noise;
        solve(&mut world);
        let ours = std::mem::replace(&mut world.places, saved.0);
        world.contacts = saved.1;
        world.noise = 0.0;
        wide(&mut world);
        let apart = ours.iter().zip(&world.places);
        let apart = apart.map(|(a, b)| a.linear.distance(b.linear));
        speeds.push(apart.fold(0.0, Real::max));
    }
    speeds.sort_unstable_by(Real::total_cmp);
    Ok([speeds[speeds.len() / 2], speeds[speeds.len() - 1]])
}

/// The error of `f32` against `f64` after 10 s, near and far, and in one step; with the springs
/// of the backend and with those that have no jump.
fn error(smooth: bool) -> Result<()> {
    let pile = pile_scene::descs(10, 10, false);
    let scenes = [
        ("1 000 on 1", tower(&[1.0, 1000.0])),
        ("ten cubes", tower(&[1.0; 10])),
        ("pile of 1 000", pile.clone()),
    ];
    for (name, descs) in scenes {
        println!("{name}, after {LONG} steps, smooth {smooth}:");
        let ends = |descs: &[BodyDesc], far: Real, name: &str, noise: Real| {
            let origin = Vec3::new(far, -far, far);
            let mut world = World::new(descs, origin)?;
            (world.smooth, world.noise) = (smooth, noise);
            run(world, origin, solver(name), LONG)
        };
        let expected = ends(&descs, 0.0, WIDE_KIND, 0.0)?;
        end("f64", &expected, &expected);
        let mut nudged = descs.clone();
        // One step of the grid of places.
        nudged[1].position += PER_METRE.recip() * (Vec3::X + Vec3::Y);
        end(
            "f64, nudged",
            &ends(&nudged, 0.0, WIDE_KIND, 0.0)?,
            &expected,
        );
        end(
            "f64, rounded",
            &ends(&descs, 0.0, WIDE_KIND, NOISE)?,
            &expected,
        );
        let near = ends(&descs, 0.0, NARROW_KIND, 0.0)?;
        end("f32", &near, &expected);
        for far in [1.0e7, 1.0e9] {
            let same = ends(&descs, far, NARROW_KIND, 0.0)?.places == near.places;
            println!("  f32 at {:.0} km: same bits {same}", far / 1000.0);
        }
    }
    println!("off in one step of the pile, in the middle one and the worst, smooth {smooth}:");
    for (name, noise) in [
        (NARROW_KIND, 0.0),
        (WIDE_KIND, NOISE),
        (WIDE_KIND, 1.0e-7),
        (WIDE_KIND, -1.0e-7),
    ] {
        let [middle, worst] = one_step(&pile, name, noise, smooth)?;
        println!("  {name}, gaps closed by {noise:e} too much: {middle:.1e} and {worst:.1e} m/s");
    }
    Ok(())
}

fn main() -> Result<()> {
    println!(
        "bytes a contact: f64 {}, f32 {}; framed: f64 {}, f32 {}",
        size_of::<Row<f64, 4>>() / 4,
        size_of::<Row<f32, 4>>() / 4,
        size_of::<Framed<f64, 4>>() / 4,
        size_of::<Framed<f32, 4>>() / 4
    );
    let words: Vec<_> = std::env::args().skip(1).collect();
    let word = |i: usize| words.get(i).map_or("", String::as_str);
    let (what, only, smooth) = (word(0), word(1), word(2) == "smooth");
    if what != "error" {
        speed((10, 10), 9, only, smooth)?;
    }
    if what != "error" && what != "small" {
        speed((50, 40), 3, only, smooth)?;
    }
    if what != "speed" && what != "small" {
        error(false)?;
        error(true)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: bool = Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS;

    fn scenes() -> [Vec<BodyDesc>; 3] {
        let pile = pile_scene::descs(3, 3, false);
        [tower(&[1.0; 4]), tower(&[1.0, 1000.0]), pile]
    }

    fn run(descs: &[BodyDesc], origin: Vec3, name: &str) -> Vec<Place> {
        assert!(KINDS.iter().any(|kind| kind.0 == name), "{name}");
        let world = World::new(descs, origin).unwrap();
        super::run(world, origin, solver(name), 60).unwrap().places
    }

    /// The backend itself is the reference.
    #[test]
    fn both_builds_solve_the_same_scene() {
        for descs in scenes() {
            let mut engine = OwnBackend::new(PhysicsSettings::default()).unwrap();
            let ids = descs.iter().map(|desc| engine.add_body(desc).unwrap());
            let ids: Vec<_> = ids.collect();
            for _ in 0..60 {
                engine.step().unwrap();
            }
            for (name, most) in [
                ("f64 x4", 1e-6),
                ("f64 x4 framed", 1e-6),
                ("f32 x8", 1e-3),
                ("f32 x8 framed", 1e-3),
            ] {
                let ours = run(&descs, Vec3::ZERO, name);
                let error = ours.iter().zip(&ids).map(|(place, id)| {
                    let expected = engine.body(*id).unwrap().position;
                    place.position.distance(expected)
                });
                let error = error.fold(0.0, Real::max);
                println!("{name}, {} bodies: {error:e}", descs.len());
                let most = if WIDE { most } else { 1e-2 };
                assert!(error < most, "{name}, {} bodies: {error}", descs.len());
            }
        }
    }

    #[test]
    fn contacts_side_by_side_have_the_bits_of_one_by_one() {
        for descs in scenes() {
            for [one, four, eight] in [
                ["f64 x1", "f64 x4", "f64 x8"],
                ["f32 x1", "f32 x4", "f32 x8"],
                ["f64 x1 framed", "f64 x4 framed", "f64 x8 framed"],
                ["f32 x1 framed", "f32 x4 framed", "f32 x8 framed"],
            ] {
                let expected = run(&descs, Vec3::ZERO, one);
                assert!(
                    expected[1].position.y != descs[1].position.y,
                    "nothing moved"
                );
                for name in [four, eight] {
                    assert_eq!(run(&descs, Vec3::ZERO, name), expected, "{name}");
                }
            }
        }
    }

    /// What `f32` costs is the jump of the springs at a gap of zero, not its digits.
    #[test]
    fn springs_without_a_jump_leave_a_rounding() {
        let pile = pile_scene::descs(5, 5, false);
        let worst = |smooth| one_step(&pile, NARROW_KIND, 0.0, smooth).unwrap()[1];
        let (jumps, smooth) = (worst(false), worst(true));
        assert!(smooth < 1e-5, "{smooth}");
        assert!(!WIDE || jumps > 10.0 * smooth, "{jumps} {smooth}");
    }

    /// They let a body fall until it touches, as those of the backend do.
    #[test]
    fn springs_without_a_jump_land_like_those_with_it() {
        let mut cube = tower(&[1.0]);
        cube[1].position.y += 0.015;
        let [with, without] = [false, true].map(|smooth| {
            let mut world = World::new(&cube, Vec3::ZERO).unwrap();
            world.smooth = smooth;
            let world = super::run(world, Vec3::ZERO, solver(WIDE_KIND), 3).unwrap();
            assert!(world.places[1].position.y < 0.505, "it has not fallen");
            world.places
        });
        let error = farthest(&with, &without);
        assert!(error < 1e-6, "{error}");
    }

    /// At 10 000 km and at 1 000 000 km.
    #[test]
    fn the_error_far_away_is_reported() {
        if !WIDE {
            return;
        }
        for descs in scenes() {
            for name in ["f64 x4", "f32 x8", "f64 x4 framed", "f32 x8 framed"] {
                let near = run(&descs, Vec3::ZERO, name);
                for far in [1.0e7, 1.0e9] {
                    let there = run(&descs, Vec3::new(far, -far, far), name);
                    assert_eq!(there, near, "{name} at {far}");
                }
            }
        }
    }
}
