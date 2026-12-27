//! Sessions: how two machines that do not trust the network, or each other, open a connection and
//! end it. The kinds of datagram, all but the last two in the open:
//!
//! ```text
//! 2 question   nonce 8, zeros to 1 200 bytes
//! 3 cookie     nonce 8, cookie 16
//! 4 question   nonce 8, cookie 16, first message of the handshake 32, zeros to 1 200 bytes
//! 5 answer     nonce 8, second message of the handshake 100 (it holds the connection number)
//! 1 datagram   connection 4, number 8, then sealed: what `packet.rs` writes after them
//! 6 goodbye    the same, without parts
//! ```

use std::collections::VecDeque;
use std::time::Duration;

use atlas_core::{bail, ensure, err, AtlasError, Result};

use crate::connection::Arrived;
use crate::errors;
use crate::packet::DATA;
use crate::seal::Seal;
use crate::transport::{Address, Transport, MAX_DATAGRAM};
use crate::{Connection, Event};

mod client;
mod server;

pub use client::Client;
pub use server::Server;

// fixed: the format on the wire
const ASK: u8 = 2;
// fixed: the format on the wire
const ANSWER: u8 = 3;
// fixed: the format on the wire
const OPEN: u8 = 4;
// fixed: the format on the wire
const REPLY: u8 = 5;
// fixed: the format on the wire
const CLOSE: u8 = 6;

/// What travels open before what is sealed: kind, connection and number.
// fixed: the format on the wire
const OUTER: usize = 13;

/// A side that sent nothing for this long gives a sign of life.
// fixed: four fit in the two seconds after which the design says a connection is being lost
const SIGN_OF_LIFE: Duration = Duration::from_millis(500);

/// Without a word for this long a session ends, and a client that nobody answers gives up.
// fixed: section 8 of the design
const PATIENCE: Duration = Duration::from_secs(10);

/// So many messages that make no sense, within [`WRONG_WITHIN`], end a session.
// fixed: section 10 of the design
const WRONG: usize = 20;
// fixed: section 10 of the design
const WRONG_WITHIN: Duration = Duration::from_secs(10);

/// How often a goodbye is sent, since each may be lost. Without any, time ends the session.
// fixed: one in a million is lost whole on a network that loses one percent
const GOODBYES: usize = 3;

/// Why a session ended, or did not open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The other side said goodbye.
    Closed,
    /// Nothing arrived for ten seconds.
    Silent,
    /// Ten seconds of questions without an answer: no server there, a closed port, or a full one.
    NobodyAnswered,
    /// The server has another key than the one that was asked for.
    OtherKey,
    /// The other side sent 20 messages that make no sense in ten seconds.
    WrongMessages,
    /// The other side did not acknowledge 64 KB of reliable messages.
    WindowFull,
}

impl End {
    /// The error that says so.
    #[must_use]
    pub fn error(self) -> AtlasError {
        let reason = match self {
            Self::Closed => "the other side ended it",
            Self::Silent => "nothing arrived for 10 seconds",
            Self::NobodyAnswered => "nobody answered for 10 seconds",
            Self::OtherKey => return err!(errors::OTHER_KEY),
            Self::WrongMessages => {
                return err!(
                    errors::WRONG_MESSAGES,
                    count = WRONG,
                    seconds = WRONG_WITHIN.as_secs()
                )
            }
            Self::WindowFull => return crate::reliable::window_full(),
        };
        err!(errors::SESSION_ENDED, reason = reason)
    }
}

/// What a [`Server`] or a [`Client`] tells its owner about a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    /// It is open: both sides hold the same keys.
    Opened,
    /// Something its connection tells.
    Channel(Event),
    /// It ended. Told once, and nothing more comes from it.
    Ended(End),
}

/// Sends, and counts what the system refuses. A datagram that cannot leave is a lost one, as on
/// the way: the address may come from a stranger, and one that cannot be reached must not stop the
/// others.
fn post(transport: &mut dyn Transport, now: Duration, to: Address, bytes: &[u8], unsent: &mut u64) {
    if transport.send(now, to, bytes).is_err() {
        *unsent += 1;
    }
}

/// A connection inside a seal. Its owner is the [`Server`] or the [`Client`] that opened it.
pub struct Session {
    to: Address,
    seal: Box<dyn Seal>,
    connection: Connection,
    /// What arrived, whether or not the connection could read it: so a repeat of a datagram that
    /// makes no sense is not blamed on the other side.
    window: Arrived,
    /// The number of the last datagram that was sealed.
    sealed: u64,
    heard: Duration,
    sent: Option<Duration>,
    wrong: VecDeque<Duration>,
    ended: Option<End>,
    unsent: u64,
    /// The datagram being written or read, open.
    plain: Vec<u8>,
}

impl Session {
    fn new(id: u32, to: Address, seal: Box<dyn Seal>, bytes: u32, now: Duration) -> Self {
        Self {
            to,
            seal,
            connection: Connection::new(id, bytes),
            window: Arrived::new(),
            sealed: 0,
            heard: now,
            sent: None,
            wrong: VecDeque::new(),
            ended: None,
            unsent: 0,
            plain: Vec::new(),
        }
    }

    /// Its channels: what to send goes in here, and [`Session::send`] makes the datagrams.
    pub fn connection(&mut self) -> &mut Connection {
        &mut self.connection
    }

    /// The datagrams the system refused to send. They count as lost.
    #[must_use]
    pub fn unsent(&self) -> u64 {
        self.unsent
    }

    /// Sends the next datagram, as [`Connection::write`] writes it, and answers its number; `None`
    /// when there is nothing to say or no budget to say it with. Call it until then.
    ///
    /// # Errors
    /// `ATL-NET-0006` when the state is longer than the room; the error of [`End::error`] after the
    /// end.
    pub fn send(
        &mut self,
        now: Duration,
        transport: &mut dyn Transport,
        state: &[u8],
    ) -> Result<Option<u64>> {
        if let Some(end) = self.ended {
            return Err(end.error());
        }
        let number = self.connection.write(now, state, &mut self.plain)?;
        if number.is_some() {
            self.post(now, transport, DATA)?;
        }
        Ok(number)
    }

    /// Counts a message that came well sealed and makes no sense to who reads it.
    ///
    /// # Errors
    /// `ATL-NET-0007` when it was the 20th in ten seconds: the session ends.
    pub fn blame(&mut self, now: Duration) -> Result<()> {
        self.wrong
            .retain(|then| now.saturating_sub(*then) < WRONG_WITHIN);
        self.wrong.push_back(now);
        if self.wrong.len() >= WRONG {
            self.wrong.clear();
            self.end(End::WrongMessages);
            return Err(End::WrongMessages.error());
        }
        Ok(())
    }

    /// The first reason stays.
    fn end(&mut self, end: End) {
        self.ended.get_or_insert(end);
    }

    /// Seals the datagram in `plain`, with this kind, and sends it.
    fn post(&mut self, now: Duration, transport: &mut dyn Transport, kind: u8) -> Result<()> {
        let Some((head, inside)) = self.plain.split_first_chunk_mut::<OUTER>() else {
            bail!(errors::DATAGRAM_DAMAGED, reason = "it has no head");
        };
        head[0] = kind;
        let number = number(head);
        // A number used twice would give both datagrams away.
        ensure!(
            number > self.sealed,
            errors::DATAGRAM_DAMAGED,
            reason = "its number was used before"
        );
        self.sealed = number;
        let mut bytes = Vec::with_capacity(MAX_DATAGRAM);
        bytes.extend(*head);
        self.seal.seal(number, head, inside, &mut bytes)?;
        self.sent = Some(now);
        post(transport, now, self.to, &bytes, &mut self.unsent);
        Ok(())
    }

    /// Takes a datagram that names this session: `false` when it is not of it or came before. Such
    /// a one changes nothing and is not blamed on the other side, since anybody can send it.
    fn accept(
        &mut self,
        now: Duration,
        from: Address,
        bytes: &[u8],
        events: &mut Vec<Event>,
    ) -> bool {
        let Some((head, sealed)) = bytes.split_first_chunk::<OUTER>() else {
            return false;
        };
        let number = number(head);
        if self.ended.is_some() || !self.window.is_new(number) {
            return false;
        }
        self.plain.clear();
        self.plain.extend(head);
        if self
            .seal
            .open(number, head, sealed, &mut self.plain)
            .is_err()
        {
            return false;
        }
        self.window.add(number);
        if number == self.window.newest {
            self.to = from;
        }
        self.heard = now;
        if head[0] == CLOSE {
            self.end(End::Closed);
        } else if self.connection.receive(now, &self.plain, events).is_err() {
            // The twentieth ends it, and the owner is told with the end.
            let _ = self.blame(now);
        }
        true
    }

    /// Moves the time on: losses, a sign of life, and the end when there is a reason.
    fn update(&mut self, now: Duration, transport: &mut dyn Transport, events: &mut Vec<Event>) {
        self.connection.update(now, events);
        if self.connection.has_ended() {
            self.end(End::WindowFull);
        }
        if now.saturating_sub(self.heard) >= PATIENCE {
            self.end(End::Silent);
        }
        match self.ended {
            Some(End::Closed) => {}
            Some(_) => self.goodbye(now, transport),
            None => {
                let quiet = |sent| now.saturating_sub(sent) >= SIGN_OF_LIFE;
                if self.sent.is_none_or(quiet) {
                    self.connection.write_empty(&mut self.plain);
                    self.post_or_end(now, transport, DATA);
                }
            }
        }
    }

    fn goodbye(&mut self, now: Duration, transport: &mut dyn Transport) {
        for _ in 0..GOODBYES {
            self.connection.write_empty(&mut self.plain);
            self.post_or_end(now, transport, CLOSE);
        }
    }

    /// Only a connection that was replaced by its owner cannot be sealed any more.
    fn post_or_end(&mut self, now: Duration, transport: &mut dyn Transport, kind: u8) {
        if self.post(now, transport, kind).is_err() {
            self.end(End::Closed);
        }
    }
}

/// The number in a head.
fn number(head: &[u8; OUTER]) -> u64 {
    let [_, _, _, _, _, number @ ..] = *head;
    u64::from_le_bytes(number)
}

/// The first bytes of a datagram, and the ones after them.
fn cut<const N: usize>(bytes: &[u8]) -> Option<([u8; N], &[u8])> {
    let (first, rest) = bytes.split_first_chunk::<N>()?;
    Some((*first, rest))
}

/// A question: as long as a datagram may be, so no answer is longer, and so a network that does
/// not carry such ones is found here and not in the game.
fn question(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(MAX_DATAGRAM);
    bytes.push(kind);
    for part in parts {
        bytes.extend(*part);
    }
    bytes.resize(MAX_DATAGRAM, 0);
    bytes
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
