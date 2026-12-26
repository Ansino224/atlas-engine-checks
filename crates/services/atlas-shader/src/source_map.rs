//! The source map of a composed shader: for every line of the composed text, the file and the
//! line of the module it came from.

/// Where one line of a composed shader came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// The file of the module, as the library was given it.
    pub file: String,
    /// The line in that file, 1-based.
    pub line: u32,
}

/// One entry per line of the composed text, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceMap {
    files: Vec<String>,
    /// For each composed line: the index in `files` and the 1-based line there.
    lines: Vec<(u32, u32)>,
}

impl SourceMap {
    /// Adds the next composed line, which came from `line` of `file`.
    pub(crate) fn push(&mut self, file: &str, line: u32) {
        let index = self
            .files
            .iter()
            .position(|f| f == file)
            .unwrap_or_else(|| {
                self.files.push(file.to_owned());
                self.files.len() - 1
            });
        self.lines
            .push((u32::try_from(index).unwrap_or(u32::MAX), line));
    }

    /// The origin of the composed line `line` (1-based), or `None` past the end.
    #[must_use]
    pub fn origin(&self, line: u32) -> Option<Origin> {
        let (file, at) = *self
            .lines
            .get(usize::try_from(line).ok()?.checked_sub(1)?)?;
        Some(Origin {
            file: self.files.get(usize::try_from(file).ok()?)?.clone(),
            line: at,
        })
    }

    /// The number of composed lines.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether the composed text has no line.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}
