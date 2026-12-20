//! Reusable simulation scenarios that the determinism tools and the examples run: the arena of
//! agents travelling between random goals, built, recorded and checked here so that a tool
//! (`atlas test --determinism`) and an example (`examples/headless-sim`) share one definition.

pub mod arena;

#[cfg(test)]
mod tests;
