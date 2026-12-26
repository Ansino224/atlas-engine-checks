//! The integration tests of `atlas-collision` in one test binary (one link instead of one per file;
//! build-speed, 2026-11-29). Each module is a former `tests/<name>.rs` file, unchanged but
//! for the relative paths of what it includes.

mod coherence;
mod profile_step;
mod rotation;
mod solids;

/// `x` as a `Real` in either precision (L-physics-06): exact in f64, the nearest f32 with
/// `precision-f32`.
fn real(x: impl Into<f64>) -> atlas_math::Real {
    let wide: f64 = x.into();
    wide as atlas_math::Real
}
