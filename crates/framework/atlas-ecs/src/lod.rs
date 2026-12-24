// fixed-constants: number of levels of the enum
//! Simulation level of detail (LOD) per chunk.

/// Simulation level of detail. Each chunk belongs to one and is updated at the frequency
/// of its level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimLod {
    /// Full simulation every tick.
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

    /// Default period in ticks (0 means it is never updated).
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

#[cfg(test)]
#[path = "lod_tests.rs"]
mod tests;
