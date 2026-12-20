//! Conformance tests of the `PhysicsBackend` trait on the Rapier backend.

#![cfg(any(feature = "rapier", feature = "rapier-f32"))]
#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

mod colliders;
mod common;
mod controller;
mod depenetrate;
mod dynamics;
mod pitfalls;
mod push;
mod queries;
mod state;
mod teleport;
