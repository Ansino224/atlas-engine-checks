// fixed-constants: number of levels of the enum
//! Simulation level of detail (LOD) per chunk.

use atlas_core::{err, Result};

use crate::entity::Entity;
use crate::errors;
use crate::world::World;

/// Simulation level of detail. Each chunk holds entities of one and of one turn in its period
/// ([`World::is_due`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimLod {
    /// Full simulation every step.
    Active,
    /// Simplified simulation, at a lower frequency.
    Simplified,
    /// Statistical model instead of individual agents.
    Statistical,
    /// Almost no activity.
    Dormant,
    /// Never updated.
    Frozen,
}

impl SimLod {
    /// Number of levels.
    pub const COUNT: usize = 5;

    /// All levels, from most to least detail.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Active,
        Self::Simplified,
        Self::Statistical,
        Self::Dormant,
        Self::Frozen,
    ];

    /// Position of the level in [`SimLod::ALL`].
    #[must_use]
    pub fn index(self) -> usize {
        self as usize
    }

    /// Default period in steps (0 means it is never updated).
    #[must_use]
    pub fn default_period(self) -> u32 {
        match self {
            Self::Active => 1,
            Self::Simplified => 4,
            Self::Statistical => 16,
            Self::Dormant => 64,
            Self::Frozen => 0,
        }
    }

    /// The [`default_period`](Self::default_period) of every level, in the order of [`SimLod::ALL`].
    #[must_use]
    pub fn default_periods() -> [u32; Self::COUNT] {
        Self::ALL.map(Self::default_period)
    }
}

/// What [`World::set_lod`](crate::World::set_lod) asks for: the right to change a level. A level
/// has one writer, the arbiter of `atlas-sim`, and a world does not give this value away, so a
/// system cannot change a level by mistake; it asks the arbiter (`atlas_sim::request_level`).
#[derive(Debug)]
pub struct LevelWriter(());

impl LevelWriter {
    /// Takes the right. Only the level arbiter of `atlas-sim` and the code that restores a saved
    /// world call it: with a second writer the level depends on who wrote last.
    #[must_use]
    pub fn claim() -> Self {
        Self(())
    }
}

/// Turns a level keeps apart at most: a period of up to so many steps has a turn in each of them,
/// a longer one has so many turns at even distances.
const MOST_TURNS: u64 = 16; // fixed: each turn has chunks of its own; more made small archetypes slow to walk (bench `walk_100_small_archetypes`)

/// How many steps the world has run, given by what counts them ([`World::set_step`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Steps {
    count: u64,
    /// The tick of the last count: the world runs in that one.
    tick: Option<u64>,
}

impl Steps {
    /// Those of a world that has not been given a step yet.
    pub const UNKNOWN: Self = Self {
        count: 0,
        tick: None,
    };
}

/// Which turns are due now.
#[derive(Clone, Copy)]
pub(crate) struct Due {
    periods: [u32; SimLod::COUNT],
    /// `None` in a tick in which the world does not run.
    step: Option<u64>,
}

impl Due {
    /// Whether the entities of this level and turn are due.
    pub fn has(&self, lod: SimLod, phase: u64) -> bool {
        let period = u64::from(self.periods[lod.index()]);
        self.step
            .is_some_and(|step| period != 0 && step.wrapping_add(phase).is_multiple_of(period))
    }
}

/// A number that looks random, the same for an identifier in every world (the finaliser of
/// SplitMix64): a prefab makes its roots at regular distances, and a period that divides that
/// distance would give them all one turn.
fn mix(entity: Entity) -> u64 {
    let id = u64::from(entity.generation()) << 32 | u64::from(entity.index());
    let z = id.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl World {
    /// The step of the world: the number of steps it ran before this one. It is what a turn, a
    /// sleep and the time since a last turn are counted in, because the ticks go on while a game
    /// is paused. Without a count ([`count_steps`](Self::count_steps)) it is the tick.
    #[must_use]
    pub fn step(&self) -> u64 {
        self.steps.map_or(self.tick, |steps| steps.count)
    }

    /// Says that the steps of this world are counted: from now on it runs only in the ticks that
    /// are given a step ([`set_step`](Self::set_step)), and nobody is due in another one. A world
    /// that comes in its place ([`replace`](Self::replace)) is counted too.
    pub fn count_steps(&mut self) {
        self.steps.get_or_insert(Steps::UNKNOWN);
    }

    /// Says that the world runs in this tick, and that it ran `step` steps before. Whoever counts
    /// the steps calls it once in each, before any other work on the world.
    pub fn set_step(&mut self, step: u64) {
        self.steps = Some(Steps {
            count: step,
            tick: Some(self.tick),
        });
    }

    /// Whether the world runs in this tick: `false` while its steps are counted and this tick has
    /// none (a paused game).
    #[must_use]
    pub fn runs_step(&self) -> bool {
        self.steps.is_none_or(|steps| steps.tick == Some(self.tick))
    }

    /// Whether the entity has its turn in this step, as the `_due` queries see it; `false` if it
    /// does not exist. In a period of its level it has exactly one, which depends on nothing but
    /// its identifier and the step.
    #[must_use]
    pub fn is_due(&self, entity: Entity) -> bool {
        self.locate(entity).is_some_and(|loc| {
            let chunk = &self.archetypes[loc.archetype].chunks[loc.chunk];
            self.due_now().has(chunk.lod, chunk.phase)
        })
    }

    pub(crate) fn due_now(&self) -> Due {
        Due {
            periods: self.periods,
            step: self.runs_step().then(|| self.step()),
        }
    }

    /// The turn of the entity at that level, as [`Due::has`] takes it.
    pub(crate) fn phase_of(&self, entity: Entity, lod: SimLod) -> u64 {
        let period = u64::from(self.periods[lod.index()]);
        let turns = period.clamp(1, MOST_TURNS);
        mix(entity) % turns * period / turns
    }

    /// The period of each level in steps, in the order of [`SimLod::ALL`]. With the level of each
    /// entity they are state: a copy of a world sets them before an entity has a level.
    #[must_use]
    pub fn lod_periods(&self) -> [u32; SimLod::COUNT] {
        self.periods
    }

    /// Sets the period of a level in steps; 0 means that it is never updated. `Active` has every
    /// step and `Frozen` none, always.
    ///
    /// # Errors
    /// `ATL-ECS-0008` if an entity has the level (each would get another turn), or for another
    /// period of `Active` or `Frozen`; nothing is changed.
    pub fn set_lod_period(&mut self, lod: SimLod, period: u32) -> Result<()> {
        if self.periods[lod.index()] == period {
            return Ok(());
        }
        let mut chunks = self.archetypes.iter().flat_map(|arch| &arch.chunks);
        let reason = if matches!(lod, SimLod::Active | SimLod::Frozen) {
            "it always has the one it has"
        } else if chunks.any(|chunk| chunk.lod == lod && !chunk.entities.is_empty()) {
            "entities already have that level"
        } else {
            self.periods[lod.index()] = period;
            return Ok(());
        };
        Err(err!(
            errors::PERIOD_FIXED,
            level = format!("{lod:?}"),
            period = period,
            reason = reason
        ))
    }
}

#[cfg(test)]
#[path = "lod_tests.rs"]
mod tests;
