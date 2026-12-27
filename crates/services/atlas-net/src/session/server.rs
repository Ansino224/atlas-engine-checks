//! The side that takes in whoever asks, and keeps little about those it does not know.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv6Addr};
use std::time::Duration;

use atlas_core::Result;

use super::{cut, post, Session, SessionEvent, ANSWER, ASK, CLOSE, OPEN, REPLY};
use crate::link::WAITING;
use crate::packet::DATA;
use crate::seal::{answer, Cookies, Random, COOKIE, FIRST, NONCE};
use crate::transport::{Address, Transport, MAX_DATAGRAM};
use crate::ServerKey;

/// The handshakes a server keeps that nobody finished yet, in all and for one machine.
// fixed: section 10 of the design
const HALF_OPEN: usize = 256;
// fixed: section 10 of the design
const HALF_OPEN_EACH: usize = 4;

/// How long the server waits for the first sealed datagram of a client.
// fixed: longer than two round trips of a slow network, and ten signs of life of the client
const HALF_LIFE: Duration = Duration::from_secs(5);

/// A handshake the client has not finished yet.
pub(super) struct Half {
    from: Address,
    nonce: [u8; NONCE],
    first: [u8; FIRST],
    /// The answer, to give again when the question comes again.
    pub(super) reply: Vec<u8>,
    since: Duration,
    session: Session,
}

/// The side that takes in whoever asks. It opens no socket: its owner gives it a [`Transport`].
///
/// In a tick: [`Server::update`], which takes what came, then [`Session::send`] for each session.
///
/// What strangers can make it keep is bounded: nothing before they prove that they receive at
/// their address, then 256 handshakes of 5 seconds, 4 for one machine (or one network of 64 bits
/// of IPv6).
pub struct Server {
    key: ServerKey,
    random: Random,
    pub(super) cookies: Cookies,
    pub(super) most: usize,
    bytes: u32,
    pub(super) half: BTreeMap<u32, Half>,
    open: BTreeMap<u32, Session>,
    pub(super) last: u32,
    refused: u64,
    unsent: u64,
}

impl Server {
    /// A server with this key that keeps at most `most` sessions open, each with `bytes` a second
    /// ([`DEFAULT_BYTES`](crate::DEFAULT_BYTES) is the usual). When it is full it answers nobody
    /// else, so a game that wants to say that it is full gives a few more than it has places.
    ///
    /// # Errors
    /// `ATL-NET-0010` when the system gives no random bytes.
    pub fn new(key: ServerKey, most: usize, bytes: u32) -> Result<Self> {
        Self::with(key, most, bytes, Random::System)
    }

    pub(super) fn with(
        key: ServerKey,
        most: usize,
        bytes: u32,
        mut random: Random,
    ) -> Result<Self> {
        Ok(Self {
            key,
            cookies: Cookies::new(&mut random)?,
            random,
            most,
            bytes,
            half: BTreeMap::new(),
            open: BTreeMap::new(),
            last: 0,
            refused: 0,
            unsent: 0,
        })
    }

    /// The numbers of the sessions that are open, in order.
    pub fn sessions(&self) -> impl Iterator<Item = u32> + '_ {
        self.open.keys().copied()
    }

    /// One of them.
    pub fn session(&mut self, number: u32) -> Option<&mut Session> {
        self.open.get_mut(&number)
    }

    /// The datagrams that were dropped because nobody could vouch for them: changed, repeated, of
    /// no session, or questions over a limit.
    #[must_use]
    pub fn refused(&self) -> u64 {
        self.refused
    }

    /// The answers to strangers the system refused to send.
    #[must_use]
    pub fn unsent(&self) -> u64 {
        self.unsent
    }

    /// Takes what came, answers questions, and moves the time of every session on. What it tells
    /// goes to `events`, with the number of the session. Call it once a tick.
    pub fn update(
        &mut self,
        now: Duration,
        transport: &mut dyn Transport,
        events: &mut Vec<(u32, SessionEvent)>,
    ) {
        let mut buffer = [0; MAX_DATAGRAM];
        for _ in 0..WAITING {
            let Some((from, length)) = transport.take(now, &mut buffer) else {
                break;
            };
            self.take(now, from, &buffer[..length], transport, events);
        }
        self.half
            .retain(|_, half| now.saturating_sub(half.since) < HALF_LIFE);
        let mut told = Vec::new();
        self.open.retain(|id, session| {
            session.update(now, transport, &mut told);
            events.extend(told.drain(..).map(|e| (*id, SessionEvent::Channel(e))));
            if let Some(end) = session.ended {
                events.push((*id, SessionEvent::Ended(end)));
            }
            session.ended.is_none()
        });
    }

    pub(super) fn take(
        &mut self,
        now: Duration,
        from: Address,
        bytes: &[u8],
        transport: &mut dyn Transport,
        events: &mut Vec<(u32, SessionEvent)>,
    ) {
        let whole = bytes.len() == MAX_DATAGRAM;
        let done = match bytes.split_first() {
            Some((&ASK, rest)) if whole => self.give_cookie(now, from, rest, transport),
            Some((&OPEN, rest)) if whole => self.shake(now, from, rest, transport),
            Some((&(DATA | CLOSE), _)) => self.receive(now, from, bytes, events),
            _ => None,
        };
        if done.is_none() {
            self.refused += 1;
        }
    }

    /// The first question. Nothing is kept.
    fn give_cookie(
        &mut self,
        now: Duration,
        from: Address,
        rest: &[u8],
        transport: &mut dyn Transport,
    ) -> Option<()> {
        let (nonce, _) = cut::<NONCE>(rest)?;
        let cookie = self.cookies.make(from, nonce, now.as_secs()).ok()?;
        let mut answer = vec![ANSWER];
        answer.extend(nonce);
        answer.extend(cookie);
        post(transport, now, from, &answer, &mut self.unsent);
        Some(())
    }

    /// The second question. The costly work comes after the cookie and the limits.
    fn shake(
        &mut self,
        now: Duration,
        from: Address,
        rest: &[u8],
        transport: &mut dyn Transport,
    ) -> Option<()> {
        let (nonce, rest) = cut::<NONCE>(rest)?;
        let (cookie, rest) = cut::<COOKIE>(rest)?;
        let (first, _) = cut::<FIRST>(rest)?;
        if !self.cookies.holds(from, nonce, now.as_secs(), cookie) {
            return None;
        }
        let mut same_machine = 0;
        for half in self.half.values() {
            if half.from == from && half.nonce == nonce {
                // The answer was lost, or this is a copy.
                if half.first != first {
                    return None;
                }
                post(transport, now, from, &half.reply, &mut self.unsent);
                return Some(());
            }
            same_machine += usize::from(machine(half.from) == machine(from));
        }
        if self.half.len() >= HALF_OPEN
            || same_machine >= HALF_OPEN_EACH
            || self.open.len() >= self.most
        {
            return None;
        }
        let id = self.next_number();
        let (second, seal) = answer(&self.key, &mut self.random, &first, id.to_le_bytes()).ok()?;
        let mut reply = vec![REPLY];
        reply.extend(nonce);
        reply.extend(second);
        post(transport, now, from, &reply, &mut self.unsent);
        let half = Half {
            from,
            nonce,
            first,
            reply,
            since: now,
            session: Session::new(id, from, seal, self.bytes, now),
        };
        self.half.insert(id, half);
        Some(())
    }

    /// A number no session has.
    pub(super) fn next_number(&mut self) -> u32 {
        loop {
            self.last = self.last.wrapping_add(1);
            if !self.half.contains_key(&self.last) && !self.open.contains_key(&self.last) {
                return self.last;
            }
        }
    }

    /// A datagram of a session. The first good one of a handshake opens it: only who finished the
    /// handshake can seal one.
    fn receive(
        &mut self,
        now: Duration,
        from: Address,
        bytes: &[u8],
        events: &mut Vec<(u32, SessionEvent)>,
    ) -> Option<()> {
        let (_, rest) = cut::<1>(bytes)?;
        let (id, _) = cut::<4>(rest)?;
        let id = u32::from_le_bytes(id);
        let full = self.open.len() >= self.most;
        let half = self.half.get_mut(&id);
        let opens = half.is_some();
        let session = match half {
            Some(_) if full => return None,
            Some(half) => &mut half.session,
            None => self.open.get_mut(&id)?,
        };
        let mut told = Vec::new();
        if !session.accept(now, from, bytes, &mut told) {
            return None;
        }
        if opens {
            let half = self.half.remove(&id)?;
            self.open.insert(id, half.session);
            events.push((id, SessionEvent::Opened));
        }
        events.extend(told.into_iter().map(|e| (id, SessionEvent::Channel(e))));
        Some(())
    }

    /// Ends a session and says so to the other side. Nothing more is told about it.
    pub fn close(&mut self, now: Duration, transport: &mut dyn Transport, number: u32) {
        if let Some(mut session) = self.open.remove(&number) {
            session.goodbye(now, transport);
        }
    }

    /// Ends every session, as a server that stops does.
    pub fn close_all(&mut self, now: Duration, transport: &mut dyn Transport) {
        self.half.clear();
        while let Some((_, mut session)) = self.open.pop_first() {
            session.goodbye(now, transport);
        }
    }

    /// The handshakes that wait and the sessions that are open.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> (usize, usize) {
        (self.half.len(), self.open.len())
    }
}

/// What counts as one machine: its address, or its network of 64 bits, which with IPv6 is what
/// one house gets.
pub(super) fn machine(address: Address) -> IpAddr {
    match address.socket_address().ip() {
        IpAddr::V6(ip) if ip.to_ipv4_mapped().is_none() => {
            let [a, b, c, d, ..] = ip.segments();
            IpAddr::V6(Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
        }
        ip => ip,
    }
}
