//! What an imported source needs in an export, for the cook step of `atlas-assets`
//! (build-system design, section 6.2, EX-2).
//!
//! - A settings document (`tex/rock.png.atl`, type `import`) names its source (`tex/rock.png`),
//!   so a reference to the asset id reaches the picture.
//! - A source an importer accepts is imported with its settings: the files the import read (a
//!   model's buffers and pictures) and its settings document are reached. A source that does not
//!   import is a problem of the cook, with the importer's code.
//! - A file no importer accepts names nothing and is packed as it is.
//!
//! The import here only proves the source imports and finds what it reads. What is packed is the
//! cook's choice (`atlas_assets::Packed`): the product an importer makes, or the source itself.

use atlas_assets::{CookRules, Named, Project, ProjectPath};
use atlas_core::Result;
use atlas_format::Document;

use crate::importer::ImporterSet;
use crate::project::{import_reads, sidecar_path};

/// The document type of a settings document.
const SETTINGS_TYPE: &str = "import"; // fixed: the header type of `ImportSettings`
/// The extension a settings document adds to its source's path.
const SETTINGS_EXTENSION: &str = ".atl"; // fixed: `sidecar_path` adds it

/// The cook rules of the sources an [`ImporterSet`] imports.
pub struct ImportRules<'a> {
    set: &'a ImporterSet,
    #[cfg(feature = "audio")]
    sounds: Option<&'a dyn crate::SoundCache>,
}

impl<'a> ImportRules<'a> {
    /// The rules of the sources `set` imports.
    #[must_use]
    pub fn new(set: &'a ImporterSet) -> Self {
        Self {
            set,
            #[cfg(feature = "audio")]
            sounds: None,
        }
    }

    /// The same rules, with the cooked sounds kept in `cache`.
    #[cfg(feature = "audio")]
    #[must_use]
    pub fn with_sounds(mut self, cache: &'a dyn crate::SoundCache) -> Self {
        self.sounds = Some(cache);
        self
    }
}

/// The sound file `path` of `project` with its import settings, as an export packs it, kept in
/// `cache`. The errors name the file.
///
/// # Errors
/// As [`cooked_product`](crate::cooked_product) and of reading the file.
#[cfg(feature = "audio")]
pub fn cooked_sound(
    project: &Project,
    path: &ProjectPath,
    cache: Option<&dyn crate::SoundCache>,
) -> Result<atlas_assets::SoundProduct> {
    let settings = sidecar_path(path)?;
    let text = if project.exists(&settings) {
        Some(project.read(&settings)?)
    } else {
        None
    };
    let bytes = project.read_bytes(path)?;
    crate::cooked_product(path.as_str(), &bytes, text.as_deref(), cache)
}

fn named(place: &str, target: &str) -> Named {
    Named {
        place: place.to_owned(),
        target: target.to_owned(),
    }
}

impl CookRules for ImportRules<'_> {
    fn document_files(
        &self,
        _project: &Project,
        path: &ProjectPath,
        document: &Document,
    ) -> Result<Vec<Named>> {
        let source = path.as_str().strip_suffix(SETTINGS_EXTENSION);
        match source {
            Some(source)
                if document.header.doc_type == SETTINGS_TYPE && self.set.find(source).is_ok() =>
            {
                Ok(vec![named("(source)", source)])
            }
            _ => Ok(Vec::new()),
        }
    }

    fn source_files(&self, project: &Project, path: &ProjectPath) -> Result<Vec<Named>> {
        if self.set.find(path.as_str()).is_err() {
            return Ok(Vec::new());
        }
        let settings = sidecar_path(path)?;
        #[cfg(feature = "audio")]
        if crate::sound::is_sound(path.as_str()) {
            cooked_sound(project, path, self.sounds)?;
        }
        let mut out: Vec<Named> = import_reads(project, self.set, path)?
            .iter()
            .map(|read| named("(import)", read.as_str()))
            .collect();
        if project.exists(&settings) {
            out.push(named("(settings)", settings.as_str()));
        }
        Ok(out)
    }

    fn is_content(&self, _path: &ProjectPath) -> bool {
        true
    }
}
