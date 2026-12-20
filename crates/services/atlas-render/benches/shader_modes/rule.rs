//! The rule of shader-system D4 that turns the table of `shader_modes.rs` into the default mode
//! of an option and into the answer of D4 item 5. Written before any card was measured.

use crate::variants::Mode;

/// How much more than the fastest mode without a branch a uniform branch may cost, so that five
/// such options stay inside [`ROOT`].
const BRANCH: f64 = 1.03;
/// How much more than the `static` text an `override` may cost: the noise of a median.
const FOLD: f64 = 1.02;
/// How much more than the fastest mode the variant with every option `dynamic` may cost to ship
/// (shader-system section 8).
const ROOT: f64 = 1.15;
/// The largest spread of a number that decides.
const SPREAD: f64 = 0.05;

/// What was measured of one variant: the median and the spread, which is the middle half of the
/// samples over the median.
#[derive(Clone, Copy, Debug)]
pub struct Cost {
    /// Milliseconds.
    pub median: f64,
    /// A share of the median.
    pub spread: f64,
}

/// The costs of one row of the table: `static`, `specialize`, `dynamic`, root.
pub type Row = [Cost; 4];

impl Cost {
    /// The cost of `samples`; not a number without any.
    pub fn of(mut samples: Vec<f64>) -> Self {
        samples.sort_by(f64::total_cmp);
        let at = |quarter: usize| {
            let last = samples.len().saturating_sub(1);
            samples.get((last * quarter + 2) / 4).copied()
        };
        let [low, median, high] = [1, 2, 3].map(|quarter| at(quarter).unwrap_or(f64::NAN));
        Self {
            median,
            spread: (high - low) / median,
        }
    }
}

/// The most that column `column` costs over `base` of its row, in any of `rows`; `None` when a
/// number is missing or too spread to decide.
fn worst(rows: &[Row], column: usize, base: impl Fn(&Row) -> f64) -> Option<f64> {
    let steady = |cost: &Cost| cost.spread <= SPREAD && cost.median > 0.0;
    rows.iter()
        .all(|row| row.iter().all(steady))
        .then(|| rows.iter().map(|row| row[column].median / base(row)))
        .map(|ratios| ratios.fold(0.0, f64::max))
}

fn fastest(row: &Row) -> f64 {
    row[0].median.min(row[1].median)
}

/// The default mode of the option of `rows` (its on and its off row): `dynamic` when the branch
/// costs at most 3 %, else `specialize` when it costs at most 2 % over the text and its next
/// variant builds no slower, else `static`. `builds` are the milliseconds of one more variant
/// with a cold cache: as text (module and pipelines), as `override` (pipelines).
pub fn default_mode(rows: &[Row], builds: [f64; 2]) -> Option<Mode> {
    let (branch, fold) = (
        worst(rows, 2, fastest)?,
        worst(rows, 1, |row| row[0].median)?,
    );
    Some(if branch <= BRANCH {
        Mode::Dynamic
    } else if fold <= FOLD && builds[1] <= builds[0] {
        Mode::Specialize
    } else {
        Mode::Static
    })
}

/// D4 item 5: whether the root ubershader ships for the option set.
pub fn root_ships(rows: &[Row]) -> Option<bool> {
    worst(rows, 3, fastest).map(|cost| cost <= ROOT)
}
