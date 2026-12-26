//! The report as Markdown tables: what TER-1 of the design asks for, column by column.

use std::fmt::{Display, Formatter, Result};

use crate::bench::{Times, Walk, Way};
use crate::draw::Drawn;
use crate::score::Score;

/// Columns of the table of the two ways.
// fixed: the measures the design lists
pub const TOTAL_COLUMNS: [&str; 13] = [
    "Way",
    "Setting",
    "Error p99.9 px",
    "Worst px",
    "GPU MB",
    "CPU MB to draw",
    "CPU MB to edit",
    "Bake s",
    "Upload s",
    "Cracks on the walk px",
    "Worst pop px",
    "Pixels popped",
    "Crater ms",
];
/// Columns of the table of the views.
// fixed: the measures the design lists
pub const VIEW_COLUMNS: [&str; 12] = [
    "View",
    "Way",
    "Triangles",
    "Draws",
    "GPU ms (median)",
    "CPU ms (median)",
    "Error p99.9 px",
    "Worst px",
    "Ground missing px",
    "Sky covered px",
    "Distance error p99 %",
    "Cracks px",
];
/// Columns of the table of the levels of the tiles.
// fixed: what a collider or another budget would read
pub const LEVEL_COLUMNS: [&str; 3] = ["Error m", "Triangles", "MB alone"];

/// One way over the whole run.
#[derive(Clone, Default)]
pub struct Totals {
    /// Its name.
    pub way: String,
    /// What it was set to.
    pub setting: String,
    /// The worst view: error of 99.9 of 100 pixels, and of all.
    pub error: [f64; 2],
    /// Megabytes on the card.
    pub gpu: f64,
    /// Megabytes on the CPU to draw, and to change the ground.
    pub cpu: [f64; 2],
    /// Seconds to bake and to upload.
    pub bake: [f64; 2],
    /// The walk.
    pub walk: Walk,
    /// Milliseconds from a crater to its picture: fastest and median.
    pub crater: [f64; 2],
}

/// One way in one view.
#[derive(Clone, Default)]
pub struct Figures {
    /// The view.
    pub view: String,
    /// The way.
    pub way: String,
    /// What it drew.
    pub drawn: Drawn,
    /// Its times.
    pub times: Times,
    /// Its score.
    pub score: Score,
}

/// Everything one device gave.
pub struct Report {
    /// The device.
    pub machine: String,
    /// The ground, the picture and the target.
    pub setup: String,
    /// One row per way.
    pub totals: Vec<Totals>,
    /// One row per view and way.
    pub views: Vec<Figures>,
    /// Error, triangles and megabytes of each level of the tiles.
    pub levels: Vec<[f64; 3]>,
}

/// The short name of a way.
pub fn name(way: Way) -> String {
    match way {
        Way::Grid => "CDLOD".to_owned(),
        Way::Tiles => "Baked".to_owned(),
    }
}

fn table<const N: usize>(
    f: &mut Formatter<'_>,
    columns: [&str; N],
    mut rows: impl Iterator<Item = [String; N]>,
) -> Result {
    writeln!(f, "\n| {} |\n|{}", columns.join(" | "), "---|".repeat(N))?;
    rows.try_for_each(|row| writeln!(f, "| {} |", row.join(" | ")))
}

impl Display for Report {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        writeln!(f, "{}\n\n{}", self.machine, self.setup)?;
        let pair = |[fastest, median]: [f64; 2]| format!("{fastest:.3} ({median:.3})");
        table(
            f,
            TOTAL_COLUMNS,
            self.totals.iter().map(|t| {
                [
                    t.way.clone(),
                    t.setting.clone(),
                    format!("{:.2}", t.error[0]),
                    format!("{:.2}", t.error[1]),
                    format!("{:.1}", t.gpu),
                    format!("{:.1}", t.cpu[0]),
                    format!("{:.1}", t.cpu[1]),
                    format!("{:.2}", t.bake[0]),
                    format!("{:.2}", t.bake[1]),
                    t.walk.cracks.to_string(),
                    format!("{:.2}", t.walk.pop),
                    t.walk.popped.to_string(),
                    pair(t.crater),
                ]
            }),
        )?;
        table(
            f,
            VIEW_COLUMNS,
            self.views.iter().map(|v| {
                [
                    v.view.clone(),
                    v.way.clone(),
                    v.drawn.triangles.to_string(),
                    v.drawn.draws.to_string(),
                    pair(v.times.gpu),
                    pair(v.times.cpu),
                    format!("{:.2}", v.score.error),
                    format!("{:.2}", v.score.worst),
                    v.score.missing.to_string(),
                    v.score.covered.to_string(),
                    format!("{:.3}", v.score.distance),
                    v.score.cracks.to_string(),
                ]
            }),
        )?;
        table(
            f,
            LEVEL_COLUMNS,
            self.levels.iter().map(|[error, triangles, megabytes]| {
                [
                    format!("{error:.4}"),
                    format!("{triangles:.0}"),
                    format!("{megabytes:.1}"),
                ]
            }),
        )
    }
}
