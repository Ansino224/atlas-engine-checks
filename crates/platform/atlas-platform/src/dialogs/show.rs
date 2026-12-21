//! How the file manager is started: its program and one argument, never a shell's line.

use std::path::{Path, PathBuf};

use atlas_core::{err, Result};

use crate::errors::SHOW_FAILED;

/// The start of the Windows file manager. `explorer.exe` reads its command line itself (a comma
/// ends a path, quotes keep it whole), so the argument is already quoted as it reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShowCommand {
    /// The full path of `explorer.exe`: nothing is searched for.
    pub program: PathBuf,
    /// The rest of the command line, passed on as it is.
    pub argument: String,
}

impl ShowCommand {
    /// The file manager with `path` selected; a drive (`C:\`) has nothing to be selected in, so
    /// its content is shown.
    ///
    /// # Errors
    /// `ATL-PLATFORM-0007` for an empty path, or one with a quote or a control character: no
    /// Windows path has them, and a quote would end the argument.
    pub fn explorer(path: &str) -> Result<Self> {
        let refuse = |reason: &str| err!(SHOW_FAILED, path = path.escape_debug(), reason = reason);
        if path.chars().any(|c| c == '"' || c.is_control()) {
            return Err(refuse("the path has a quote or a control character"));
        }
        let text = path.replace('/', "\\");
        // The file manager does not read the long form of a path.
        let text = match text.strip_prefix(r"\\?\UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
        };
        let trimmed = text.trim_end_matches('\\');
        let argument = match trimmed.len() {
            0 => return Err(refuse("the path is empty")),
            2 if trimmed.ends_with(':') => format!(r"{trimmed}\"),
            _ => format!("/select,\"{trimmed}\""),
        };
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        Ok(Self {
            program: Path::new(&root).join("explorer.exe"),
            argument,
        })
    }
}
