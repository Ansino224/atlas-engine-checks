//! The grid of places: the centre of a body lies on a multiple of 2^-22 m, and what a step moves
//! it beyond that is carried to the next one.
//!
//! In `f64` every point of the grid up to 2^31 m from the origin (2.1 million km) is an exact
//! number, so the difference of two places is exact as well: a scene moved by whole steps of the
//! grid runs with the same bits. Farther out, and in `f32` beyond a few metres, places are
//! coarser than the grid. There the equality is lost, not the motion: what a place cannot show
//! is still carried.

use atlas_math::{Real, Vec3};

/// The steps of the grid in a metre.
const PER_METRE: Real = 4_194_304.0; // fixed: 2^22; a finer grid would end before 1 million km

/// From here on every number is a multiple of the step already.
const COARSE: Real = 1.0 / (PER_METRE * Real::EPSILON); // fixed: follows from the two

fn snap(x: Real) -> Real {
    if x.abs() < COARSE {
        (x * PER_METRE).round() / PER_METRE
    } else {
        x
    }
}

/// The point of the grid nearest to a place.
pub(super) fn nearest(place: Vec3) -> Vec3 {
    Vec3::from_array(place.to_array().map(snap))
}

/// Moves a place on the grid, with what it has carried (`rest`) and what it will.
pub(super) fn advance(place: &mut Vec3, rest: &mut Vec3, moved: Vec3) {
    let whole = moved + *rest;
    let step = nearest(whole);
    let before = *place;
    *place += step;
    // The second part is zero as long as a place shows every step of the grid.
    *rest = (whole - step) + (step - (*place - before));
}
