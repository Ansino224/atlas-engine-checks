//! The texts behind the run ids the painter uses, and how long they are kept.

use atlas_ui::paint::GlyphRunId;

use crate::TextBridge;

/// Run texts a bridge keeps before it looks for ones no surface draws.
pub const RUN_TEXTS: usize = 4096; // fixed: several screens of distinct labels

/// The runs one surface draws.
#[derive(Debug, Default)]
pub struct KeptRuns {}

impl TextBridge {
    /// A surface that says with [`TextBridge::keep_runs`] which runs it draws.
    #[must_use]
    pub fn surface_runs(&self) -> KeptRuns {
        KeptRuns::default()
    }

    /// Says that the surface of `kept` draws `runs` and no others.
    pub fn keep_runs(&self, _kept: &KeptRuns, _runs: impl IntoIterator<Item = GlyphRunId>) {}

    /// How many run texts are kept.
    #[must_use]
    pub fn run_count(&self) -> usize {
        self.lock().runs.len()
    }
}
