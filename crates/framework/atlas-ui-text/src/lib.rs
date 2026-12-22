//! The bridge between `atlas-text` and `atlas-ui`: [`TextBridge`] answers the measure hook of
//! the layout pass and gives the software painter the coverage of a text run; it also answers
//! the geometry queries of a text field (hit test, caret, selection, segmentation).
//!
//! `atlas-text` does not know the UI and `atlas-ui` does not know text; this crate is the only
//! one that knows both. A bridge is a handle to one text system (fonts, engine, glyph cache,
//! layout cache) that the app owns; clone it to give the same system to the layout pass and
//! the painter. Each handle keeps its own cache of composed run bitmaps (the painter's).
//!
//! Caches. A measure is cached by (text, style, width, min-content); a run bitmap by (run,
//! scale), and a run id already names its text and style. Every input of a result is in its
//! key, so a changed text, style, width or scale is another key and a stale result is never
//! returned (property test against an uncached bridge). Bounds: [`MEASURE_ENTRIES`] measures
//! and [`RUN_BYTES`] of run bitmaps per handle, least recently used evicted first.

mod cache;
pub mod field;
mod node;
mod query;
mod runs;

pub use field::{Clipboard, FieldEvent, FieldMode, FieldSpec, NumberSpec, TextFields};
pub use node::NodeText;
pub use query::NodeSegmenter;
pub use runs::{KeptRuns, RUN_TEXTS};

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use atlas_text::{
    source_hash, FontSystem, GlyphCache, GlyphKey, LineHeight, OutlineRasteriser, ParleyEngine,
    TextLayoutEngine, TextStyle,
};
use atlas_ui::layout::{Avail, Measure, MeasureCall, Size};
use atlas_ui::paint::{GlyphBitmap, GlyphRunId, GlyphSource};

use crate::cache::Lru;

/// Bytes of glyph coverage the cache of a bridge keeps.
const CACHE_BYTES: usize = 4 << 20; // fixed: 4 MiB holds the glyphs of a Studio window at several sizes
/// Measures the layout cache keeps.
pub const MEASURE_ENTRIES: usize = 8192; // fixed: several screens of distinct labels at several widths
/// Bytes of composed run bitmaps one handle keeps.
pub const RUN_BYTES: usize = 8 << 20; // fixed: 8 MiB, every run of a 4K window several times over
/// Distinct styles before the caches start again (a style with a NaN never compares equal).
const STYLES: usize = 256; // fixed: far above the type ramp of a theme

/// Where the time of the bridge went since the last [`TextBridge::take_profile`]. All zero
/// unless [`TextBridge::set_profiling`] is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextProfile {
    /// Measure calls of the layout pass.
    pub measures: u64,
    /// Of those, the ones the layout cache answered.
    pub measure_hits: u64,
    /// Nanoseconds in those calls (shaping and line breaking).
    pub measure_ns: u64,
    /// Bitmap requests of the painter.
    pub bitmaps: u64,
    /// Of those, the ones the run cache answered.
    pub bitmap_hits: u64,
    /// Nanoseconds of shaping and line layout for those requests.
    pub layout_ns: u64,
    /// Nanoseconds of taking the glyphs from the cache (rasterising the ones it lacks).
    pub raster_ns: u64,
    /// Nanoseconds of composing the glyph bitmaps into the bitmap of the run.
    pub compose_ns: u64,
}

fn ns(from: Option<Instant>) -> u64 {
    from.map_or(0, |t| {
        u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX)
    })
}

/// (text hash, style id, width bits or `u32::MAX` for none, min-content).
type MeasureKey = (u64, u32, u64, bool);
/// The text (to rule out a hash collision) and the layout size, `None` when layout failed.
type MeasureValue = (String, Option<(f32, f32)>);

struct Inner {
    profiling: bool,
    profile: TextProfile,
    fonts: FontSystem,
    engine: ParleyEngine,
    style: TextStyle,
    cache: GlyphCache,
    runs: runs::Runs,
    styles: Vec<TextStyle>,
    /// The part of a run's key that says the style, for each of `styles`.
    tails: Vec<String>,
    node_styles: BTreeMap<NodeText, u32>,
    mono: Vec<String>,
    measures: Lru<MeasureKey, MeasureValue>,
    last_layout: query::LastLayout,
}

impl Inner {
    /// The id of a style in this system; past [`STYLES`] the caches start again.
    fn style_id(&mut self, style: &TextStyle) -> u32 {
        if let Some(i) = self.styles.iter().position(|s| s == style) {
            return u32::try_from(i).unwrap_or(u32::MAX);
        }
        if self.styles.len() >= STYLES {
            self.styles.clear();
            self.tails.clear();
            self.node_styles.clear();
            self.measures.clear();
            self.last_layout = None;
        }
        self.styles.push(style.clone());
        self.tails.push(runs::tail(style));
        u32::try_from(self.styles.len() - 1).unwrap_or(u32::MAX)
    }

    /// The id of the style of a node's text (interned, so a frame of measures builds no style).
    fn node_style_id(&mut self, t: NodeText) -> u32 {
        if let Some(id) = self.node_styles.get(&t) {
            return *id;
        }
        let style = t.style(&self.style, &self.mono);
        let id = self.style_id(&style);
        self.node_styles.insert(t, id);
        id
    }
}

/// One glyph bitmap placed relative to the run origin.
struct Placed {
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    alpha: Vec<u8>,
}

/// The composed coverage of a run.
struct RunBitmap {
    width: u32,
    height: u32,
    left: i32,
    top: i32,
    alpha: Vec<u8>,
}

fn run_cost(b: &RunBitmap) -> usize {
    b.alpha.len() + std::mem::size_of::<RunBitmap>()
}

fn px(v: u32) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

/// A handle to a text system for the UI. Cloning shares the system (not the run cache).
pub struct TextBridge {
    inner: Arc<Mutex<Inner>>,
    caching: bool,
    bitmaps: Lru<(u64, u32), RunBitmap>,
    last: Option<RunBitmap>,
}

impl Clone for TextBridge {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            caching: self.caching,
            bitmaps: Lru::new(RUN_BYTES, run_cost),
            last: None,
        }
    }
}

impl std::fmt::Debug for TextBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextBridge").finish_non_exhaustive()
    }
}

impl TextBridge {
    /// A bridge over `fonts` whose default style is `style` (size in logical pixels).
    pub fn new(fonts: FontSystem, style: TextStyle) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                profiling: false,
                profile: TextProfile::default(),
                fonts,
                engine: ParleyEngine::new(),
                style,
                cache: GlyphCache::new(CACHE_BYTES),
                runs: runs::Runs::default(),
                styles: Vec::new(),
                tails: Vec::new(),
                node_styles: BTreeMap::new(),
                mono: Vec::new(),
                measures: Lru::new(MEASURE_ENTRIES, |_| 1),
                last_layout: None,
            })),
            caching: true,
            bitmaps: Lru::new(RUN_BYTES, run_cost),
            last: None,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic in another holder cannot leave the system half-written in a way that matters
        // for a cache and a registry: take the data.
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Turns the layout and run caches of this handle off (the oracle of the cache tests).
    #[cfg(test)]
    pub(crate) fn set_caching(&mut self, on: bool) {
        self.caching = on;
    }

    /// The default style of the bridge.
    pub fn style(&self) -> TextStyle {
        self.lock().style.clone()
    }

    /// The id the painter uses for `text` in the default style; the text is remembered so the
    /// painter can ask for its bitmap.
    pub fn run(&self, text: &str) -> GlyphRunId {
        let style = self.lock().style.clone();
        self.run_styled(text, &style)
    }

    /// The families of monospace text (`NodeText::mono`), tried before the default ones.
    pub fn set_mono_families(&self, families: &[&str]) {
        let mut g = self.lock();
        g.mono = families.iter().map(|f| (*f).to_owned()).collect();
        g.node_styles.clear();
    }

    /// The text style of a node with these resolved values.
    pub fn node_style(&self, t: NodeText) -> TextStyle {
        let g = self.lock();
        t.style(&g.style, &g.mono)
    }

    /// The id the painter uses for `text` in the style of a node.
    pub fn run_node(&self, text: &str, t: NodeText) -> GlyphRunId {
        let mut g = self.lock();
        let style = g.node_style_id(t);
        g.run(text, style)
    }

    /// The size of `call.text` in the style of its node (the measure hook per node).
    pub fn measure_node(&mut self, call: &MeasureCall<'_>, t: NodeText) -> Size {
        self.measure_in(call, Style::Node(t))
    }

    /// The id the painter uses for `text` in `style`.
    pub fn run_styled(&self, text: &str, style: &TextStyle) -> GlyphRunId {
        let mut g = self.lock();
        let style = g.style_id(style);
        g.run(text, style)
    }

    /// Measures where the time of the bridge goes (off by default: no clock is read).
    pub fn set_profiling(&self, on: bool) {
        self.lock().profiling = on;
    }

    /// The profile since the last call, which it resets.
    pub fn take_profile(&self) -> TextProfile {
        std::mem::take(&mut self.lock().profile)
    }

    /// Glyph cache counters: (hits, misses, evictions).
    pub fn cache_counters(&self) -> (u64, u64, u64) {
        let g = self.lock();
        (g.cache.hits, g.cache.misses, g.cache.evictions)
    }

    /// Layout cache: (entries, evictions); run cache of this handle: (entries, bytes,
    /// evictions).
    pub fn text_cache_counters(&self) -> ((usize, u64), (usize, usize, u64)) {
        let g = self.lock();
        (
            (g.measures.len(), g.measures.evictions),
            (
                self.bitmaps.len(),
                self.bitmaps.cost(),
                self.bitmaps.evictions,
            ),
        )
    }

    /// The size of `call.text` in `style` (the measure hook with a style per node).
    pub fn measure_styled(&mut self, call: &MeasureCall<'_>, style: &TextStyle) -> Size {
        self.measure_in(call, Style::Given(style))
    }

    fn measure_in(&mut self, call: &MeasureCall<'_>, style: Style<'_>) -> Size {
        let c = call.constraint;
        let caching = self.caching;
        let mut guard = self.lock();
        let started = guard.profiling.then(Instant::now);
        let width = match (c.known_w, c.avail_w) {
            (Some(w), _) | (None, Avail::Definite(w)) => Some(w.max(0.0)),
            _ => None,
        };
        let min = c.known_w.is_none() && c.avail_w == Avail::MinContent;
        let style_id = match style {
            Style::Default => {
                let s = guard.style.clone();
                guard.style_id(&s)
            }
            Style::Given(s) => guard.style_id(s),
            Style::Node(t) => guard.node_style_id(t),
        };
        let key = (
            source_hash(call.text.as_bytes()),
            style_id,
            width.map_or(u64::MAX, |w| u64::from(w.to_bits())),
            min,
        );
        let cached = if caching {
            guard
                .measures
                .get(&key)
                .filter(|(text, _)| text == call.text)
                .map(|(_, size)| *size)
        } else {
            None
        };
        let hit = cached.is_some();
        let size = cached.unwrap_or_else(|| {
            let Inner {
                fonts,
                engine,
                styles,
                ..
            } = &mut *guard;
            let style = styles.get(style_id as usize)?;
            let size = engine
                .layout(fonts, call.text, style, width)
                .ok()
                .map(|mut layout| {
                    if min {
                        layout.relayout(Some(layout.min_content_width()));
                    }
                    (layout.width(), layout.height())
                });
            if caching {
                guard.measures.insert(key, (call.text.to_owned(), size));
            }
            size
        });
        if started.is_some() {
            guard.profile.measures += 1;
            guard.profile.measure_hits += u64::from(hit);
            guard.profile.measure_ns += ns(started);
        }
        size.map_or_else(Size::default, |(w, h)| Size {
            w: c.known_w.unwrap_or(w),
            h: c.known_h.unwrap_or(h),
        })
    }

    /// Lays out and composes a run at `scale`; `None` for an unknown run or one with no glyph.
    fn compose(&self, run: GlyphRunId, scale: f32) -> Option<RunBitmap> {
        let mut guard = self.lock();
        let profiling = guard.profiling;
        let Inner {
            fonts,
            engine,
            cache,
            runs,
            profile,
            ..
        } = &mut *guard;
        let (text, style) = runs.get(run)?;
        let mut style = style.clone();
        style.size_px *= scale;
        style.letter_spacing *= scale;
        if let LineHeight::Px(p) = style.line_height {
            style.line_height = LineHeight::Px(p * scale);
        }
        let started = profiling.then(Instant::now);
        let layout = engine.layout(fonts, text, &style, None).ok()?;
        profile.layout_ns += ns(started);
        let started = profiling.then(Instant::now);

        // Place every glyph bitmap, then compose them into one.
        let mut placed: Vec<Placed> = Vec::new();
        for run in layout.runs() {
            let face = fonts.face(run.font)?;
            for g in layout.run_glyphs(run) {
                let key = GlyphKey::new(run.font, g.id, style.size_px, g.x);
                let Some(bmp) = cache.get(&OutlineRasteriser, face, key) else {
                    continue;
                };
                placed.push(Placed {
                    x: g.x.floor() as i32 + bmp.left,
                    y: g.y.round() as i32 + bmp.top,
                    w: bmp.width,
                    h: bmp.height,
                    alpha: bmp.alpha.clone(),
                });
            }
        }
        let left = placed.iter().map(|p| p.x).min()?;
        let top = placed.iter().map(|p| p.y).min()?;
        let right = placed.iter().map(|p| p.x + px(p.w)).max()?;
        let bottom = placed.iter().map(|p| p.y + px(p.h)).max()?;
        let (w, h) = ((right - left) as u32, (bottom - top) as u32);
        profile.raster_ns += ns(started);
        let started = profiling.then(Instant::now);
        let mut alpha = vec![0u8; w as usize * h as usize];
        for p in &placed {
            for row in 0..p.h as usize {
                let at =
                    (p.y - top) as usize * w as usize + row * w as usize + (p.x - left) as usize;
                let src = &p.alpha[row * p.w as usize..(row + 1) * p.w as usize];
                for (a, s) in alpha[at..at + p.w as usize].iter_mut().zip(src) {
                    *a = a.saturating_add(*s);
                }
            }
        }
        profile.compose_ns += ns(started);
        Some(RunBitmap {
            width: w,
            height: h,
            left,
            top,
            alpha,
        })
    }
}

/// Which style a measure uses.
#[derive(Clone, Copy)]
enum Style<'a> {
    Default,
    Given(&'a TextStyle),
    Node(NodeText),
}

impl Measure for TextBridge {
    fn measure(&mut self, call: &MeasureCall<'_>) -> Size {
        self.measure_in(call, Style::Default)
    }
}

impl GlyphSource for TextBridge {
    fn trim(&mut self) {
        TextBridge::trim(self);
    }

    fn bitmap(&mut self, run: GlyphRunId, scale: f32) -> Option<GlyphBitmap<'_>> {
        let profiling = {
            let mut g = self.lock();
            g.profile.bitmaps += u64::from(g.profiling);
            g.profiling
        };
        let key = (run.0, scale.to_bits());
        let found = self.caching && self.bitmaps.get(&key).is_some();
        let cached = if found {
            true
        } else {
            let built = self.compose(run, scale)?;
            // A run larger than the whole cache is drawn but not kept.
            if self.caching && run_cost(&built) <= RUN_BYTES {
                self.bitmaps.insert(key, built);
                true
            } else {
                self.last = Some(built);
                false
            }
        };
        if profiling && found {
            self.lock().profile.bitmap_hits += 1;
        }
        let b = if cached {
            self.bitmaps.get(&key)?
        } else {
            self.last.as_ref()?
        };
        Some(GlyphBitmap {
            width: b.width,
            height: b.height,
            left: b.left,
            top: b.top,
            alpha: &b.alpha,
        })
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_cache;
#[cfg(test)]
mod tests_query;
#[cfg(test)]
mod tests_runs;
