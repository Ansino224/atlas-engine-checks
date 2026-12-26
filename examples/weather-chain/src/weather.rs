//! The reference scenario RS-11: a closed water cycle on a grid.
//!
//! ```text
//! sun -> Temperature --> evaporation -> Evaporation --+
//!                    \-> transpiration -> Transpiration -+--> atmosphere -> Humidity
//!        Humidity (previous) -> rain -> Rain ----------+        (and surface, below)
//!        Surface, Soil (previous) -> infiltration -> Infiltration
//!   surface (Evaporation, Rain, Infiltration, Height) -> Surface water
//!   soil (Infiltration, Transpiration) -> Soil water -> vegetation -> Vegetation
//!   Vegetation (previous) -> transpiration            (the one delayed edge that closes the loop)
//! ```
//! Water is conserved: humidity + surface water + soil water is constant, because every flow is
//! computed once (by its own system) and added to one store and subtracted from another by the
//! stores' owners with the same value.

use atlas_core::Result;
use atlas_math::{CounterRng, Seed};
use atlas_sim::{SimConfig, Simulation};

use crate::fabric::{Fabric, Field, FieldSystem, Fields};

macro_rules! field {
    ($(#[$meta:meta])* $name:ident, $text:literal, $unit:literal) => {
        $(#[$meta])*
        pub struct $name;
        impl Field for $name {
            const NAME: &'static str = $text;
            const UNIT: &'static str = $unit;
        }
    };
}

field!(
    /// Terrain height; never changes.
    Height, "height", "m"
);
field!(
    /// Air temperature.
    Temperature, "temperature", "degC"
);
field!(
    /// Water vapour in the air.
    Humidity, "humidity", "kg/cell"
);
field!(
    /// Water lying on the ground.
    Surface, "surface", "kg/cell"
);
field!(
    /// Water in the soil.
    Soil, "soil", "kg/cell"
);
field!(
    /// Plant mass.
    Vegetation, "vegetation", "kg/cell"
);
field!(
    /// Surface water that became vapour this tick.
    Evaporation, "evaporation", "kg/cell/tick"
);
field!(
    /// Soil water that plants released as vapour this tick.
    Transpiration, "transpiration", "kg/cell/tick"
);
field!(
    /// Vapour that fell as rain this tick.
    Rain, "rain", "kg/cell/tick"
);
field!(
    /// Surface water that entered the soil this tick.
    Infiltration, "infiltration", "kg/cell/tick"
);

/// Seconds in a day, in ticks.
const DAY: f64 = 200.0;
/// Soil water capacity per cell.
const SOIL_CAPACITY: f64 = 5.0;

/// Parameters of the scenario.
#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Grid width in cells.
    pub width: usize,
    /// Grid height in cells.
    pub height: usize,
    /// Seed of the initial state.
    pub seed: u64,
}

/// Triangle wave in `[-1, 1]` with period 1 (no trigonometry: it must be exact everywhere).
fn wave(phase: f64) -> f64 {
    let p = phase - phase.floor();
    if p < 0.5 {
        4.0 * p - 1.0
    } else {
        3.0 - 4.0 * p
    }
}

/// Water leaving cell `a` towards neighbour `b`; the same expression gives the water that
/// enters `b` from `a`, bit for bit, which is what makes the transport conservative.
pub(crate) fn flux(surface_a: f64, level_a: f64, surface_b: f64, level_b: f64) -> f64 {
    let drop = (level_a + surface_a) - (level_b + surface_b);
    (surface_a / 8.0).min(0.2 * drop.max(0.0))
}

/// The four neighbours of a cell that exist, as indices.
fn neighbours(x: usize, y: usize, width: usize, height: usize) -> [Option<usize>; 4] {
    [
        (x > 0).then(|| y * width + x - 1),
        (x + 1 < width).then(|| y * width + x + 1),
        (y > 0).then(|| (y - 1) * width + x),
        (y + 1 < height).then(|| (y + 1) * width + x),
    ]
}

/// Diffusion that conserves the total: each pair of neighbours exchanges the same amount.
fn diffuse(values: &[f64], x: usize, y: usize, width: usize, height: usize, rate: f64) -> f64 {
    let own = values[y * width + x];
    let mut change = 0.0;
    for n in neighbours(x, y, width, height).into_iter().flatten() {
        change += rate * (values[n] - own);
    }
    own + change
}

/// Creates the fields with their initial state.
///
/// # Errors
/// If the grid is empty.
pub fn initial_fields(params: &Params) -> Result<Fields> {
    let mut fields = Fields::new(params.width, params.height)?;
    let rng = CounterRng::new(params.seed);
    let cell = move |x: usize, y: usize| (y * params.width + x) as u64;
    // Smooth hills: low-frequency waves, so water has somewhere to flow.
    let (w, h) = (params.width as f64, params.height as f64);
    fields.insert::<Height>(|x, y| {
        10.0 * wave(x as f64 / w * 1.5) * wave(y as f64 / h * 2.0) + 10.0
    })?;
    fields.insert::<Temperature>(|_, _| 15.0)?;
    fields.insert::<Humidity>(|x, y| 0.4 + 0.8 * rng.f64(1, cell(x, y)))?;
    fields.insert::<Surface>(|x, y| 2.0 * rng.f64(2, cell(x, y)))?;
    fields.insert::<Soil>(|x, y| 1.0 + rng.f64(3, cell(x, y)))?;
    fields.insert::<Vegetation>(|x, y| 0.5 + rng.f64(4, cell(x, y)))?;
    for zero in [
        fields.insert::<Evaporation>(|_, _| 0.0),
        fields.insert::<Transpiration>(|_, _| 0.0),
        fields.insert::<Rain>(|_, _| 0.0),
        fields.insert::<Infiltration>(|_, _| 0.0),
    ] {
        zero?;
    }
    Ok(fields)
}

/// Total water in the cycle: vapour, surface water and soil water.
#[must_use]
pub fn total_water(fields: &Fields) -> f64 {
    fields.sum::<Humidity>() + fields.sum::<Surface>() + fields.sum::<Soil>()
}

/// Declares the nine systems of the scenario.
#[must_use]
pub fn fabric() -> Fabric {
    let mut fabric = Fabric::new();
    add_flows(&mut fabric);
    add_stores(&mut fabric);
    fabric
}

/// The systems that compute flows from the state of the previous tick and the temperature.
fn add_flows(fabric: &mut Fabric) {
    fabric.add(
        FieldSystem::new("sun", |ctx, fields| {
            let tick = ctx.tick as f64;
            let (w, h) = (fields.width(), fields.height());
            fields.update::<Temperature>(ctx.jobs, move |f, y, row| {
                let own = f.values::<Temperature>();
                let latitude = 1.0 - 0.5 * (y as f64 / h as f64);
                let target = 15.0 + 15.0 * latitude * wave(tick / DAY);
                for (x, out) in row.iter_mut().enumerate() {
                    let t = diffuse(own, x, y, w, h, 0.05);
                    *out = t + 0.1 * (target - t);
                }
            })
        })
        .owns::<Temperature>(),
    );

    fabric.add(
        FieldSystem::new("evaporation", |ctx, fields| {
            fields.update::<Evaporation>(ctx.jobs, |f, y, row| {
                let (t, s) = (f.values::<Temperature>(), f.values::<Surface>());
                let base = y * f.width();
                for (x, out) in row.iter_mut().enumerate() {
                    let i = base + x;
                    *out = (0.001 * t[i].max(0.0)).min(0.25) * s[i];
                }
            })
        })
        .owns::<Evaporation>()
        .reads::<Temperature>()
        .reads_previous::<Surface>(),
    );

    fabric.add(
        FieldSystem::new("transpiration", |ctx, fields| {
            fields.update::<Transpiration>(ctx.jobs, |f, y, row| {
                let (t, v, soil) = (
                    f.values::<Temperature>(),
                    f.values::<Vegetation>(),
                    f.values::<Soil>(),
                );
                let base = y * f.width();
                for (x, out) in row.iter_mut().enumerate() {
                    let i = base + x;
                    *out = (0.01 * v[i] * soil[i] * t[i].max(0.0) / 30.0).min(0.5 * soil[i]);
                }
            })
        })
        .owns::<Transpiration>()
        .reads::<Temperature>()
        .reads_previous::<Vegetation>()
        .reads_previous::<Soil>(),
    );

    fabric.add(
        FieldSystem::new("rain", |ctx, fields| {
            fields.update::<Rain>(ctx.jobs, |f, y, row| {
                let humidity = f.values::<Humidity>();
                let base = y * f.width();
                for (x, out) in row.iter_mut().enumerate() {
                    *out = 0.3 * (humidity[base + x] - 1.0).max(0.0);
                }
            })
        })
        .owns::<Rain>()
        .reads_previous::<Humidity>(),
    );

    fabric.add(
        FieldSystem::new("infiltration", |ctx, fields| {
            fields.update::<Infiltration>(ctx.jobs, |f, y, row| {
                let (s, soil) = (f.values::<Surface>(), f.values::<Soil>());
                let base = y * f.width();
                for (x, out) in row.iter_mut().enumerate() {
                    let i = base + x;
                    *out = (0.2 * s[i]).min(0.1 * (SOIL_CAPACITY - soil[i]).max(0.0));
                }
            })
        })
        .owns::<Infiltration>()
        .reads_previous::<Surface>()
        .reads_previous::<Soil>(),
    );
}

/// The systems that own the stores: they apply the flows.
fn add_stores(fabric: &mut Fabric) {
    fabric.add(
        FieldSystem::new("atmosphere", |ctx, fields| {
            let (w, h) = (fields.width(), fields.height());
            fields.update::<Humidity>(ctx.jobs, move |f, y, row| {
                let (own, e, tr, rain) = (
                    f.values::<Humidity>(),
                    f.values::<Evaporation>(),
                    f.values::<Transpiration>(),
                    f.values::<Rain>(),
                );
                for (x, out) in row.iter_mut().enumerate() {
                    let i = y * w + x;
                    *out = diffuse(own, x, y, w, h, 0.05) + e[i] + tr[i] - rain[i];
                }
            })
        })
        .owns::<Humidity>()
        .reads::<Evaporation>()
        .reads::<Transpiration>()
        .reads::<Rain>(),
    );

    fabric.add(
        FieldSystem::new("surface", |ctx, fields| {
            let (cols, rows) = (fields.width(), fields.height());
            fields.update::<Surface>(ctx.jobs, move |f, y, row| {
                let (water, level) = (f.values::<Surface>(), f.values::<Height>());
                let (evap, rain, inf) = (
                    f.values::<Evaporation>(),
                    f.values::<Rain>(),
                    f.values::<Infiltration>(),
                );
                for (x, out) in row.iter_mut().enumerate() {
                    let i = y * cols + x;
                    let mut net = rain[i] - evap[i] - inf[i];
                    for n in neighbours(x, y, cols, rows).into_iter().flatten() {
                        net += flux(water[n], level[n], water[i], level[i]);
                        net -= flux(water[i], level[i], water[n], level[n]);
                    }
                    *out = water[i] + net;
                }
            })
        })
        .owns::<Surface>()
        .reads::<Evaporation>()
        .reads::<Rain>()
        .reads::<Infiltration>(),
    );

    fabric.add(
        FieldSystem::new("soil", |ctx, fields| {
            fields.update::<Soil>(ctx.jobs, |f, y, row| {
                let (own, inf, tr) = (
                    f.values::<Soil>(),
                    f.values::<Infiltration>(),
                    f.values::<Transpiration>(),
                );
                let base = y * f.width();
                for (x, out) in row.iter_mut().enumerate() {
                    let i = base + x;
                    *out = own[i] + inf[i] - tr[i];
                }
            })
        })
        .owns::<Soil>()
        .reads::<Infiltration>()
        .reads::<Transpiration>(),
    );

    fabric.add(
        FieldSystem::new("vegetation", |ctx, fields| {
            fields.update::<Vegetation>(ctx.jobs, |f, y, row| {
                let (own, soil, t) = (
                    f.values::<Vegetation>(),
                    f.values::<Soil>(),
                    f.values::<Temperature>(),
                );
                let base = y * f.width();
                for (x, out) in row.iter_mut().enumerate() {
                    let i = base + x;
                    let growth = 0.01 * own[i] * (1.0 - own[i] / 10.0) * (soil[i] / 2.0).min(1.0);
                    let frost = if t[i] < 0.0 { 0.005 * own[i] } else { 0.0 };
                    *out = own[i] + growth - frost;
                }
            })
        })
        .owns::<Vegetation>()
        .reads::<Soil>()
        .reads::<Temperature>(),
    );
}

/// Builds the simulation of the scenario with `threads` worker threads.
///
/// # Errors
/// If the grid is empty or the coupling graph is invalid.
pub fn build(params: &Params, threads: usize) -> Result<Simulation> {
    let mut sim = Simulation::new(SimConfig {
        seed: Seed::new(params.seed),
        rate_hz: 64,
        threads,
    })?;
    let fields = initial_fields(params)?;
    fabric().build(&mut sim, &fields)?;
    sim.resources.insert(fields);
    Ok(sim)
}
