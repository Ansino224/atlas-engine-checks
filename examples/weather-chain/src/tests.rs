//! Tests of the fabric and of the water cycle.

use atlas_core::Result;
use atlas_math::Seed;
use atlas_sim::{SimConfig, Simulation};
use proptest::prelude::*;

use crate::fabric::{Fabric, Field, FieldSystem, Fields};
use crate::weather::{
    build, fabric, flux, initial_fields, total_water, Evaporation, Humidity, Params, Rain, Soil,
    Surface,
};

fn params(width: usize, height: usize, seed: u64) -> Params {
    Params {
        width,
        height,
        seed,
    }
}

fn run(params: &Params, threads: usize, ticks: usize) -> Simulation {
    let mut sim = build(params, threads).unwrap();
    for _ in 0..ticks {
        sim.step().unwrap();
    }
    sim
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-12
}

fn fields(sim: &Simulation) -> &Fields {
    sim.resources.get::<Fields>().unwrap()
}

#[test]
fn the_total_water_of_the_cycle_is_conserved() {
    let p = params(32, 24, 7);
    let before = total_water(&initial_fields(&p).unwrap());
    let sim = run(&p, 2, 600);
    let f = fields(&sim);
    let drift = (total_water(f) - before).abs() / before;
    assert!(drift < 1e-9, "water drift {drift:e}");
    for (name, values) in [
        ("humidity", f.values::<Humidity>()),
        ("surface", f.values::<Surface>()),
        ("soil", f.values::<Soil>()),
    ] {
        assert!(
            values.iter().all(|v| *v >= -1e-9 && v.is_finite()),
            "{name} went negative or not finite"
        );
    }
}

#[test]
fn the_cycle_is_alive_water_evaporates_rains_and_changes_places() {
    let p = params(32, 24, 7);
    let start = initial_fields(&p).unwrap();
    let mut sim = build(&p, 1).unwrap();
    let (mut evaporated, mut rained) = (0.0, 0.0);
    for _ in 0..600 {
        sim.step().unwrap();
        let f = fields(&sim);
        evaporated += f.sum::<Evaporation>();
        rained += f.sum::<Rain>();
    }
    assert!(evaporated > 1.0, "nothing evaporated: {evaporated}");
    assert!(rained > 1.0, "it never rained: {rained}");
    let end = fields(&sim);
    assert_ne!(end.hash(), start.hash());
    assert!(
        (end.sum::<Surface>() - start.sum::<Surface>()).abs() > 1e-3,
        "surface water did not change"
    );
}

#[test]
fn the_result_is_identical_on_any_number_of_threads() {
    // An odd size, so the rows do not divide evenly between threads.
    let p = params(37, 29, 11);
    let reference = fields(&run(&p, 1, 150)).hash();
    for threads in [2, 3, 8] {
        assert_eq!(
            fields(&run(&p, threads, 150)).hash(),
            reference,
            "{threads} threads"
        );
    }
}

#[test]
fn the_seed_decides_the_outcome_and_the_same_seed_repeats_it() {
    let a = fields(&run(&params(16, 16, 1), 1, 50)).hash();
    assert_eq!(a, fields(&run(&params(16, 16, 1), 1, 50)).hash());
    assert_ne!(a, fields(&run(&params(16, 16, 2), 1, 50)).hash());
}

#[test]
fn the_order_is_derived_from_the_declarations() {
    let p = params(4, 4, 1);
    let mut sim = Simulation::new(SimConfig {
        seed: Seed::new(1),
        rate_hz: 64,
        threads: 1,
    })
    .unwrap();
    fabric()
        .build(&mut sim, &initial_fields(&p).unwrap())
        .unwrap();
    let order: Vec<_> = sim.schedule().unwrap().order().to_vec();
    let at = |name: &str| order.iter().position(|n| *n == name).unwrap();
    assert_eq!(order.len(), 9);
    assert_eq!(at("sun"), 0, "{order:?}");
    assert_eq!(at("vegetation"), 8, "{order:?}");
    for flow in ["evaporation", "transpiration", "rain", "infiltration"] {
        for store in ["atmosphere", "surface", "soil"] {
            assert!(at(flow) < at(store), "{flow} before {store}: {order:?}");
        }
    }
    assert!(at("soil") < at("vegetation"));
}

struct X;
impl Field for X {
    const NAME: &'static str = "x";
    const UNIT: &'static str = "u";
}
struct Same;
impl Field for Same {
    const NAME: &'static str = "same";
    const UNIT: &'static str = "u";
}
struct Late;
impl Field for Late {
    const NAME: &'static str = "late";
    const UNIT: &'static str = "u";
}
struct Early;
impl Field for Early {
    const NAME: &'static str = "early";
    const UNIT: &'static str = "u";
}

fn one_cell() -> (Simulation, Fields) {
    let sim = Simulation::new(SimConfig {
        seed: Seed::new(1),
        rate_hz: 64,
        threads: 1,
    })
    .unwrap();
    let mut fields = Fields::new(1, 1).unwrap();
    for result in [
        fields.insert::<X>(|_, _| 0.0),
        fields.insert::<Same>(|_, _| 0.0),
        fields.insert::<Late>(|_, _| 0.0),
        fields.insert::<Early>(|_, _| 0.0),
    ] {
        result.unwrap();
    }
    (sim, fields)
}

fn counter() -> FieldSystem {
    FieldSystem::new("counter", |ctx, fields| {
        fields.update::<X>(ctx.jobs, |f, _, row| row[0] = f.values::<X>()[0] + 1.0)
    })
    .owns::<X>()
}

#[test]
fn a_same_tick_read_sees_the_new_value_and_a_previous_read_sees_the_old_one() {
    let (mut sim, fields) = one_cell();
    let mut fabric = Fabric::new();
    fabric.add(counter());
    fabric.add(
        FieldSystem::new("now", |ctx, fields| {
            fields.update::<Same>(ctx.jobs, |f, _, row| row[0] = f.values::<X>()[0])
        })
        .owns::<Same>()
        .reads::<X>(),
    );
    fabric.add(
        FieldSystem::new("before", |ctx, fields| {
            fields.update::<Early>(ctx.jobs, |f, _, row| row[0] = f.values::<X>()[0])
        })
        .owns::<Early>()
        .reads_previous::<X>(),
    );
    fabric.build(&mut sim, &fields).unwrap();
    sim.resources.insert(fields);
    for tick in 1..=3 {
        sim.step().unwrap();
        let f = fields_of(&sim);
        assert!(near(f.values::<X>()[0], f64::from(tick)));
        assert!(
            near(f.values::<Same>()[0], f64::from(tick)),
            "same-tick read"
        );
        assert!(
            near(f.values::<Early>()[0], f64::from(tick - 1)),
            "previous read"
        );
    }
}

fn fields_of(sim: &Simulation) -> &Fields {
    fields(sim)
}

#[test]
fn two_owners_of_one_field_are_refused_naming_both() {
    let (mut sim, fields) = one_cell();
    let mut fabric = Fabric::new();
    fabric.add(counter());
    fabric.add(FieldSystem::new("second", |_, _| Ok(())).owns::<X>());
    let error = fabric.build(&mut sim, &fields).unwrap_err().to_string();
    assert!(
        error.contains("two owners") && error.contains("counter") && error.contains("second"),
        "{error}"
    );
}

#[test]
fn a_field_that_does_not_exist_is_refused_when_building() {
    let (mut sim, _) = one_cell();
    let empty = Fields::new(1, 1).unwrap();
    let mut fabric = Fabric::new();
    fabric.add(counter());
    let error = fabric.build(&mut sim, &empty).unwrap_err().to_string();
    assert!(error.contains("does not exist"), "{error}");

    let (mut sim, fields) = one_cell();
    let mut fabric = Fabric::new();
    fabric.add(FieldSystem::new("reader", |_, _| Ok(())).reads::<crate::weather::Height>());
    let error = fabric.build(&mut sim, &fields).unwrap_err().to_string();
    assert!(error.contains("reads the field `height`"), "{error}");
}

#[test]
fn a_cycle_of_same_tick_reads_is_refused_and_a_previous_read_breaks_it() {
    let make = |delay: bool| {
        let (mut sim, fields) = one_cell();
        let mut fabric = Fabric::new();
        fabric.add(
            FieldSystem::new("a", |_, _| Ok(()))
                .owns::<Same>()
                .reads::<Late>(),
        );
        let b = FieldSystem::new("b", |_, _| Ok(())).owns::<Late>();
        fabric.add(if delay {
            b.reads_previous::<Same>()
        } else {
            b.reads::<Same>()
        });
        fabric.build(&mut sim, &fields)
    };
    let error = make(false).unwrap_err().to_string();
    assert!(error.contains("cycle"), "{error}");
    make(true).unwrap();
}

#[test]
fn reading_what_you_own_is_refused_and_a_name_is_used_once() {
    let (mut sim, fields) = one_cell();
    let mut fabric = Fabric::new();
    fabric.add(counter().reads::<X>());
    let error = fabric.build(&mut sim, &fields).unwrap_err().to_string();
    assert!(error.contains("which it owns"), "{error}");

    let (mut sim, fields) = one_cell();
    let mut fabric = Fabric::new();
    fabric.add(counter());
    fabric.add(FieldSystem::new("counter", |_, _| Ok(())).owns::<Same>());
    let error = fabric.build(&mut sim, &fields).unwrap_err().to_string();
    assert!(error.contains("two systems are called"), "{error}");
}

#[test]
fn the_schema_lists_every_field_with_its_unit() {
    let fields = initial_fields(&params(2, 2, 1)).unwrap();
    let schema = fields.schema();
    assert_eq!(schema.len(), 10);
    assert!(schema.contains(&("humidity", "kg/cell")));
    assert!(schema.contains(&("rain", "kg/cell/tick")));
    assert!(schema.windows(2).all(|w| w[0].0 < w[1].0), "sorted by name");
}

#[test]
fn inserting_a_field_twice_or_an_empty_grid_is_refused() {
    let mut fields = Fields::new(2, 2).unwrap();
    fields.insert::<X>(|_, _| 1.0).unwrap();
    assert!(fields.insert::<X>(|_, _| 2.0).is_err());
    assert!(Fields::new(0, 3).is_err());
    assert!(Fields::new(3, 0).is_err());
    assert!(near(fields.sum::<X>(), 4.0));
    assert!(fields.values::<Same>().is_empty());
}

#[test]
fn the_hash_sees_every_cell_of_every_field_and_treats_zeros_alike() {
    let build = |value: f64, cell: usize| {
        let mut fields = Fields::new(3, 3).unwrap();
        fields
            .insert::<X>(|x, y| if y * 3 + x == cell { value } else { 0.0 })
            .unwrap();
        fields.insert::<Same>(|_, _| 0.0).unwrap();
        fields.hash()
    };
    assert_ne!(build(1.0, 0), build(1.0, 8), "position matters");
    assert_ne!(build(1.0, 4), build(2.0, 4), "value matters");
    for cell in 0..9 {
        assert_ne!(build(1.0, cell), build(0.0, cell), "cell {cell} is hashed");
    }
    assert_eq!(build(0.0, 4), build(-0.0, 4), "-0.0 is 0.0");
    assert_eq!(build(f64::NAN, 4), build(-f64::NAN, 4), "one NaN");
}

#[test]
fn water_flows_downhill_only_and_never_more_than_an_eighth_per_edge() {
    assert!(flux(5.0, 10.0, 0.0, 0.0) > 0.0);
    assert!(near(flux(0.0, 0.0, 5.0, 10.0), 0.0), "uphill never");
    assert!(near(flux(5.0, 3.0, 5.0, 3.0), 0.0), "level water stays");
    assert!(
        (flux(8.0, 1000.0, 0.0, 0.0) - 1.0).abs() < 1e-12,
        "capped at s/8"
    );
    let sloped = flux(1.0, 0.5, 1.0, 0.0);
    assert!((sloped - 0.1).abs() < 1e-12, "0.2 * drop: {sloped}");
}

#[test]
fn a_failing_system_gives_the_fields_back() -> Result<()> {
    let (mut sim, fields) = one_cell();
    let mut fabric = Fabric::new();
    fabric.add(FieldSystem::new("fails", |_, _| {
        Err(atlas_core::AtlasError::Internal("boom".into()))
    }));
    fabric.build(&mut sim, &fields)?;
    sim.resources.insert(fields);
    sim.set_default_policy(atlas_sim::FailurePolicy::FailFast);
    assert!(sim.step().is_err());
    assert!(
        sim.resources.get::<Fields>().is_some(),
        "the fields must not be lost when a system fails"
    );
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn water_is_conserved_on_any_grid_and_seed(
        width in 1_usize..24,
        height in 1_usize..24,
        seed in any::<u64>(),
    ) {
        let p = params(width, height, seed);
        let before = total_water(&initial_fields(&p).unwrap());
        let sim = run(&p, 2, 80);
        let drift = (total_water(fields(&sim)) - before).abs() / before;
        prop_assert!(drift < 1e-9, "drift {drift:e}");
    }
}
