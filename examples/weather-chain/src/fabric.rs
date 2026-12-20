//! The fabric: typed fields on a grid of cells, one owner per field, and the schedule derived from
//! who reads what ([ADR 0031](../../../docs/adr/0031-simulation-fabric-typed-fields.md)).
//!
//! A field is a named quantity stored per cell. A system **owns** the fields it writes and
//! **reads** the fields of others; the order of the systems follows from those declarations and
//! is checked: two owners for one field, a read of a field that does not exist and an ordering
//! cycle are errors when the fabric is built, and an unordered conflict is an error in the
//! strict schedule of `atlas-sim`. A read can be **previous** (the reader runs before the owner
//! and sees last tick's value): that is how a feedback loop is broken, explicitly, on one edge.
//!
//! Fields are double-buffered: the owner computes the new values of its field from the old
//! values of every field (its own included, so stencils work) into a second buffer and then
//! swaps, so the result does not depend on the order in which cells or rows are processed, nor
//! on the number of threads.

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Result};
use atlas_jobs::JobSystem;
use atlas_sim::{SimContext, Simulation, System};

/// A quantity stored per cell. The marker type names it and carries its unit.
pub trait Field: 'static {
    /// Unique name (also the order in which fields are hashed).
    const NAME: &'static str;
    /// Unit of the values, for documentation and inspectors.
    const UNIT: &'static str;
}

struct Buffer {
    unit: &'static str,
    current: Vec<f64>,
    next: Vec<f64>,
}

/// The values of every field on a `width` x `height` grid.
pub struct Fields {
    width: usize,
    height: usize,
    buffers: BTreeMap<&'static str, Buffer>,
}

impl Fields {
    /// Creates an empty set of fields for a grid.
    ///
    /// # Errors
    /// `InvalidArgument` for an empty grid.
    pub fn new(width: usize, height: usize) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(AtlasError::InvalidArgument("empty grid".into()));
        }
        Ok(Self {
            width,
            height,
            buffers: BTreeMap::new(),
        })
    }

    /// Width in cells.
    #[must_use]
    pub fn width(&self) -> usize {
        self.width
    }

    /// Height in cells.
    #[must_use]
    pub fn height(&self) -> usize {
        self.height
    }

    /// Adds a field with the value `init(x, y)` in each cell.
    ///
    /// # Errors
    /// `InvalidArgument` if a field with that name exists.
    pub fn insert<F: Field>(&mut self, init: impl Fn(usize, usize) -> f64) -> Result<()> {
        if self.buffers.contains_key(F::NAME) {
            return Err(AtlasError::InvalidArgument(format!(
                "field `{}` already exists",
                F::NAME
            )));
        }
        let mut current = Vec::with_capacity(self.width * self.height);
        for y in 0..self.height {
            for x in 0..self.width {
                current.push(init(x, y));
            }
        }
        let next = vec![0.0; current.len()];
        self.buffers.insert(
            F::NAME,
            Buffer {
                unit: F::UNIT,
                current,
                next,
            },
        );
        Ok(())
    }

    /// Name and unit of every field, sorted by name.
    #[must_use]
    pub fn schema(&self) -> Vec<(&'static str, &'static str)> {
        self.buffers
            .iter()
            .map(|(name, buffer)| (*name, buffer.unit))
            .collect()
    }

    /// The current values of a field, row by row (empty if the field does not exist; declared
    /// reads are checked when the fabric is built, so a system that declared it always has it).
    #[must_use]
    pub fn values<F: Field>(&self) -> &[f64] {
        self.buffers
            .get(F::NAME)
            .map_or(&[][..], |buffer| &buffer.current)
    }

    /// Sum of a field over the grid, in cell order (the same order every time).
    #[must_use]
    pub fn sum<F: Field>(&self) -> f64 {
        self.values::<F>().iter().sum()
    }

    /// Hash of every field's bits, in field-name order: two runs that agree here agree in every
    /// cell of every field.
    #[must_use]
    pub fn hash(&self) -> u64 {
        let mut state = 0xcbf2_9ce4_8422_2325_u64;
        let mut mix = |word: u64| {
            state = (state ^ word).wrapping_mul(0x0000_0100_0000_01b3);
            state ^= state >> 29;
        };
        for (name, buffer) in &self.buffers {
            for byte in name.bytes() {
                mix(u64::from(byte));
            }
            for value in &buffer.current {
                // One NaN and one zero, as in ADR 0025.
                let bits = if value.is_nan() {
                    0x7ff8_0000_0000_0000
                } else if *value == 0.0 {
                    0
                } else {
                    value.to_bits()
                };
                mix(bits);
            }
        }
        state
    }

    /// Recomputes the field `F` from the current values of all fields, row by row in parallel:
    /// `rule(fields, y, row)` fills `row` (the `width` new values of row `y`). The new values
    /// replace the old ones when every row is done.
    ///
    /// # Errors
    /// `InvalidArgument` if the field does not exist.
    pub fn update<F: Field>(
        &mut self,
        jobs: &JobSystem,
        rule: impl Fn(&Fields, usize, &mut [f64]) + Sync,
    ) -> Result<()> {
        let width = self.width;
        let mut next = match self.buffers.get_mut(F::NAME) {
            Some(buffer) => std::mem::take(&mut buffer.next),
            None => {
                return Err(AtlasError::InvalidArgument(format!(
                    "no field `{}`",
                    F::NAME
                )))
            }
        };
        {
            let this: &Fields = self;
            let mut rows: Vec<(usize, &mut [f64])> = next.chunks_mut(width).enumerate().collect();
            jobs.parallel_for_each_mut(&mut rows, |(y, row)| rule(this, *y, row));
        }
        if let Some(buffer) = self.buffers.get_mut(F::NAME) {
            std::mem::swap(&mut buffer.current, &mut next);
            buffer.next = next;
        }
        Ok(())
    }
}

type Run = Box<dyn FnMut(&mut SimContext<'_>, &mut Fields) -> Result<()> + Send>;
type Declare = Box<dyn FnOnce(System) -> System>;

/// Declaration of one system of the fabric: what it owns and what it reads.
pub struct FieldSystem {
    name: &'static str,
    owns: Vec<(TypeId, &'static str)>,
    reads: Vec<(TypeId, &'static str)>,
    reads_previous: Vec<(TypeId, &'static str)>,
    declare: Vec<Declare>,
    run: Run,
}

impl FieldSystem {
    /// Declares a system; `run` receives the simulation context and the fields.
    pub fn new(
        name: &'static str,
        run: impl FnMut(&mut SimContext<'_>, &mut Fields) -> Result<()> + Send + 'static,
    ) -> Self {
        Self {
            name,
            owns: Vec::new(),
            reads: Vec::new(),
            reads_previous: Vec::new(),
            declare: Vec::new(),
            run: Box::new(run),
        }
    }

    /// The system writes `F` (only one system may).
    #[must_use]
    pub fn owns<F: Field>(mut self) -> Self {
        self.owns.push((TypeId::of::<F>(), F::NAME));
        self.declare.push(Box::new(System::writes::<F>));
        self
    }

    /// The system reads the value of `F` of this tick: it runs after the owner of `F`.
    #[must_use]
    pub fn reads<F: Field>(mut self) -> Self {
        self.reads.push((TypeId::of::<F>(), F::NAME));
        self.declare.push(Box::new(System::reads::<F>));
        self
    }

    /// The system reads the value of `F` of the previous tick: it runs before the owner of `F`.
    /// This is the explicit one-tick delay that breaks a feedback loop.
    #[must_use]
    pub fn reads_previous<F: Field>(mut self) -> Self {
        self.reads_previous.push((TypeId::of::<F>(), F::NAME));
        self.declare.push(Box::new(System::reads::<F>));
        self
    }
}

/// Collects the systems, checks the coupling graph and builds the simulation.
#[derive(Default)]
pub struct Fabric {
    systems: Vec<FieldSystem>,
}

impl Fabric {
    /// Creates an empty fabric.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a system.
    pub fn add(&mut self, system: FieldSystem) {
        self.systems.push(system);
    }

    /// Checks the declarations against `fields` and registers the systems in `sim` with the order
    /// derived from them. The schedule is strict: an unordered conflict is an error.
    ///
    /// # Errors
    /// `InvalidArgument` for a field with two owners, for an owned or read field that does not
    /// exist, or for a system that reads what it owns; the schedule errors of `atlas-sim` for a
    /// cycle or an unordered conflict.
    pub fn build(self, sim: &mut Simulation, fields: &Fields) -> Result<()> {
        let mut owner: BTreeMap<TypeId, &'static str> = BTreeMap::new();
        for system in &self.systems {
            for &(id, name) in &system.owns {
                if let Some(first) = owner.insert(id, system.name) {
                    return Err(AtlasError::InvalidArgument(format!(
                        "field `{name}` has two owners: `{first}` and `{}`",
                        system.name
                    )));
                }
                if !fields.buffers.contains_key(name) {
                    return Err(AtlasError::InvalidArgument(format!(
                        "`{}` owns the field `{name}`, which does not exist",
                        system.name
                    )));
                }
            }
        }
        for system in &self.systems {
            for &(id, name) in system.reads.iter().chain(&system.reads_previous) {
                if !fields.buffers.contains_key(name) {
                    return Err(AtlasError::InvalidArgument(format!(
                        "`{}` reads the field `{name}`, which does not exist",
                        system.name
                    )));
                }
                if owner.get(&id) == Some(&system.name) {
                    return Err(AtlasError::InvalidArgument(format!(
                        "`{}` declares a read of `{name}`, which it owns (its own previous \
                         values are always readable)",
                        system.name
                    )));
                }
            }
        }
        sim.set_strict_schedule(true);
        let mut seen = BTreeSet::new();
        for system in self.systems {
            if !seen.insert(system.name) {
                return Err(AtlasError::InvalidArgument(format!(
                    "two systems are called `{}`",
                    system.name
                )));
            }
            let mut run = system.run;
            let mut built = System::new(system.name, move |ctx| {
                let mut fields = ctx.resources.remove::<Fields>().ok_or_else(|| {
                    AtlasError::Internal("the fields are not in the resources".into())
                })?;
                let result = run(ctx, &mut fields);
                ctx.resources.insert(fields);
                result
            });
            for &(id, _) in &system.reads {
                if let Some(&producer) = owner.get(&id) {
                    built = built.after(producer);
                }
            }
            for &(id, _) in &system.reads_previous {
                if let Some(&producer) = owner.get(&id) {
                    built = built.before(producer);
                }
            }
            for declare in system.declare {
                built = declare(built);
            }
            sim.add(built);
        }
        sim.schedule()?;
        Ok(())
    }
}
