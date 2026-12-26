//! The importers over a project folder.

use std::collections::{BTreeMap, BTreeSet};

use atlas_assets::{AssetEntry, Project, ProjectPath};
use atlas_core::{err, AtlasError, Result};
use atlas_format::{Editor, StableId};
use atlas_history::Hash;
use atlas_reflect::Value;

use crate::context::{ImportContext, ProjectContext};
use crate::errors::IO;
use crate::importer::{Imported, ImporterSet};
use crate::settings::ImportSettings;

/// The settings document of a source file: its path with `.atl` added.
///
/// # Errors
/// `ATL-ASSET-0003` if the result is not a valid project path.
pub fn sidecar_path(source: &ProjectPath) -> Result<ProjectPath> {
    ProjectPath::new(&format!("{source}.atl"))
}

/// An imported asset and its entry in the project index.
#[derive(Clone, Debug, PartialEq)]
pub struct Registered {
    /// What the importer produced.
    pub imported: Imported,
    /// The entry the project index lists for it: the settings document, its id and its hash.
    pub entry: AssetEntry,
}

/// The settings of a source file and the text they were read from (none if there is no
/// settings document, which means the defaults).
fn settings_of(
    project: &Project,
    source: &ProjectPath,
) -> Result<(ImportSettings, Option<String>)> {
    let side = sidecar_path(source)?;
    let mut full = project.root().to_path_buf();
    full.extend(side.segments());
    if std::fs::symlink_metadata(&full).is_err() {
        return Ok((ImportSettings::default(), None));
    }
    let text = project.read(&side)?;
    let settings = ImportSettings::parse(side.as_str(), &text)?;
    Ok((settings, Some(text)))
}

fn import_with(
    project: &Project,
    set: &ImporterSet,
    source: &ProjectPath,
    settings: &ImportSettings,
) -> Result<Imported> {
    let bytes = project.read_bytes(source)?;
    let mut context = ProjectContext::new(project, source);
    set.import_with(source.as_str(), &mut context, &bytes, settings)
}

/// Imports a source file of the project with its settings document and returns the other files
/// of the project the import read (a model's buffers and pictures), in the order it read them.
///
/// # Errors
/// The errors of reading and of the importer.
pub(crate) fn import_reads(
    project: &Project,
    set: &ImporterSet,
    source: &ProjectPath,
) -> Result<Vec<ProjectPath>> {
    let (settings, _) = settings_of(project, source)?;
    let bytes = project.read_bytes(source)?;
    let mut context = ProjectContext::new(project, source);
    set.import_with(source.as_str(), &mut context, &bytes, &settings)?;
    Ok(context.reads().to_vec())
}

/// The files of a project an import looked at and the content of each: the source, its settings
/// document and the files it names. One that is not there is among them, with no content, so a
/// file made later is a change too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reads(BTreeMap<ProjectPath, Option<Hash>>);

impl Reads {
    /// The files at `paths` as they are now (a path that names no file of the project is left
    /// out).
    #[must_use]
    pub fn now<'a>(project: &Project, paths: impl IntoIterator<Item = &'a str>) -> Self {
        let mut reads = Self::default();
        for path in paths.into_iter().filter_map(|p| ProjectPath::new(p).ok()) {
            let bytes = project.read_bytes(&path);
            reads.note(project, path, &bytes);
        }
        reads
    }

    /// The files, sorted by path, with the hash of the content of each that is there.
    pub fn iter(&self) -> impl Iterator<Item = (&ProjectPath, Option<Hash>)> {
        self.0.iter().map(|(path, content)| (path, *content))
    }

    /// The hash of the content of the file at `path`, if it was looked at and is there.
    #[must_use]
    pub fn content(&self, path: &ProjectPath) -> Option<Hash> {
        self.0.get(path).copied().flatten()
    }

    /// Records what reading `path` gave. A file that is there and cannot be read is not an absent
    /// one: its content is the reason.
    fn note(&mut self, project: &Project, path: ProjectPath, bytes: &Result<Vec<u8>>) {
        let content = match bytes {
            Ok(bytes) => Some(Hash::of(bytes)),
            Err(error) => project
                .exists(&path)
                .then(|| Hash::of(error.to_string().as_bytes())),
        };
        self.0.insert(path, content);
    }
}

/// A [`ProjectContext`] that notes what it reads, also the files that are missing.
struct Noted<'a> {
    files: ProjectContext<'a>,
    project: &'a Project,
    source: &'a ProjectPath,
    reads: &'a mut Reads,
}

impl ImportContext for Noted<'_> {
    fn read(&mut self, relative: &str) -> Result<Vec<u8>> {
        let bytes = self.files.read(relative);
        let source = self.source.as_str();
        let folder = source.rfind('/').map_or("", |end| &source[..=end]);
        if let Ok(path) = ProjectPath::new(&format!("{folder}{relative}")) {
            self.reads.note(self.project, path, &bytes);
        }
        bytes
    }
}

/// As [`import_file`], and adds to `reads` every file the result depends on, also when the import
/// fails. Two imports whose files have the same content give the same asset.
///
/// # Errors
/// As [`import_file`].
pub fn import_file_noting(
    project: &Project,
    set: &ImporterSet,
    source: &ProjectPath,
    reads: &mut Reads,
) -> Result<Imported> {
    let side = sidecar_path(source)?;
    let text = project.read_bytes(&side);
    reads.note(project, side, &text);
    let bytes = project.read_bytes(source);
    reads.note(project, source.clone(), &bytes);
    let (settings, _) = settings_of(project, source)?;
    let mut context = Noted {
        files: ProjectContext::new(project, source),
        project,
        source,
        reads,
    };
    set.import_with(source.as_str(), &mut context, &bytes?, &settings)
}

/// Imports a source file of the project with its settings document (defaults if it has none).
///
/// # Errors
/// The errors of reading and of the importer.
pub fn import_file(project: &Project, set: &ImporterSet, source: &ProjectPath) -> Result<Imported> {
    let (settings, _) = settings_of(project, source)?;
    import_with(project, set, source, &settings)
}

/// Imports a source file and makes sure its settings document holds a stable id, so the asset
/// index of the project lists it. An existing document that already has an id is not touched;
/// one without gets an `id` field added to its text, keeping its comments and layout.
///
/// # Errors
/// The errors of [`import_file`], and `ATL-IMPORT-0006` if the document cannot be written.
pub fn register(project: &Project, set: &ImporterSet, source: &ProjectPath) -> Result<Registered> {
    let (mut settings, existing) = settings_of(project, source)?;
    let imported = import_with(project, set, source, &settings)?;
    let side = sidecar_path(source)?;
    let text = match existing {
        Some(text) if settings.id.is_some() => text,
        existing => {
            let prefix = match &imported {
                Imported::Texture(_) => "tex",
                Imported::Model(_) => "mdl",
                #[cfg(feature = "audio")]
                Imported::Sound(_) => "snd",
            };
            let id = StableId::derive(prefix, source.as_str().as_bytes())?;
            // A document written by hand keeps its comments and layout: only the id is added.
            let text = if let Some(text) = existing {
                let value = Value::Str(id.as_str().to_owned());
                Editor::new(side.as_str()).insert_field(&text, &[], "id", &value)?
            } else {
                settings.id = Some(id.clone());
                settings.to_text()?
            };
            settings.id = Some(id);
            let mut full = project.root().to_path_buf();
            full.extend(side.segments());
            atlas_core::fs::write_atomically(&full, text.as_bytes())
                .map_err(|error| err!(IO, action = "write", path = side, reason = error))?;
            text
        }
    };
    let Some(id) = settings.id else {
        return Err(AtlasError::Internal("registered without an id".to_owned()));
    };
    Ok(Registered {
        imported,
        entry: AssetEntry {
            id,
            path: side,
            hash: Hash::of(text.as_bytes()),
        },
    })
}

/// Imports every source file of the project that an importer accepts and returns the ones that
/// fail, sorted by path. Writes nothing.
///
/// # Errors
/// Errors of listing the project; problems of single files are in the result.
pub fn check_project(
    project: &Project,
    set: &ImporterSet,
) -> Result<Vec<(ProjectPath, AtlasError)>> {
    let mut sources = BTreeSet::new();
    for importer in set.iter() {
        for extension in importer.extensions() {
            sources.extend(project.list_files(extension)?.documents);
        }
    }
    let mut problems = Vec::new();
    for source in sources {
        if let Err(error) = import_file(project, set, &source) {
            problems.push((source, error));
        }
    }
    Ok(problems)
}
