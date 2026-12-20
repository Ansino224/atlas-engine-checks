//! The importers over a project folder.

use std::collections::BTreeSet;

use atlas_assets::{AssetEntry, Project, ProjectPath};
use atlas_core::{err, AtlasError, Result};
use atlas_format::{Editor, StableId};
use atlas_history::Hash;
use atlas_reflect::Value;

use crate::context::ProjectContext;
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
