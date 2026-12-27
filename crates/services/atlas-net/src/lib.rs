//! Atlas networking, the transport (NW-1 and NW-2 of the multiplayer design, own): datagrams that
//! may be lost, repeated, late or out of order, and over them a connection with four channels.
//!
//! - [`Transport`] moves datagrams and nothing else; [`Link`] is a network in memory with loss,
//!   repeats, disorder, delay and damaged bytes from a seed.
//! - [`Connection`] numbers its datagrams, says which ones arrived and which were lost, keeps to
//!   a budget of bytes a second, and carries the channels: state, input, reliable and loose.
//!
//! **No clock and no thread.** Every call takes the time as a [`Duration`](std::time::Duration)
//! since a start the caller chooses, so the same calls and the same seed give the same bytes.
//!
//! **What arrives is data nobody vouches for.** Every length and count is checked before it is used,
//! a datagram is taken whole or not at all, and what a connection keeps has limits
//! (`docs/modules/atlas-net.md`, section 3).
//!
//! **A [`Connection`] alone may not face a real network**: it takes a datagram from anybody. With the
//! feature `seal`, `Server` and `Client` open sessions, in which every datagram is encrypted and
//! one that was changed, repeated or sent by a stranger is refused. With the feature `udp`,
//! `UdpTransport` is the socket of the operating system. Both are off by default, and nothing here
//! opens a socket by itself.

pub mod errors;

mod budget;
mod connection;
mod link;
mod packet;
mod reliable;
#[cfg(all(feature = "seal", not(target_arch = "wasm32")))]
mod seal;
#[cfg(all(feature = "seal", not(target_arch = "wasm32")))]
mod session;
mod transport;
#[cfg(all(feature = "udp", not(target_arch = "wasm32")))]
mod udp;

#[cfg(test)]
mod budget_tests;
#[cfg(test)]
mod connection_tests;
#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod link_tests;
#[cfg(test)]
mod packet_tests;
#[cfg(test)]
mod reliable_tests;

pub use budget::DEFAULT_BYTES;
pub use connection::{Connection, Event, INPUT_LIMIT, INPUT_TICKS, LOOSE_LIMIT};
pub use link::{Conditions, Link, LinkEnd};
pub use reliable::RELIABLE_LIMIT;
#[cfg(all(feature = "seal", not(target_arch = "wasm32")))]
pub use seal::{PublicKey, ServerKey};
#[cfg(all(feature = "seal", not(target_arch = "wasm32")))]
pub use session::{Client, End, Server, Session, SessionEvent};
pub use transport::{Address, Transport, MAX_DATAGRAM};
#[cfg(all(feature = "udp", not(target_arch = "wasm32")))]
pub use udp::UdpTransport;
