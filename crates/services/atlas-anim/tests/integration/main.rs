//! The integration tests of `atlas-anim` in one test binary: one link instead of one
//! per file (ci-speed-3, audit G7). Each module is a former `tests/<name>.rs` file,
//! unchanged but for the relative paths of what it includes.

mod blend;
mod graph;
mod graph_reference;
mod hash;
mod ik;
mod ik_opposite;
mod playback;
mod pose;
mod root;
mod sampling;
mod skin;
