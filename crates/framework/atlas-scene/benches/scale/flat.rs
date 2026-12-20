//! Deterministic flat scenes for scale measurement: `entities` entities of the document's own
//! (no instances), each with a transform (position and rotation), and a `parent` relation from
//! four entities out of five to an earlier entity (a forest, never a cycle): about 15 format
//! values and 170 bytes per entity, so the default format limit refuses 100 000 entities as it
//! refuses a real scene of that size. The same seed gives the same text, byte for byte, on every
//! machine (the rotations come from a table of literals, not from a sine).
//!
//! Standard library only, so a test of another crate (the Studio profile) can include this file
//! by path and measure the same scenes the benchmark loads. Shared by `benches/flat.rs`,
//! `tests/flat_scene.rs` and `atlas-studio/src/profile.rs` (tests).

use std::fmt::Write as _;
use std::path::Path;

/// The scale steps of the measurement: 1 000, 10 000, 100 000 and 1 000 000 entities.
pub const SCALES: [usize; 4] = [1_000, 10_000, 100_000, 1_000_000]; // fixed: the sizes of the performance audit
/// The seed the benchmark and the recorded numbers use.
pub const SEED: u64 = 0x0A71_A55C_A1E5_EED5; // fixed: any value; recorded numbers name it
/// Entities out of every `PARENT_OF` that get a parent.
const PARENT_NUMERATOR: u64 = 4; // fixed: four out of five, as the audit's flat case
const PARENT_OF: u64 = 5; // fixed: see PARENT_NUMERATOR
/// Positions are whole millimetres in a cube of this many millimetres per side.
const SPAN_MM: u64 = 1_000_000; // fixed: a kilometre, so positions stay readable
/// Turns about the vertical axis by eighths of a circle, as quaternion text `[x, y, z, w]`.
const TURNS: [&str; 8] = [
    "[0.0, 0.0, 0.0, 1.0]",
    "[0.0, 0.3826834323650898, 0.0, 0.9238795325112867]",
    "[0.0, 0.7071067811865476, 0.0, 0.7071067811865476]",
    "[0.0, 0.9238795325112867, 0.0, 0.3826834323650898]",
    "[0.0, 1.0, 0.0, 0.0]",
    "[0.0, 0.9238795325112867, 0.0, -0.3826834323650898]",
    "[0.0, 0.7071067811865476, 0.0, -0.7071067811865476]",
    "[0.0, 0.3826834323650898, 0.0, -0.9238795325112867]",
]; // fixed: eight yaw steps of 45 degrees
/// Where a project keeps its entry scene.
pub const SCENE_PATH: &str = "scenes/main.atl"; // fixed: the default entry scene of a new project

/// The `SplitMix64` generator: small, fast and the same on every platform.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// A generator from `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number below `bound` (`bound` > 0; the tiny modulo bias does not matter here).
    pub fn below(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }
}

/// The identifier of entity `index`.
#[must_use]
pub fn id(index: usize) -> String {
    format!("ent_{index:07}")
}

fn coordinate(rng: &mut Rng) -> f64 {
    let mm = rng.below(SPAN_MM + 1) as f64 - (SPAN_MM / 2) as f64;
    mm / 1000.0
}

/// The parent of every entity (an earlier entity, or none), in entity order.
#[must_use]
pub fn parents(entities: usize, seed: u64) -> Vec<Option<usize>> {
    let mut rng = Rng::new(seed ^ 0xA5A5_A5A5_A5A5_A5A5);
    (0..entities)
        .map(|index| {
            let has = index > 0 && rng.below(PARENT_OF) < PARENT_NUMERATOR;
            has.then(|| rng.below(index as u64) as usize)
        })
        .collect()
}

/// The scene document of `entities` entities generated from `seed`.
#[must_use]
pub fn scene_text(entities: usize, seed: u64) -> String {
    let mut rng = Rng::new(seed);
    let parents = parents(entities, seed);
    let mut text = String::with_capacity(entities * 120 + 128);
    text.push_str(
        "//! atlas scene 1\n// A flat generated scene for scale measurement.\n{\n  entities: [\n",
    );
    for index in 0..entities {
        let (x, y, z) = (
            coordinate(&mut rng),
            coordinate(&mut rng),
            coordinate(&mut rng),
        );
        let _ = writeln!(
            text,
            "    {{ id: \"{}\", transform: {{ position: [{x:?}, {y:?}, {z:?}], rotation: {} }} }},",
            id(index),
            TURNS[rng.below(TURNS.len() as u64) as usize]
        );
    }
    text.push_str("  ],\n  relations: [\n");
    for (child, parent) in parents.iter().enumerate() {
        if let Some(parent) = parent {
            let _ = writeln!(
                text,
                "    {{ kind: \"parent\", from: \"{}\", to: \"{}\" }},",
                id(child),
                id(*parent)
            );
        }
    }
    text.push_str("  ],\n}\n");
    text
}

/// Writes the generated scene as the entry scene of the project in `dir` (`scenes/main.atl`).
///
/// # Errors
/// The I/O error of creating the folder or writing the file.
pub fn write_scene(dir: &Path, entities: usize, seed: u64) -> std::io::Result<()> {
    let path = dir.join(SCENE_PATH);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, scene_text(entities, seed))
}
