//! The importer contract and the set of importers a tool knows.

use atlas_core::{err, Result};

use crate::context::{ImportContext, NoFiles};
use crate::errors::NO_IMPORTER;
use crate::gltf::{GltfImporter, ModelAsset};
use crate::settings::ImportSettings;
use crate::texture::{JpegImporter, TextureAsset, TextureImporter};

/// What an importer produced.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
// With sounds the two largest variants are close in size, and the lint has nothing to say.
#[cfg_attr(
    not(feature = "audio"),
    expect(
        clippy::large_enum_variant,
        reason = "one value per imported file, moved once; boxing the model would change the public API for every caller"
    )
)]
pub enum Imported {
    /// A texture.
    Texture(TextureAsset),
    /// A model: meshes, materials, textures and a scene document.
    Model(ModelAsset),
    /// A sound: an effect cooked to QOA or PCM, or music kept for decoding at run time.
    #[cfg(feature = "audio")]
    Sound(crate::sound::SoundAsset),
}

/// Turns the bytes of a source file into a typed asset. Importing is a pure function of the bytes
/// and the settings: no clock, no random numbers, no file access.
pub trait Importer: Send + Sync {
    /// A stable name, such as `atlas.texture.png`.
    fn id(&self) -> &'static str;

    /// Lower-case file extensions this importer accepts, without the dot.
    fn extensions(&self) -> &'static [&'static str];

    /// Imports `bytes`.
    ///
    /// # Errors
    /// A coded `ATL-IMPORT-*` error with a hint; never a panic, whatever the bytes.
    fn import(&self, bytes: &[u8], settings: &ImportSettings) -> Result<Imported>;

    /// Imports `bytes` that may refer to other files (a model's buffers and images), which are
    /// read through `cx`. An importer whose sources are self-contained keeps the default.
    ///
    /// # Errors
    /// As [`Importer::import`], and the errors of the context.
    fn import_with(
        &self,
        cx: &mut dyn ImportContext,
        bytes: &[u8],
        settings: &ImportSettings,
    ) -> Result<Imported> {
        let _ = cx;
        self.import(bytes, settings)
    }
}

/// The importers available, found by file extension.
pub struct ImporterSet {
    importers: Vec<Box<dyn Importer>>,
}

impl ImporterSet {
    /// The importers that ship with the engine.
    #[must_use]
    pub fn standard() -> Self {
        Self {
            importers: vec![
                Box::new(TextureImporter),
                Box::new(JpegImporter),
                Box::new(GltfImporter::default()),
                #[cfg(feature = "audio")]
                Box::new(crate::sound::SoundImporter::default()),
            ],
        }
    }

    /// Adds an importer.
    pub fn add(&mut self, importer: Box<dyn Importer>) {
        self.importers.push(importer);
    }

    /// The importers, in the order they were added.
    pub fn iter(&self) -> impl Iterator<Item = &dyn Importer> {
        self.importers.iter().map(Box::as_ref)
    }

    /// The importer for a file name, by extension (ignoring case).
    ///
    /// # Errors
    /// `ATL-IMPORT-0004` if none accepts it.
    pub fn find(&self, file_name: &str) -> Result<&dyn Importer> {
        let name = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
        let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
        self.iter()
            .find(|importer| {
                importer
                    .extensions()
                    .iter()
                    .any(|accepted| accepted.eq_ignore_ascii_case(extension))
            })
            .ok_or_else(|| err!(NO_IMPORTER, file = file_name))
    }

    /// Finds the importer of `file_name` and runs it.
    ///
    /// # Errors
    /// `ATL-IMPORT-0004` or the importer's error.
    pub fn import(
        &self,
        file_name: &str,
        bytes: &[u8],
        settings: &ImportSettings,
    ) -> Result<Imported> {
        self.import_with(file_name, &mut NoFiles, bytes, settings)
    }

    /// Like [`ImporterSet::import`], with the files the source may refer to read through `cx`.
    ///
    /// # Errors
    /// `ATL-IMPORT-0004` or the importer's error.
    pub fn import_with(
        &self,
        file_name: &str,
        cx: &mut dyn ImportContext,
        bytes: &[u8],
        settings: &ImportSettings,
    ) -> Result<Imported> {
        self.find(file_name)?.import_with(cx, bytes, settings)
    }
}
