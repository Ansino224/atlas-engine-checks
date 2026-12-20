//! The one log filter: a level, a level per category and a list of muted codes decide where
//! every log line goes ([log levels](../../../../docs/design/foundations/log-levels.md),
//! section 4). The filter is an immutable value; whoever owns the log swaps it whole.

use crate::{AtlasError, BootConfig, ErrorCode, Result, Severity};

/// The longest category name, in bytes.
const MAX_CATEGORY_LEN: usize = 32; // fixed: the design's bound on a category name

/// Where a log line goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Below its level, or a muted code below `error`: not formatted, no sink hears it.
    Drop,
    /// Every sink hears it.
    Keep,
    /// An error that is muted or under its category's level: the log file, the tail and the
    /// crash report keep it; the views do not show it.
    KeepHidden,
}

/// Whether `name` is a category name: 1 to 32 bytes of `a-z`, `0-9`, `_` and `.`, with no
/// empty dotted part.
#[must_use]
pub fn is_category_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_CATEGORY_LEN
        && name.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

/// The lowest level kept, a level per category (the longest matching name wins) and the muted
/// codes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogFilter {
    level: Severity,
    /// Sorted by name, one entry per name.
    categories: Vec<(String, Severity)>,
    /// Sorted, no repeats.
    mute: Vec<ErrorCode>,
}

impl Default for LogFilter {
    /// Keeps `info` and above.
    fn default() -> Self {
        Self::new(Severity::Info)
    }
}

impl LogFilter {
    /// A filter keeping `level` and above (`fatal` is taken as `error`).
    #[must_use]
    pub fn new(level: Severity) -> Self {
        Self {
            level: level.filtered(),
            categories: Vec::new(),
            mute: Vec::new(),
        }
    }

    /// The level of a setting or of `--log`: `trace`, `debug`, `info`, `warning` or `error`.
    ///
    /// # Errors
    /// `InvalidArgument` for any other text (`off` and `fatal` included: errors are never
    /// dropped).
    pub fn parse_level(text: &str) -> Result<Severity> {
        let text = text.trim();
        Severity::from_name(text)
            .filter(|level| *level <= Severity::Error)
            .ok_or_else(|| {
                AtlasError::InvalidArgument(format!(
                    "`{text}` is not a log level (trace, debug, info, warning, error)"
                ))
            })
    }

    /// The filter of a run's command line: its `--log` level, nothing from the environment.
    ///
    /// # Errors
    /// `InvalidArgument` if `--log` is not a level ([`LogFilter::parse_level`]).
    pub fn from_boot(config: &BootConfig) -> Result<Self> {
        Ok(Self::new(Self::parse_level(&config.log_filter)?))
    }

    /// The filter with `category` and the names under it kept from `level` (a second rule for
    /// the same name replaces the first).
    ///
    /// # Errors
    /// `InvalidArgument` if `category` is not a category name ([`is_category_name`]).
    pub fn with_category(mut self, category: &str, level: Severity) -> Result<Self> {
        if !is_category_name(category) {
            return Err(AtlasError::InvalidArgument(format!(
                "`{category}` is not a log category (a-z, 0-9, `_`, `.`, at most {MAX_CATEGORY_LEN} bytes)"
            )));
        }
        let level = level.filtered();
        match self
            .categories
            .binary_search_by(|(name, _)| name.as_str().cmp(category))
        {
            Ok(at) => self.categories[at].1 = level,
            Err(at) => self.categories.insert(at, (category.to_owned(), level)),
        }
        Ok(self)
    }

    /// The filter with `code` muted.
    #[must_use]
    pub fn with_mute(mut self, code: ErrorCode) -> Self {
        if let Err(at) = self.mute.binary_search(&code) {
            self.mute.insert(at, code);
        }
        self
    }

    /// The level kept where no category rule matches.
    #[must_use]
    pub fn level(&self) -> Severity {
        self.level
    }

    /// The category rules, sorted by name.
    #[must_use]
    pub fn categories(&self) -> &[(String, Severity)] {
        &self.categories
    }

    /// The muted codes, sorted.
    #[must_use]
    pub fn mute(&self) -> &[ErrorCode] {
        &self.mute
    }

    /// The lowest level any rule keeps: a line below it is dropped without looking further.
    #[must_use]
    pub fn floor(&self) -> Severity {
        self.categories
            .iter()
            .map(|(_, level)| *level)
            .fold(self.level, Severity::min)
    }

    /// The level kept for `category`: the rule of the longest name that is the category or a
    /// dotted prefix of it, else [`LogFilter::level`].
    #[must_use]
    pub fn level_for(&self, category: &str) -> Severity {
        let mut name = category;
        loop {
            if let Ok(at) = self
                .categories
                .binary_search_by(|(rule, _)| rule.as_str().cmp(name))
            {
                return self.categories[at].1;
            }
            match name.rfind('.') {
                Some(dot) => name = &name[..dot],
                None => return self.level,
            }
        }
    }

    /// Where a line of `level` in `category`, naming `code`, goes. Errors are never dropped:
    /// a muted error, or one under its category's level, is [`Route::KeepHidden`].
    #[must_use]
    pub fn route(&self, level: Severity, category: &str, code: Option<ErrorCode>) -> Route {
        let level = level.filtered();
        let muted = code.is_some_and(|code| self.mute.binary_search(&code).is_ok());
        let hidden = muted || level < self.level_for(category);
        match (hidden, level >= Severity::Error) {
            (false, _) => Route::Keep,
            (true, true) => Route::KeepHidden,
            (true, false) => Route::Drop,
        }
    }
}
