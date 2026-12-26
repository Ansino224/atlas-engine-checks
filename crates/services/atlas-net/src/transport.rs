//! What moves datagrams, and nothing else.

use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

use atlas_core::Result;

/// The most bytes a datagram has, everything of ours included.
// fixed: section 3.2 of the design; it fits in one packet of every network in use
pub const MAX_DATAGRAM: usize = 1200;

/// Where a datagram comes from or goes to. Its debug text never holds the address, so no log
/// line, error or report does.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Address(SocketAddr);

impl Address {
    /// The address of a machine and a port.
    #[must_use]
    pub const fn new(address: SocketAddr) -> Self {
        Self(address)
    }

    /// The machine and the port, for the socket that sends there.
    #[must_use]
    pub const fn socket_address(self) -> SocketAddr {
        self.0
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Address(..)")
    }
}

/// Moves datagrams between machines. A datagram may be lost, repeated, late or damaged, and
/// nobody says so.
pub trait Transport {
    /// Sends one datagram.
    ///
    /// # Errors
    /// `ATL-NET-0006` when it has more than [`MAX_DATAGRAM`] bytes; an implementation adds the
    /// failures of its device.
    fn send(&mut self, now: Duration, to: Address, bytes: &[u8]) -> Result<()>;

    /// Copies the next datagram that has arrived into `into` and answers who sent it and how
    /// many bytes it has; `None` when none is waiting. It never blocks.
    fn take(&mut self, now: Duration, into: &mut [u8; MAX_DATAGRAM]) -> Option<(Address, usize)>;
}
