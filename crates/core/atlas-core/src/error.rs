//! Common engine error.

use std::fmt;

use crate::{errors, Diagnostic, ErrorCode, ErrorInfo};

/// Common engine error.
#[derive(Debug)]
#[non_exhaustive]
pub enum AtlasError {
    /// An argument is invalid.
    InvalidArgument(String),
    /// The requested item was not found.
    NotFound(String),
    /// Two modules share the same name.
    DuplicateModule(&'static str),
    /// A module depends on another one that is not registered.
    MissingDependency {
        /// Module that declares the dependency.
        module: &'static str,
        /// Missing module.
        missing: &'static str,
    },
    /// There is a dependency cycle between modules.
    DependencyCycle(&'static str),
    /// I/O failure.
    Io(std::io::Error),
    /// Unexpected internal failure.
    Internal(String),
    /// Error with a stable code and a full diagnostic (see [`crate::err`]).
    Coded(Box<Diagnostic>),
}

impl fmt::Display for AtlasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(detail) => write!(f, "invalid argument: {detail}"),
            Self::NotFound(detail) => write!(f, "not found: {detail}"),
            Self::DuplicateModule(module) => write!(f, "duplicate module: {module}"),
            Self::MissingDependency { module, missing } => write!(
                f,
                "module `{module}` depends on `{missing}`, which is not registered"
            ),
            Self::DependencyCycle(module) => {
                write!(f, "dependency cycle involving module `{module}`")
            }
            Self::Io(error) => write!(f, "I/O error: {error}"),
            Self::Internal(detail) => write!(f, "internal error: {detail}"),
            Self::Coded(diagnostic) => write!(f, "{diagnostic}"),
        }
    }
}

impl std::error::Error for AtlasError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<std::io::Error> for AtlasError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Result type defaulting to the engine error.
pub type Result<T, E = AtlasError> = std::result::Result<T, E>;

impl AtlasError {
    /// Wraps a diagnostic as an error.
    #[must_use]
    pub fn coded(diagnostic: Diagnostic) -> Self {
        Self::Coded(Box::new(diagnostic))
    }

    fn legacy_info(&self) -> &'static ErrorInfo {
        match self {
            Self::InvalidArgument(_) => &errors::INVALID_ARGUMENT,
            Self::NotFound(_) => &errors::NOT_FOUND,
            Self::DuplicateModule(_) => &errors::DUPLICATE_MODULE,
            Self::MissingDependency { .. } => &errors::MISSING_DEPENDENCY,
            Self::DependencyCycle(_) => &errors::DEPENDENCY_CYCLE,
            Self::Io(_) => &errors::IO,
            Self::Internal(_) | Self::Coded(_) => &errors::INTERNAL,
        }
    }

    /// Returns the stable code of the error.
    #[must_use]
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::Coded(d) => d.code,
            other => other.legacy_info().code,
        }
    }

    /// Returns the equivalent structured diagnostic.
    #[must_use]
    pub fn to_diagnostic(&self) -> Diagnostic {
        let info = self.legacy_info();
        match self {
            Self::Coded(d) => (**d).clone(),
            Self::InvalidArgument(detail) | Self::NotFound(detail) | Self::Internal(detail) => {
                Diagnostic::new(info, &[("detail", detail.clone())])
            }
            Self::DuplicateModule(module) | Self::DependencyCycle(module) => {
                Diagnostic::new(info, &[("module", (*module).to_owned())])
            }
            Self::MissingDependency { module, missing } => Diagnostic::new(
                info,
                &[
                    ("module", (*module).to_owned()),
                    ("missing", (*missing).to_owned()),
                ],
            ),
            Self::Io(error) => Diagnostic::new(info, &[("detail", error.to_string())]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AtlasError;

    #[test]
    fn display_includes_context() {
        let e = AtlasError::MissingDependency {
            module: "render",
            missing: "window",
        };
        let text = e.to_string();
        assert!(text.contains("render") && text.contains("window"));
    }

    #[test]
    fn io_errors_keep_their_source() {
        use std::error::Error;
        let error = AtlasError::from(std::io::Error::new(std::io::ErrorKind::NotFound, "x"));
        assert!(error.source().is_some());
        assert!(AtlasError::NotFound("y".into()).source().is_none());
    }

    #[test]
    fn io_errors_convert() {
        let io = std::io::Error::new(std::io::ErrorKind::NotFound, "x");
        assert!(matches!(AtlasError::from(io), AtlasError::Io(_)));
    }
}
