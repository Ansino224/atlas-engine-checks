//! Sample programs, group i: domain UIR (game interface documents, bindings and screens) and the
//! live reload of a screen (`ATL-ASSET-0010`). The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use std::sync::Arc;

use atlas_ui_runtime::{parse_document, UiModel, UiSources};

/// A HUD with a label bound to the resource `Score` and an element of kind `kind`.
fn hud(name: &str, kind: &str) -> String {
    format!(
        "//! atlas ui 1\n{{ name: \"{name}\", reference: [320, 180], elements: [\n  \
         {{ kind: \"label\", key: \"score\", bind: {{ resource: \"Score\", field: \"points\" }} }},\n  \
         {{ kind: \"{kind}\", key: \"pause\" }},\n] }}\n"
    )
}

pub(super) fn uir_0001() -> AtlasError {
    // `slider` is not an element kind of the interface document.
    parse_document("ui/hud.atl", &hud("hud", "slider"))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn uir_0002() -> AtlasError {
    // The label binds to the resource `Score`, which no one registered for the interface.
    let load = || -> Result<UiModel> {
        let document = parse_document("ui/hud.atl", &hud("hud", "button"))?;
        let sources = UiSources::new(Arc::new(TypeRegistry::new()));
        UiModel::load(
            vec![("ui/hud.atl".to_owned(), document)],
            &sources,
            &World::new(),
        )
    };
    load().err().unwrap_or_else(unexpected)
}

pub(super) fn uir_0003() -> AtlasError {
    // Two documents are both called `hud`.
    let load = || -> Result<UiModel> {
        let a = parse_document("ui/a.atl", &hud("hud", "button"))?;
        let b = parse_document("ui/b.atl", &hud("hud", "button"))?;
        let sources = UiSources::new(Arc::new(TypeRegistry::new()));
        UiModel::load(
            vec![("ui/a.atl".to_owned(), a), ("ui/b.atl".to_owned(), b)],
            &sources,
            &World::new(),
        )
    };
    load().err().unwrap_or_else(unexpected)
}

pub(super) fn asset_0010() -> AtlasError {
    // The HUD saved with an element kind the interface does not have: a running game keeps the
    // HUD it had and says why.
    let text = hud("hud", "slider");
    let error = parse_document("ui/hud.atl", &text)
        .err()
        .unwrap_or_else(unexpected);
    atlas_assets::kept_old("ui/hud.atl", Some(&text), &error)
}
