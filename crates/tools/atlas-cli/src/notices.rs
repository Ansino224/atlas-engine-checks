//! The licence notices an export writes beside the game when its preset asks for them
//! (`notices: true`, `--notices`; off by default, owner decision 2026-12-02; build-system design,
//! section 6.1 item 1).
//!
//! `runner-notices.txt` is generated from the prebuilt runner's dependency list: the engine's
//! own licence, every external crate the runner links on Windows x64 (`cargo metadata`, normal
//! dependencies, no build scripts or procedural macros) with its version, licence and the
//! licence texts found in the crate, and what cargo does not list: Lua (C sources that the build
//! dependency `lua-src` compiles), Noto Sans (the default font of `atlas-text`) and the Rust
//! standard library. The Studio's own fonts are not in a game. The test
//! `runner_notices_are_current` regenerates the text and fails when the file is stale;
//! `ATLAS_UPDATE_NOTICES=1` writes it, with `docs/THIRD-PARTY-LICENCES.md`, the document of every
//! third-party package of the workspace (the same generator, `notices_tests.rs`).

/// The notices of the prebuilt runner, as an export writes them.
pub const RUNNER_NOTICES: &str = include_str!("runner-notices.txt"); // fixed: generated, see the module documentation
