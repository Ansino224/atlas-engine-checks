//! What an importer may reach besides its bytes: other files of the project, read through a
//! confined, recorded door. No clock, no random numbers, no environment, no write.

use atlas_assets::{Project, ProjectPath};
use atlas_core::{err, Result};

use crate::errors::MISSING_DEPENDENCY;

/// The files an importer may read while it imports.
pub trait ImportContext {
    /// Reads a file named relative to the folder of the file being imported (`tex/rock.png`,
    /// no `..`, no scheme: the importer has already refused those).
    ///
    /// # Errors
    /// `ATL-IMPORT-0014` if the file is not there, or the error of reading it.
    fn read(&mut self, relative: &str) -> Result<Vec<u8>>;
}

/// A context with no files: every read is a missing dependency. What `Importer::import` uses.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoFiles;

impl ImportContext for NoFiles {
    fn read(&mut self, relative: &str) -> Result<Vec<u8>> {
        Err(err!(MISSING_DEPENDENCY, file = relative))
    }
}

/// Reads files of a project next to the source being imported, with the project's confinement
/// and size limit, and records every one it read.
pub struct ProjectContext<'a> {
    project: &'a Project,
    folder: String,
    reads: Vec<ProjectPath>,
}

impl<'a> ProjectContext<'a> {
    /// A context for the source file `source` of `project`.
    #[must_use]
    pub fn new(project: &'a Project, source: &ProjectPath) -> Self {
        let folder = source
            .as_str()
            .rsplit_once('/')
            .map_or(String::new(), |(folder, _)| format!("{folder}/"));
        Self {
            project,
            folder,
            reads: Vec::new(),
        }
    }

    /// The project files read so far, in the order they were read.
    #[must_use]
    pub fn reads(&self) -> &[ProjectPath] {
        &self.reads
    }
}

impl ImportContext for ProjectContext<'_> {
    fn read(&mut self, relative: &str) -> Result<Vec<u8>> {
        let path = ProjectPath::new(&format!("{}{relative}", self.folder))?;
        if !self.project.exists(&path) {
            return Err(err!(MISSING_DEPENDENCY, file = relative));
        }
        let bytes = self.project.read_bytes(&path)?;
        self.reads.push(path);
        Ok(bytes)
    }
}
