//! Migrations: carrying a document from the version it was written in to the current one.
//!
//! A step is a function from the value of version `n` to the value of version `n + 1`, registered
//! for a document type. [`Migrations::migrate`] applies the steps in order until the target
//! version, on a copy, and replaces the document only when every step worked, so a failure never
//! leaves a half-migrated document. The schema hash in the header describes the old shape, so it
//! is dropped when anything was migrated.

use std::collections::BTreeMap;

use atlas_core::{AtlasError, Diagnostic, Result, Span};
use atlas_reflect::Value;

use crate::errors::{DUPLICATE_MIGRATION, MISSING_MIGRATION};
use crate::Document;

/// A step from one version of a document type to the next.
pub type Step = fn(&mut Value) -> Result<()>;

/// The registered steps of every document type.
#[derive(Clone, Debug, Default)]
pub struct Migrations {
    steps: BTreeMap<(String, u32), Step>,
}

impl Migrations {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers the step that turns version `from` of `doc_type` into version `from + 1`.
    ///
    /// # Errors
    /// `ATL-FORMAT-0016` if that step is already registered.
    pub fn add(&mut self, doc_type: &str, from: u32, step: Step) -> Result<&mut Self> {
        if self.steps.contains_key(&(doc_type.to_owned(), from)) {
            return Err(AtlasError::coded(Diagnostic::new(
                &DUPLICATE_MIGRATION,
                &[
                    ("doc_type", doc_type.to_owned()),
                    ("from", from.to_string()),
                ],
            )));
        }
        self.steps.insert((doc_type.to_owned(), from), step);
        Ok(self)
    }

    /// Checks that there is a step for every version from 1 up to `target`, so no document of
    /// an older version is stranded (run it in a test of the crate that owns the type).
    ///
    /// # Errors
    /// `ATL-FORMAT-0015` naming the first version without a step.
    pub fn check_chain(&self, doc_type: &str, target: u32) -> Result<()> {
        for from in 1..target {
            if !self.steps.contains_key(&(doc_type.to_owned(), from)) {
                return Err(missing("(registry)", doc_type, from, target));
            }
        }
        Ok(())
    }

    /// Brings `document` to version `target`.
    ///
    /// # Errors
    /// `ATL-FORMAT-0007` if the document is newer than `target`, `ATL-FORMAT-0015` if a step is
    /// missing, or the error of a step. The document is unchanged on error.
    pub fn migrate(&self, document: &mut Document, file: &str, target: u32) -> Result<()> {
        document.expect_version(file, target)?;
        if document.header.version == target {
            return Ok(());
        }
        let mut value = document.value.clone();
        let mut version = document.header.version;
        while version < target {
            let step = self
                .steps
                .get(&(document.header.doc_type.clone(), version))
                .ok_or_else(|| missing(file, &document.header.doc_type, version, target))?;
            step(&mut value).map_err(|error| match error {
                AtlasError::Coded(diagnostic) => {
                    AtlasError::coded(diagnostic.with_span(Span::new(file, 0, 0)))
                }
                other => other,
            })?;
            version += 1;
        }
        document.value = value;
        document.header.version = version;
        document.header.schema = None;
        Ok(())
    }
}

fn missing(file: &str, doc_type: &str, from: u32, target: u32) -> AtlasError {
    AtlasError::coded(
        Diagnostic::new(
            &MISSING_MIGRATION,
            &[
                ("file", file.to_owned()),
                ("doc_type", doc_type.to_owned()),
                ("from", from.to_string()),
                ("to", target.to_string()),
            ],
        )
        .with_span(Span::new(file, 0, 0)),
    )
}
