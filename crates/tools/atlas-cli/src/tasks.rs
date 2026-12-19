//! The two tasks of the host: `check` (every document resolves and its identifiers and
//! references are well formed) and `build` (the same, and the resolved document is stored in the
//! content-addressed store and listed in a manifest).
//!
//! One task runs per document, with the action key of `(task, version, path)`. The files a
//! document's resolution read (its parents and fragments) are recorded with the result and
//! checked on the next run, so editing a parent re-runs exactly the documents that read it, and a
//! run with nothing changed reads every document once (to hash it), parses nothing it has
//! already checked and writes nothing. A document that fails to resolve is **never cached**: the
//! files it had read before failing are not known, so a stored failure could not be invalidated
//! when the missing parent appears.

use std::collections::BTreeMap;
use std::path::Path;

use atlas_assets::{
    build_manifest_text, check_references, input_hash, read_documents_with, AssetIndex, LayerCache,
    Project, ProjectPath, StatTable,
};
use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_format::{to_text, ComposeLimits, Limits};
use atlas_history::Hash;
use atlas_import::{check_project, ImporterSet};

use crate::actions::ActionCache;
use crate::errors::CHECK_FAILED;

/// The version of the logic of both tasks: raise it when what they compute changes, so old
/// results are not reused.
const TASK_VERSION: u32 = 3; // fixed: bumped by hand when the task logic changes
/// The folder of a project's own state (`atlas check` and `atlas build` keep their cache there).
pub const STATE_DIR: &str = ".atlas"; // fixed: the project state folder of the pipeline design
/// The folders under a state folder that `atlas clean` empties: the action cache and the build.
pub const CACHE_DIRS: [&str; 2] = ["cache", "build"]; // fixed: the folders `run_in` writes

/// What to do with each document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Validate only.
    Check,
    /// Validate, then store the resolved document.
    Build,
}

impl Mode {
    /// The name of the task, part of every action key.
    #[must_use]
    pub fn task(self) -> &'static str {
        match self {
            Mode::Check => "atlas.check",
            Mode::Build => "atlas.build",
        }
    }
}

/// What one run did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Documents looked at.
    pub documents: usize,
    /// Documents whose task ran.
    pub ran: usize,
    /// Documents answered from the cache.
    pub cached: usize,
    /// Problems: the path (or `(project)`) and the message, sorted by path.
    pub failures: Vec<(String, String)>,
    /// The first hint (the fix) of the failures that have one, by path and message.
    pub hints: BTreeMap<(String, String), String>,
    /// Things worth saying that are not failures.
    pub notes: Vec<String>,
    /// For a build, the output object of every document that built.
    pub outputs: BTreeMap<String, Hash>,
}

impl Summary {
    /// Whether nothing failed.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.failures.is_empty()
    }

    /// Records a failure given as [`described`] text: the message, and its hint if it has one.
    fn fail(&mut self, path: &str, text: &str) {
        let (message, hint) = match text.split_once(HINT_SEPARATOR) {
            Some((message, hint)) => (message, Some(hint)),
            None => (text, None),
        };
        if let Some(hint) = hint.filter(|hint| !hint.is_empty()) {
            self.hints
                .insert((path.to_owned(), message.to_owned()), hint.to_owned());
        }
        self.failures.push((path.to_owned(), message.to_owned()));
    }

    /// Records `error` as a failure of `path`, with its first hint, keeping the failures sorted.
    pub(crate) fn fail_with(&mut self, path: &str, error: &AtlasError) {
        self.fail(path, &described(error));
        self.failures.sort();
    }

    /// The hint of a failure, if it has one.
    #[must_use]
    pub fn hint(&self, path: &str, message: &str) -> Option<&str> {
        let key = (path.to_owned(), message.to_owned());
        self.hints
            .get(&key)
            .map(String::as_str)
            .filter(|hint| !hint.is_empty())
    }

    /// The summary, or `ATL-CLI-0002` if anything failed.
    ///
    /// # Errors
    /// `ATL-CLI-0002` with the counts.
    pub fn into_result(self) -> Result<Self> {
        if self.ok() {
            return Ok(self);
        }
        Err(AtlasError::coded(Diagnostic::new(
            &CHECK_FAILED,
            &[
                ("failed", self.failures.len().to_string()),
                ("total", self.documents.to_string()),
            ],
        )))
    }
}

/// Separates a message from its hint in a stored or passed-on failure.
const HINT_SEPARATOR: char = '\u{1f}'; // fixed: the ASCII unit separator, never in a message

/// The message of an error, followed by the separator and its first hint when it has one.
fn described(error: &AtlasError) -> String {
    let message = error.to_string();
    match error.to_diagnostic().hints.first() {
        Some(hint) => format!("{message}{HINT_SEPARATOR}{hint}"),
        None => message,
    }
}

/// The stored form of a result: a status line, then the payload (the resolved text of a build, or
/// the message of an error).
fn envelope(status: &str, payload: &str) -> Vec<u8> {
    format!("{status}\n{payload}").into_bytes()
}

fn open_envelope(bytes: &[u8]) -> std::result::Result<String, String> {
    let text = String::from_utf8_lossy(bytes);
    if let Some(payload) = text.strip_prefix("ok\n") {
        Ok(payload.to_owned())
    } else {
        Err(text.strip_prefix("error\n").unwrap_or(&text).to_owned())
    }
}

/// Separates the messages of one document in a stored error (a document can have several).
const MESSAGE_SEPARATOR: char = ''; // fixed: the ASCII record separator, never in a message

/// Runs the task on one document: the inputs it read and its stored result, or the message of a
/// failure whose inputs are unknown. `index` is the asset index of the project (none if it could
/// not be built): the references of the document are resolved against it and the answers it
/// depended on are recorded as inputs.
fn produce(
    project: &Project,
    index: Option<&AssetIndex>,
    layers: &mut LayerCache,
    name: &str,
    mode: Mode,
    limits: &Limits,
) -> std::result::Result<(BTreeMap<String, Hash>, Vec<u8>), String> {
    let resolved = layers
        .resolve(project, name, limits, &ComposeLimits::default())
        .map_err(|error| described(&error))?;
    let mut inputs = (*resolved.inputs).clone();
    let value = &resolved.document.value;
    let checked = match check_references(project, index, name, value) {
        Ok(checked) => checked,
        Err(error) => return Ok((inputs, envelope("error", &described(&error)))),
    };
    inputs.extend(checked.inputs);
    if !checked.problems.is_empty() {
        let messages: Vec<String> = checked.problems.iter().map(described).collect();
        let joined = messages.join(&MESSAGE_SEPARATOR.to_string());
        return Ok((inputs, envelope("error", &joined)));
    }
    let result = match mode {
        Mode::Check => envelope("ok", ""),
        Mode::Build => match to_text(&resolved.document) {
            Ok(text) => envelope("ok", &text),
            Err(error) => envelope("error", &described(&error)),
        },
    };
    Ok((inputs, result))
}

/// Runs `mode` over every `.atl` document of the project with the strict engine limits
/// ([`Limits::default`]); [`run_limited`] takes a project's own.
///
/// # Errors
/// The errors of [`run_limited`].
pub fn run(project: &Project, mode: Mode) -> Result<Summary> {
    run_limited(project, mode, &Limits::default())
}

/// Runs `mode` over every `.atl` document of the project, reading each with `limits` (`atlas
/// check` passes the project's, `atlas_project::format_limits`).
///
/// The cache lives in `.atlas/cache` and a build writes `.atlas/build/manifest.txt`; nothing
/// outside `.atlas` is written.
///
/// # Errors
/// Errors of the environment only (the project cannot be listed, the cache cannot be written);
/// problems of the documents are in [`Summary::failures`].
pub fn run_limited(project: &Project, mode: Mode, limits: &Limits) -> Result<Summary> {
    run_in(project, mode, limits, &project.root().join(STATE_DIR))
}

/// [`run_limited`] with its cache and build manifest in the folder `state` (`<state>/cache`,
/// `<state>/build/manifest.txt`) instead of the project's `.atlas`: an export keeps its build
/// outside the project (build-system design, section 6.1). Nothing else is written.
///
/// # Errors
/// The errors of [`run_limited`].
pub fn run_in(project: &Project, mode: Mode, limits: &Limits, state: &Path) -> Result<Summary> {
    // What a run read and checked holds for the limits it read with: a project's own limits get
    // their own file table and action keys, so changing them reads and checks everything again.
    let tag = limits_tag(limits);
    let stat_path = state.join("cache").join(format!("stat{tag}.txt"));
    let task = format!("{}{tag}", mode.task());
    let mut file_table = StatTable::load(&stat_path, project.max_file_bytes());
    let read = read_documents_with(project, limits, &mut file_table)?;
    let mut summary = Summary {
        documents: read.documents.len(),
        ..Summary::default()
    };
    for (path, error) in &read.problems {
        if !read.documents.contains_key(path) {
            summary.fail(path.as_str(), &described(error));
        }
    }
    for skipped in &read.skipped {
        summary.notes.push(format!(
            "`{}` was left out: {}",
            skipped.path, skipped.reason
        ));
    }
    let index = match AssetIndex::from_entries(read.entries.clone()) {
        Ok(index) => Some(index),
        Err(error) => {
            summary.fail("(project)", &described(&error));
            None
        }
    };
    let mut cache = ActionCache::open(&state.join("cache"))?;
    if let Some(damage) = cache.damage() {
        summary.notes.push(damage.to_owned());
    }
    let mut layers = LayerCache::new();
    let current = |name: &str| -> Option<Hash> {
        if name.contains(':') {
            return input_hash(project, index.as_ref(), name);
        }
        let path = ProjectPath::new(name).ok()?;
        match read.documents.get(&path) {
            Some(hash) => Some(*hash),
            None => project
                .read(&path)
                .ok()
                .map(|text| Hash::of(text.as_bytes())),
        }
    };
    for path in read.documents.keys() {
        let name = path.as_str();
        let key = ActionCache::key(&task, TASK_VERSION, name);
        let stored = if let Some(bytes) = cache.lookup(&key, &current) {
            summary.cached += 1;
            bytes
        } else {
            summary.ran += 1;
            match produce(project, index.as_ref(), &mut layers, name, mode, limits) {
                Ok((inputs, bytes)) => {
                    cache.record(key, &inputs, &bytes)?;
                    bytes
                }
                Err(message) => {
                    summary.fail(name, &message);
                    continue;
                }
            }
        };
        match open_envelope(&stored) {
            Ok(_) => {
                if mode == Mode::Build {
                    summary.outputs.insert(name.to_owned(), Hash::of(&stored));
                }
            }
            Err(message) => {
                for part in message.split(MESSAGE_SEPARATOR) {
                    summary.fail(name, part);
                }
            }
        }
    }
    cache.save()?;
    save_file_table(&file_table, &stat_path, &mut summary);
    match check_project(project, &ImporterSet::standard()) {
        Ok(problems) => {
            for (path, error) in &problems {
                summary.fail(path.as_str(), &described(error));
            }
        }
        Err(error) => summary.fail("(project)", &described(&error)),
    }
    summary.failures.sort();
    if mode == Mode::Build && summary.ok() {
        write_manifest(state, &summary.outputs)?;
    }
    Ok(summary)
}

/// Empty for the strict engine limits (the names of the default caches), otherwise `-` and the
/// start of the hash of `limits`.
fn limits_tag(limits: &Limits) -> String {
    if *limits == Limits::default() {
        return String::new();
    }
    let hash = Hash::of(format!("{limits:?}").as_bytes()).to_string();
    format!("-{}", hash.get(..16).unwrap_or(&hash))
}

/// Saves the file table. A folder with no documents gets no state folder (a test or a stray run
/// in a source folder); a failure to write is a note, not an error.
fn save_file_table(table: &StatTable, path: &Path, summary: &mut Summary) {
    if table.is_empty() && !path.exists() {
        return;
    }
    if let Err(error) = table.save(path) {
        summary
            .notes
            .push(format!("the file table was not saved: {error}"));
    }
}

/// Writes the list of built documents and their output objects (the format of
/// [`build_manifest_text`], which the cook step of an export reads back).
fn write_manifest(state: &Path, outputs: &BTreeMap<String, Hash>) -> Result<()> {
    let text = build_manifest_text(outputs);
    let folder = state.join("build");
    let path = folder.join("manifest.txt");
    let io = |error: std::io::Error| {
        atlas_core::err!(
            atlas_history::errors::IO,
            path = path.display(),
            reason = error
        )
    };
    std::fs::create_dir_all(&folder).map_err(io)?;
    atlas_core::fs::write_atomically(&path, text.as_bytes()).map_err(io)
}
