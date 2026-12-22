//! The font system: the fonts a project owns, found by family, weight, stretch and style.
//!
//! A [`FontSystem`] is a value the app owns. It reads nothing but the bytes and paths it is
//! given; the fonts installed on the machine are visible only after
//! [`FontSystem::load_system_fonts`], which exists with the Cargo feature `system-fonts`.
//! Then [`FontSystem::resolve_face`] (what layout calls) adopts the installed face of a family
//! on first use, and layout adopts the fallback faces the shaper picks for other scripts, so
//! matching and the glyph path see them like faces added by bytes (licence
//! [`SYSTEM_LICENCE`]).

use std::path::Path;
use std::sync::Arc;

use atlas_core::{err, Result};
use parley::fontique::Blob;
use parley::FontContext;

use crate::errors::{FONT_LICENCE_MISSING, FONT_PARSE_FAILED, FONT_TOO_LARGE};
use crate::face::{FontFace, FontId, SkrifaFace};
use crate::manifest::FontManifest;

/// The largest font file the system accepts, in bytes.
pub const MAX_FONT_BYTES: usize = 64 << 20; // fixed: bound on untrusted font data (CJK fonts reach tens of MiB)

/// The licence id of a face adopted from the fonts installed on the machine.
pub const SYSTEM_LICENCE: &str = "system font, not redistributed"; // fixed: never exported with a project

/// What the caller asks of a font: families in order of preference and the style wanted.
#[derive(Clone, Debug, PartialEq)]
pub struct FontQuery {
    /// Family names, first choice first (compared ignoring case).
    pub families: Vec<String>,
    /// Weight wanted (400 regular, 700 bold).
    pub weight: u16,
    /// Stretch wanted in percent (100 normal).
    pub stretch: u16,
    /// Italic wanted.
    pub italic: bool,
}

impl FontQuery {
    /// Regular weight, normal stretch and upright style for the given families.
    pub fn new(families: &[&str]) -> Self {
        Self {
            families: families.iter().map(|f| (*f).to_owned()).collect(),
            weight: 400,
            stretch: 100,
            italic: false,
        }
    }
}

/// The fonts of one project. Cloning copies the index, not the font bytes.
#[derive(Clone, Default)]
pub struct FontSystem {
    faces: Vec<Arc<SkrifaFace>>,
    defaults: Vec<String>,
    generation: u64,
    system: bool,
    pub(crate) context: FontContext,
}

impl std::fmt::Debug for FontSystem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontSystem")
            .field("faces", &self.faces.len())
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

impl FontSystem {
    /// An empty font system: no font, no system fonts.
    pub fn new() -> Self {
        // `Collection::default` allows system fonts when the feature is compiled; this system
        // starts without them.
        let context = FontContext {
            collection: parley::fontique::Collection::new(parley::fontique::CollectionOptions {
                shared: false,
                system_fonts: false,
            }),
            source_cache: parley::fontique::SourceCache::default(),
        };
        Self {
            faces: Vec::new(),
            defaults: Vec::new(),
            generation: 0,
            system: false,
            context,
        }
    }

    /// Adds the fonts in `bytes` (one face, or every face of a collection) under a licence id.
    /// The bytes are checked for size and read once; adding the same bytes again returns the
    /// faces already there. A font file with no family name is refused.
    pub fn add_font_bytes(
        &mut self,
        bytes: impl Into<Vec<u8>>,
        licence: &str,
    ) -> Result<Vec<FontId>> {
        let bytes: Vec<u8> = bytes.into();
        if bytes.len() > MAX_FONT_BYTES {
            return Err(err!(
                FONT_TOO_LARGE,
                len = bytes.len(),
                max = MAX_FONT_BYTES
            ));
        }
        let blob = Blob::from(bytes);
        let first = self.faces.len() as u32;
        let mut faces = SkrifaFace::open_all(&blob, first)?;
        let hash = faces.first().map_or(0, |f| f.info().source_hash);
        let existing: Vec<FontId> = self
            .faces
            .iter()
            .filter(|f| f.info().source_hash == hash)
            .map(|f| f.id())
            .collect();
        if !existing.is_empty() {
            return Ok(existing);
        }
        for f in &mut faces {
            f.set_licence(licence);
        }
        self.context.collection.register_fonts(blob, None);
        let ids = faces.iter().map(FontFace::id).collect();
        for f in faces {
            if self.defaults.is_empty() {
                self.defaults.push(f.info().family.clone());
            }
            self.faces.push(Arc::new(f));
        }
        self.generation += 1;
        Ok(ids)
    }

    /// Reads a font file through a path the caller resolved from the project (its asset path).
    pub fn add_font_path(&mut self, path: &Path, licence: &str) -> Result<Vec<FontId>> {
        let io = |e: std::io::Error| {
            err!(
                FONT_PARSE_FAILED,
                reason = format!("cannot read the file: {}", e.kind())
            )
        };
        let len = std::fs::metadata(path).map_err(io)?.len();
        if len > MAX_FONT_BYTES as u64 {
            return Err(err!(FONT_TOO_LARGE, len = len, max = MAX_FONT_BYTES));
        }
        self.add_font_bytes(std::fs::read(path).map_err(io)?, licence)
    }

    /// Makes the fonts installed on this machine visible to layout. The result depends on the
    /// machine: a project that must be reproducible never calls it.
    #[cfg(feature = "system-fonts")]
    pub fn load_system_fonts(&mut self) {
        self.context.collection.load_system_fonts();
        self.system = true;
        self.generation += 1;
    }

    /// Whether the installed fonts were loaded.
    pub fn has_system_fonts(&self) -> bool {
        self.system
    }

    /// The face for a query, as [`FontSystem::match_face`], after adopting from the installed
    /// fonts (when they are loaded) the best face of the first family of the query or of the
    /// defaults that the machine has, or of the system sans-serif when no family matches.
    /// Faces the project added keep priority for their family. Deterministic on one machine:
    /// families are tried in order and the face within a family is the shaper match.
    pub fn resolve_face(&mut self, q: &FontQuery) -> Option<FontId> {
        #[cfg(feature = "system-fonts")]
        if self.system {
            self.adopt_system(q);
        }
        self.match_face(q)
    }

    #[cfg(feature = "system-fonts")]
    fn adopt_system(&mut self, q: &FontQuery) {
        use parley::fontique::{FontStyle, FontWeight, FontWidth, GenericFamily};
        let own = |fs: &Self, name: &str| {
            fs.faces.iter().any(|f| {
                f.info().licence != SYSTEM_LICENCE && f.info().family.eq_ignore_ascii_case(name)
            })
        };
        let names: Vec<String> = q.families.iter().chain(&self.defaults).cloned().collect();
        let mut families = Vec::new();
        for name in &names {
            if own(self, name) {
                return;
            }
            if let Some(f) = self.context.collection.family_by_name(name) {
                families.push(f);
                break;
            }
        }
        if families.is_empty() {
            let ids: Vec<_> = self
                .context
                .collection
                .generic_families(GenericFamily::SansSerif)
                .collect();
            families.extend(
                ids.into_iter()
                    .filter_map(|id| self.context.collection.family(id)),
            );
        }
        let style = if q.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        for family in families {
            let Some(font) = family.match_font(
                FontWidth::from_percentage(f32::from(q.stretch)),
                style,
                FontWeight::new(f32::from(q.weight)),
                true,
            ) else {
                continue;
            };
            let index = font.index();
            if let Some(blob) = font.load(Some(&mut self.context.source_cache)) {
                if self.adopt(&blob, index).is_some() {
                    return;
                }
            }
        }
    }

    /// The face of `data` at `index`, added with [`SYSTEM_LICENCE`] when the system lacks it
    /// (the shaper picked it from the installed fonts). `None` when the bytes do not parse.
    pub(crate) fn adopt(&mut self, data: &Blob<u8>, index: u32) -> Option<FontId> {
        if let Some(f) = self
            .faces
            .iter()
            .find(|f| f.data().id() == data.id() && f.index() == index)
        {
            return Some(f.id());
        }
        let id = FontId(u32::try_from(self.faces.len()).ok()?);
        let mut face = SkrifaFace::open(data.clone(), index, id).ok()?;
        face.set_licence(SYSTEM_LICENCE);
        self.faces.push(Arc::new(face));
        self.generation += 1;
        Some(id)
    }

    /// Sets the families tried after the ones a style names (in this order). Without a call it
    /// is the family of the first font added.
    pub fn set_default_families(&mut self, families: &[&str]) {
        self.defaults = families.iter().map(|f| (*f).to_owned()).collect();
        self.generation += 1;
    }

    /// The default families.
    pub fn default_families(&self) -> &[String] {
        &self.defaults
    }

    /// Changes whenever the set of fonts changes; layout caches key on it.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The face with this id.
    pub fn face(&self, id: FontId) -> Option<&dyn FontFace> {
        self.faces.get(id.0 as usize).map(|f| &**f as &dyn FontFace)
    }

    pub(crate) fn skrifa_face(&self, id: FontId) -> Option<&Arc<SkrifaFace>> {
        self.faces.get(id.0 as usize)
    }

    /// The ids of every face, in the order they were added.
    pub fn ids(&self) -> impl Iterator<Item = FontId> + '_ {
        self.faces.iter().map(|f| f.id())
    }

    /// What the system holds, as a manifest (family, style, licence and hash of each face).
    pub fn manifest(&self) -> FontManifest {
        FontManifest {
            entries: self.faces.iter().map(|f| f.info().clone()).collect(),
        }
    }

    /// Checks the system against a manifest: every entry must name a licence and be held with
    /// the same bytes.
    pub fn check_manifest(&self, manifest: &FontManifest) -> Result<()> {
        manifest.check_licences()?;
        for e in &manifest.entries {
            if !self
                .faces
                .iter()
                .any(|f| f.info().source_hash == e.source_hash)
            {
                return Err(err!(
                    FONT_LICENCE_MISSING,
                    family = format!("{} (its bytes are not in the font system)", e.family)
                ));
            }
        }
        Ok(())
    }

    /// The face for a query. **Fallback order**: (1) each family of the query, in order, case
    /// ignored; within a family the face is chosen by the CSS rules: stretch first (narrower
    /// first when the wanted stretch is 100 or less, wider first otherwise), then style (the
    /// wanted one, else the other), then weight (for 400 to 500 the exact weight, then up to
    /// 500, then lighter, then heavier; below 400 lighter first, then heavier; above 500 heavier
    /// first, then lighter); (2) each default family of the system with the same rules; (3) the
    /// first face added. `None` only when the system holds no font.
    pub fn match_face(&self, q: &FontQuery) -> Option<FontId> {
        let defaults = self.defaults.iter();
        for family in q.families.iter().chain(defaults) {
            let ids: Vec<FontId> = self
                .faces
                .iter()
                .filter(|f| f.info().family.eq_ignore_ascii_case(family))
                .map(|f| f.id())
                .collect();
            if !ids.is_empty() {
                return Some(self.best_in(&ids, q));
            }
        }
        self.faces.first().map(|f| f.id())
    }

    fn best_in(&self, ids: &[FontId], q: &FontQuery) -> FontId {
        let info = |id: FontId| self.faces[id.0 as usize].info();
        let mut set: Vec<FontId> = ids.to_vec();
        // Stretch.
        let stretches: Vec<u16> = set.iter().map(|i| info(*i).stretch).collect();
        let best = pick(q.stretch, &stretches, q.stretch <= 100);
        set.retain(|i| info(*i).stretch == best);
        // Style.
        if set.iter().any(|i| info(*i).italic == q.italic) {
            set.retain(|i| info(*i).italic == q.italic);
        }
        // Weight.
        let weights: Vec<u16> = set.iter().map(|i| info(*i).weight).collect();
        let w = pick_weight(q.weight, &weights);
        set.retain(|i| info(*i).weight == w);
        set[0]
    }
}

/// The value of `have` nearest to `want`: the exact one, else the nearest on the preferred side
/// (`narrower_first`), else the nearest on the other.
fn pick(want: u16, have: &[u16], below_first: bool) -> u16 {
    if have.contains(&want) {
        return want;
    }
    let below = have.iter().copied().filter(|v| *v < want).max();
    let above = have.iter().copied().filter(|v| *v > want).min();
    let (first, second) = if below_first {
        (below, above)
    } else {
        (above, below)
    };
    first.or(second).unwrap_or(want)
}

/// The CSS weight rule.
fn pick_weight(want: u16, have: &[u16]) -> u16 {
    if have.contains(&want) {
        return want;
    }
    let lighter = have.iter().copied().filter(|v| *v < want).max();
    let heavier = have.iter().copied().filter(|v| *v > want).min();
    let choice = if (400..=500).contains(&want) {
        let up_to_500 = have
            .iter()
            .copied()
            .filter(|v| *v > want && *v <= 500)
            .min();
        up_to_500.or(lighter).or(heavier)
    } else if want < 400 {
        lighter.or(heavier)
    } else {
        heavier.or(lighter)
    };
    choice.unwrap_or(want)
}
