//! The texts behind the run ids the painter uses, and how long they are kept.
//!
//! A run id names a text and a style; the painter asks for its picture any number of frames
//! later, so the text stays while a surface draws it. Each surface says what it draws
//! ([`TextBridge::keep_runs`]); past [`RUN_TEXTS`] texts, the ones no surface draws and nobody
//! asked for lately are dropped, so a text that changes every frame does not grow the bridge.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use atlas_text::{source_hash, GlyphCache, TextStyle};
use atlas_ui::paint::GlyphRunId;

use crate::{Inner, TextBridge, CACHE_BYTES};

/// Run texts a bridge keeps before it looks for ones no surface draws.
pub const RUN_TEXTS: usize = 4096; // fixed: several screens of distinct labels

/// The runs one surface draws; dropping it lets them go.
#[derive(Debug)]
pub struct KeptRuns(Arc<Drawn>);

/// The ids a surface said it draws.
type Drawn = Mutex<Vec<u64>>;

struct Run {
    text: String,
    style: TextStyle,
    /// The sweep it was last asked after.
    asked: u64,
}

/// The run texts of a text system.
#[derive(Default)]
pub(crate) struct Runs {
    texts: BTreeMap<u64, Run>,
    surfaces: Vec<Weak<Drawn>>,
    sweeps: u64,
    /// The key being hashed (kept to reuse its memory).
    key: Vec<u8>,
}

impl Runs {
    #[cfg(test)]
    pub(crate) fn surfaces(&self) -> usize {
        self.surfaces.len()
    }

    pub(crate) fn get(&self, run: GlyphRunId) -> Option<(&str, &TextStyle)> {
        let run = self.texts.get(&run.0)?;
        Some((&run.text, &run.style))
    }

    /// Drops the texts that no surface draws and that were last asked before the sweep before
    /// this one (a run asked for now is drawn by a frame still to come).
    fn sweep(&mut self) {
        let drawn = self.drawn();
        if self.texts.len() <= RUN_TEXTS + drawn.len() {
            return;
        }
        let sweeps = self.sweeps;
        self.texts
            .retain(|id, run| run.asked == sweeps || drawn.binary_search(id).is_ok());
        self.sweeps += 1;
    }

    /// What the surfaces draw, sorted.
    fn drawn(&self) -> Vec<u64> {
        let mut drawn: Vec<u64> = Vec::new();
        for surface in self.surfaces.iter().filter_map(Weak::upgrade) {
            drawn.extend(
                surface
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .iter(),
            );
        }
        drawn.sort_unstable();
        drawn
    }
}

/// The part of a run's key that says its style.
pub(crate) fn tail(style: &TextStyle) -> String {
    format!("\0{style:?}")
}

impl Inner {
    /// The run of `text` in the interned style `style`.
    pub(crate) fn run(&mut self, text: &str, style: u32) -> GlyphRunId {
        let at = style as usize;
        let runs = &mut self.runs;
        runs.key.clear();
        runs.key.extend_from_slice(text.as_bytes());
        if let Some(tail) = self.tails.get(at) {
            runs.key.extend_from_slice(tail.as_bytes());
        }
        let id = source_hash(&runs.key);
        if let Some(run) = runs.texts.get_mut(&id) {
            run.asked = runs.sweeps;
        } else if let Some(style) = self.styles.get(at) {
            let run = Run {
                text: text.to_owned(),
                style: style.clone(),
                asked: runs.sweeps,
            };
            runs.texts.insert(id, run);
        }
        GlyphRunId(id)
    }
}

impl TextBridge {
    /// A surface that says with [`TextBridge::keep_runs`] which runs it draws.
    #[must_use]
    pub fn surface_runs(&self) -> KeptRuns {
        let drawn = Arc::new(Drawn::default());
        let mut g = self.lock();
        g.runs.surfaces.retain(|s| s.strong_count() > 0);
        g.runs.surfaces.push(Arc::downgrade(&drawn));
        drop(g);
        KeptRuns(drawn)
    }

    /// Says that the surface of `kept` draws `runs` and no others. Call it after each frame that
    /// asked for a run.
    pub fn keep_runs(&self, kept: &KeptRuns, runs: impl IntoIterator<Item = GlyphRunId>) {
        {
            let mut drawn = kept.0.lock().unwrap_or_else(PoisonError::into_inner);
            drawn.clear();
            drawn.extend(runs.into_iter().map(|r| r.0));
        }
        let mut g = self.lock();
        if g.runs.texts.len() > RUN_TEXTS {
            g.runs.sweep();
        }
    }

    /// Drops what the caches keep only to be fast: the layouts, the pictures of glyphs and runs,
    /// and the texts no surface draws. Call it between frames; the next one makes what it needs
    /// again.
    pub fn trim(&mut self) {
        self.bitmaps.clear();
        self.last = None;
        let mut g = self.lock();
        g.measures.clear();
        g.cache = GlyphCache::new(CACHE_BYTES);
        g.last_layout = None;
        let drawn = g.runs.drawn();
        g.runs.texts.retain(|id, _| drawn.binary_search(id).is_ok());
    }

    /// How many run texts are kept.
    #[must_use]
    pub fn run_count(&self) -> usize {
        self.lock().runs.texts.len()
    }
}
