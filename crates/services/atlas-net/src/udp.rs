//! The socket of the operating system, with the one thread that waits on it.

use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread::{Builder, JoinHandle};
use std::time::Duration;

use atlas_core::{ensure, err, AtlasError, Result};

use crate::errors;
use crate::link::WAITING;
use crate::transport::{Address, Transport, MAX_DATAGRAM};

/// How long the thread waits before it looks whether it has to end.
// fixed: closing takes at most this, and ten looks a second cost nothing
const LOOK: Duration = Duration::from_millis(100);

/// How long the thread rests after a failure that is of nobody, so one that stays does not fill a
/// processor.
// fixed: under one tick
const REST: Duration = Duration::from_millis(10);

/// The longest datagram UDP has: with less, Windows answers an error for a longer one.
// fixed: the 16 bits of its length
const LONGEST: usize = 65_535;

type Datagram = (Address, Vec<u8>);

/// A socket of the operating system. One thread waits on it and queues what comes, at most 4 096
/// datagrams; when the queue is full the newest is dropped. Dropping the value ends the thread and
/// closes the socket.
pub struct UdpTransport {
    socket: Arc<UdpSocket>,
    address: Address,
    coming: Receiver<Datagram>,
    ends: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

fn refused(what: &str, error: ErrorKind) -> AtlasError {
    // The kind only: the text of the system could hold an address.
    err!(errors::SYSTEM_REFUSED, what = what, error = error)
}

impl UdpTransport {
    /// Opens a socket at an address of this machine; port 0 lets the system choose one.
    ///
    /// # Errors
    /// `ATL-NET-0010` when the system refuses, for example because the port is in use.
    pub fn bind(at: SocketAddr) -> Result<Self> {
        let open = || -> std::io::Result<(UdpSocket, SocketAddr)> {
            let socket = UdpSocket::bind(at)?;
            socket.set_read_timeout(Some(LOOK))?;
            let address = socket.local_addr()?;
            Ok((socket, address))
        };
        let (socket, address) = open().map_err(|error| refused("the socket", error.kind()))?;
        let socket = Arc::new(socket);
        let ends = Arc::new(AtomicBool::new(false));
        let (queue, coming) = sync_channel(WAITING);
        let (its_socket, its_ends) = (Arc::clone(&socket), Arc::clone(&ends));
        let thread = Builder::new()
            .name("atlas-net".to_owned())
            .spawn(move || wait(&its_socket, &its_ends, &queue))
            .map_err(|error| refused("a thread", error.kind()))?;
        Ok(Self {
            socket,
            address: Address::new(address),
            coming,
            ends,
            thread: Some(thread),
        })
    }

    /// Where it listens, with the port the system chose.
    #[must_use]
    pub fn address(&self) -> Address {
        self.address
    }
}

/// The thread: queues what comes until it is told to end.
fn wait(socket: &UdpSocket, ends: &AtomicBool, queue: &SyncSender<Datagram>) {
    let mut buffer = vec![0; LONGEST];
    while !ends.load(Ordering::Relaxed) {
        match socket.recv_from(&mut buffer) {
            Ok((length, from)) if length <= MAX_DATAGRAM => {
                let datagram = (Address::new(from), buffer[..length].to_vec());
                if let Err(TrySendError::Disconnected(_)) = queue.try_send(datagram) {
                    return;
                }
            }
            Ok(_) => {}
            Err(error) => match error.kind() {
                // Nothing came; or (Windows) an earlier send found nobody, which says nothing about
                // this socket.
                ErrorKind::WouldBlock
                | ErrorKind::TimedOut
                | ErrorKind::Interrupted
                | ErrorKind::ConnectionReset => {}
                _ => std::thread::sleep(REST),
            },
        }
    }
}

impl Transport for UdpTransport {
    /// Sends one datagram.
    ///
    /// # Errors
    /// `ATL-NET-0006` when it is too long, `ATL-NET-0010` when the system refuses it.
    fn send(&mut self, _: Duration, to: Address, bytes: &[u8]) -> Result<()> {
        ensure!(
            bytes.len() <= MAX_DATAGRAM,
            errors::MESSAGE_TOO_LONG,
            what = "datagram",
            bytes = bytes.len(),
            limit = MAX_DATAGRAM
        );
        self.socket
            .send_to(bytes, to.socket_address())
            .map_err(|error| refused("a datagram", error.kind()))?;
        Ok(())
    }

    fn take(&mut self, _: Duration, into: &mut [u8; MAX_DATAGRAM]) -> Option<(Address, usize)> {
        let (from, bytes) = self.coming.try_recv().ok()?;
        into.get_mut(..bytes.len())?.copy_from_slice(&bytes);
        Some((from, bytes.len()))
    }
}

impl Drop for UdpTransport {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // It ends by itself; a panic of it was already told and leaves nothing to undo.
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
#[path = "udp_tests.rs"]
mod tests;
