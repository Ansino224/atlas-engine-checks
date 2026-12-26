//! Sample programs, group platform: domain PLATFORM (the system dialogs of `atlas-platform`).
//! The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_platform::{DialogKind, DialogRequest, Dialogs, FakeDialogs, ShowCommand};

pub(super) fn platform_0005() -> AtlasError {
    let request = DialogRequest {
        kind: DialogKind::Folder,
        title: "Project folder".to_owned(),
        start: None,
        filters: Vec::new(),
    };
    // Nobody answers the first dialog.
    let mut dialogs = Dialogs::new(FakeDialogs::new());
    if let Err(error) = dialogs.open(&request, || {}) {
        return error;
    }
    dialogs
        .open(&request, || {})
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn platform_0006() -> AtlasError {
    let request = DialogRequest {
        kind: DialogKind::Folder,
        title: "Project folder".to_owned(),
        start: None,
        filters: Vec::new(),
    };
    let mut dialogs = Dialogs::default();
    dialogs
        .open(&request, || {})
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn platform_0007() -> AtlasError {
    ShowCommand::explorer("C:/work/a\"b")
        .err()
        .unwrap_or_else(unexpected)
}
