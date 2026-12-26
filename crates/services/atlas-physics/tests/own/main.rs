//! Tests of our own backend (ADR 0015, 4c-1), with Rapier as the oracle.

#![cfg(feature = "own")]
#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

mod body;
mod common;
mod corner;
mod far;
mod hash;
#[cfg(any(feature = "rapier", feature = "rapier-f32"))]
mod load;
mod loads;
#[cfg(any(feature = "rapier", feature = "rapier-f32"))]
mod oracle;
mod parts;
#[cfg(any(feature = "rapier", feature = "rapier-f32"))]
mod pile;
mod pile_scene;
#[cfg(any(feature = "rapier", feature = "rapier-f32"))]
mod precise;
mod queries;
mod rest;
mod select;
mod sleep;
mod smooth;
mod stages;
mod surface;
mod unsupported;
mod worlds;
