//! Conformance tests of the `PhysicsBackend` trait on the Rapier backend.

#![cfg(any(feature = "rapier", feature = "rapier-f32"))]
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a test may unwrap")]

mod awake;
mod body;
mod bytes;
mod colliders;
mod common;
mod controller;
mod depenetrate;
mod dynamics;
mod joints;
mod loads;
mod materials;
mod parallel;
mod pitfalls;
mod push;
mod queries;
mod samples;
mod state;
mod surfaces;
mod surfaces_character;
mod teleport;
