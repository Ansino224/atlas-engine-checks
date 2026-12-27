//! Atlas canonical binary serialization: dynamic values with limits and quantization.

mod codec;
mod delta;
#[cfg(test)]
mod delta_tests;
pub mod errors;
mod quant;
mod schema;
mod snapshot;
#[cfg(test)]
mod snapshot_tests;
#[cfg(test)]
mod tests;

pub use codec::{decode, decode_prefix, decode_with, encode, encode_with, Limits};
pub use delta::{Delta, EntityChange};
pub use quant::{dequantize, quantize};
pub use schema::schema_hash;
pub use snapshot::{EntitySnapshot, Snapshot};
#[cfg(test)]
mod fuzz_tests;
