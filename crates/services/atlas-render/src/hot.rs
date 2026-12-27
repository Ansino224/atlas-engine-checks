//! Shader hot reload: a watcher that notices when a shader file changes.
//!
//! The watcher compares the **content** of the file with what it returned last time, not
//! timestamps, which are coarse and can move without an edit. [`Renderer::poll_shader`](crate::Renderer::poll_shader)
//! applies what it returns and keeps the last good pipeline when the new text does not compile.

use std::path::PathBuf;

use atlas_core::{err, Result};
use atlas_math::fnv1a64;

/// Watches one shader file by polling it.
#[derive(Debug)]
pub struct ShaderWatcher {
    path: PathBuf,
    seen: Option<u64>,
}

impl ShaderWatcher {
    /// Watches `path`; the first [`ShaderWatcher::poll`] returns its content.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            seen: None,
        }
    }

    /// Returns the text of the file if it differs from what the last poll returned (or if there
    /// was no poll yet), and `None` if it is the same.
    ///
    /// # Errors
    /// `ATL-RENDER-0010` if the file cannot be read (it may not exist yet: the next poll
    /// tries again).
    pub fn poll(&mut self) -> Result<Option<String>> {
        let text = std::fs::read_to_string(&self.path).map_err(|e| {
            err!(
                crate::errors::SHADER_FILE,
                path = self.path.display(),
                reason = e
            )
        })?;
        let hash = fnv1a64(text.as_bytes());
        if self.seen == Some(hash) {
            return Ok(None);
        }
        self.seen = Some(hash);
        Ok(Some(text))
    }
}
