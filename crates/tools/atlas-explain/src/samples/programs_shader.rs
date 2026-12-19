//! Sample programs, group shader: domain SHADER (the composer and offline validation of
//! `atlas-shader`). The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_shader::{validate_wgsl, Library, Options};

pub(super) fn shader_0001() -> AtlasError {
    let mut library = Library::new();
    library.add("my::lit", "lit.wgsl", "import my::common;\n");
    library
        .compose("my::lit", &Options::new())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn shader_0002() -> AtlasError {
    let text = "@fragment\nfn fs() -> @location(0) vec4<f32> {\n    return tint();\n}\n";
    validate_wgsl("lit.wgsl", text)
        .err()
        .unwrap_or_else(unexpected)
}
