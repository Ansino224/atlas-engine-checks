//! Sample programs, group level: domain LEVEL (the splines of `atlas-spline`; the brush codes of
//! `atlas-level` join when that crate lands). The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_spline::{Knot, Spline, SplineSettings};

pub(super) fn level_0006() -> AtlasError {
    let knots = vec![Knot::auto(atlas_math::Vec3::ZERO)];
    Spline::new(knots, false, SplineSettings::default())
        .err()
        .unwrap_or_else(unexpected)
}
