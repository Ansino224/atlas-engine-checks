//! The parameters of the collision system, declared once for the configuration.
//!
//! Every number that tunes how the world works is here with its default, its range and its
//! documentation, under the prefix `collision.`. A project file, a quality preset, the command
//! line or a Studio panel set them through [`atlas_config::Config`]; [`CollisionSettings::read`]
//! turns the effective values into this struct and [`crate::CollisionWorld::configure`] applies
//! it. Only the response matrix (`layer_names` and `response`) changes what the world computes:
//! the broadphase, the candidate-pair cache and the refit limit only change its cost, and the
//! history length only decides how far back a rewind can go.

use atlas_config::{Apply, Config, Configurable, Scope, Spec};
use atlas_core::Result;
use atlas_math::Real;

use crate::broadphase::{Broadphase, MAX_MARGIN, REBUILD_EVERY};
use crate::precision::wide;
use crate::world::MAX_REFITS;
use crate::ResponseMatrix;

/// How the collision world finds candidate pairs and keeps its structures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollisionSettings {
    /// Strategy to find candidate pairs.
    pub broadphase: Broadphase,
    /// Reuse the candidate pairs between steps while colliders stay near where they were.
    pub pair_reuse: bool,
    /// Steps of steady motion a new margin is sized for.
    pub margin_steps: Real,
    /// Largest margin, as a multiple of the largest half extent of any collider.
    pub max_margin: Real,
    /// Consecutive refits of the query structure before it is rebuilt.
    pub max_refits: u32,
    /// Snapshots kept for rewinding (0 = history off).
    pub history_capacity: usize,
    /// What each pair of layers does when they overlap (every pair collides by default).
    pub response: ResponseMatrix,
}

impl Default for CollisionSettings {
    fn default() -> Self {
        Self {
            broadphase: Broadphase::Bvh,
            pair_reuse: true,
            margin_steps: REBUILD_EVERY,
            max_margin: MAX_MARGIN,
            max_refits: MAX_REFITS,
            history_capacity: 0,
            response: ResponseMatrix::new(),
        }
    }
}

impl CollisionSettings {
    /// Like [`Configurable::read`], but a response matrix that does not read is an error instead
    /// of the default table.
    ///
    /// # Errors
    /// `ATL-COLL-0003` (unknown layer) or `ATL-COLL-0004` (malformed layer setting), from
    /// [`ResponseMatrix::parse`].
    pub fn try_read(config: &Config) -> Result<Self> {
        let response = ResponseMatrix::parse(
            config.get_text("collision.layer_names").unwrap_or(""),
            config.get_text("collision.response").unwrap_or(""),
        )?;
        Ok(Self {
            response,
            ..Self::read(config)
        })
    }
}

impl Configurable for CollisionSettings {
    const PREFIX: &'static str = "collision";

    fn specs() -> Vec<Spec> {
        let defaults = Self::default();
        vec![
            Spec::new("collision.broadphase", "bvh")
                .choices(&["bvh", "grid"])
                .scope(Scope::Engine)
                .apply(Apply::NextTick)
                .doc("Candidate pair search: `bvh` handles very different sizes, `grid` is fastest with many colliders of similar size"),
            Spec::new("collision.grid_cell_size", 0.0)
                .range(0.0, 1.0e6)
                .unit("m")
                .scope(Scope::Engine)
                .apply(Apply::NextTick)
                .doc("Cell size of the grid broadphase; 0 picks twice the largest half extent"),
            Spec::new("collision.pair_reuse", defaults.pair_reuse)
                .scope(Scope::Engine)
                .apply(Apply::NextTick)
                .doc("Reuse candidate pairs between steps while nothing moved far; the results are identical, only the cost changes"),
            Spec::new("collision.margin_steps", wide(defaults.margin_steps))
                .range(1.0, 64.0)
                .scope(Scope::Engine)
                .apply(Apply::NextTick)
                .doc("Steps of steady motion a candidate list is sized to last"),
            Spec::new("collision.max_margin", wide(defaults.max_margin))
                .range(0.0, 4.0)
                .scope(Scope::Engine)
                .apply(Apply::NextTick)
                .doc("Largest margin around a box, as a multiple of the largest half extent"),
            Spec::new("collision.max_refits", i64::from(defaults.max_refits))
                .range(1.0, 100_000.0)
                .scope(Scope::Engine)
                .apply(Apply::NextTick)
                .doc("Refits of the query structure in a row before it is rebuilt"),
            Spec::new("collision.history_capacity", 0_i64)
                .range(0.0, 1.0e6)
                .scope(Scope::Simulation)
                .apply(Apply::NextTick)
                .doc("Per-tick snapshots kept for rewinding (lag compensation); 0 turns history off"),
            Spec::new("collision.layer_names", "")
                .scope(Scope::Simulation)
                .apply(Apply::NextTick)
                .doc("Names of the collision layers, separated by commas: the first names layer 0 (bit 0), and so on up to 32"),
            Spec::new("collision.response", "")
                .scope(Scope::Simulation)
                .apply(Apply::NextTick)
                .doc("Response of layer pairs, separated by commas, each `layer:layer=collide`, `sense` or `ignore`; a layer is a name or a number from 0 to 31, and unlisted pairs collide"),
        ]
    }

    fn read(config: &Config) -> Self {
        let defaults = Self::default();
        let cell = config.get_float("collision.grid_cell_size").unwrap_or(0.0);
        let broadphase = match config.get_text("collision.broadphase") {
            Some("grid") => Broadphase::Grid {
                cell_size: (cell > 0.0).then_some(cell as Real),
            },
            _ => Broadphase::Bvh,
        };
        let whole = |key: &str, default: u64| {
            config
                .get_int(key)
                .and_then(|v| u64::try_from(v).ok())
                .unwrap_or(default)
        };
        Self {
            broadphase,
            pair_reuse: config
                .get_bool("collision.pair_reuse")
                .unwrap_or(defaults.pair_reuse),
            margin_steps: config
                .get_float("collision.margin_steps")
                .map_or(defaults.margin_steps, |v| v as Real),
            max_margin: config
                .get_float("collision.max_margin")
                .map_or(defaults.max_margin, |v| v as Real),
            max_refits: u32::try_from(whole("collision.max_refits", u64::from(MAX_REFITS)))
                .unwrap_or(MAX_REFITS),
            history_capacity: usize::try_from(whole("collision.history_capacity", 0)).unwrap_or(0),
            // A table that does not read keeps the default; `try_read` reports why.
            response: ResponseMatrix::parse(
                config.get_text("collision.layer_names").unwrap_or(""),
                config.get_text("collision.response").unwrap_or(""),
            )
            .unwrap_or_default(),
        }
    }
}
