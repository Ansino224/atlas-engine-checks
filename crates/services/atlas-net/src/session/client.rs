//! The side that joins.

use std::time::Duration;

use atlas_core::Result;

use super::{
    cut, post, question, End, Session, SessionEvent, ANSWER, ASK, CLOSE, OPEN, PATIENCE, REPLY,
};
use crate::link::WAITING;
use crate::packet::DATA;
use crate::seal::{Asked, Random, COOKIE, NONCE};
use crate::transport::{Address, Transport, MAX_DATAGRAM};
use crate::PublicKey;

/// How often a client asks again.
// fixed: the longest round trip a game is played with
const ASK_AGAIN: Duration = Duration::from_millis(250);

/// How long a client shows a cookie before it asks for a new one.
// fixed: as long as a cookie holds (`COOKIE_SECONDS`)
const COOKIE_LIFE: Duration = Duration::from_secs(2);

/// Where a client is.
enum Stage {
    /// It asks for a cookie.
    Asking {
        nonce: [u8; NONCE],
    },
    /// It shows the cookie.
    Shaking {
        nonce: [u8; NONCE],
        asked: Box<Asked>,
        question: Vec<u8>,
        since: Duration,
    },
    Open(Box<Session>),
    Ended,
}

/// The side that joins. It opens no socket: its owner gives it a [`Transport`].
///
/// In a tick: [`Client::update`], which takes what came, then [`Session::send`] once
/// [`Client::session`] answers one.
pub struct Client {
    server: Address,
    key: Option<PublicKey>,
    met: Option<PublicKey>,
    bytes: u32,
    random: Random,
    stage: Stage,
    began: Option<Duration>,
    asked: Option<Duration>,
    refused: u64,
    unsent: u64,
}

impl Client {
    /// Joins the server at this address, with at most `bytes` a second
    /// ([`DEFAULT_BYTES`](crate::DEFAULT_BYTES) is the usual).
    ///
    /// With a `key`, a server that has another one is refused. Without it nobody on the way can
    /// read or change anything, but somebody in the middle could pretend to be the server.
    ///
    /// # Errors
    /// `ATL-NET-0010` when the system gives no random bytes.
    pub fn new(server: Address, key: Option<PublicKey>, bytes: u32) -> Result<Self> {
        Self::with(server, key, bytes, Random::System)
    }

    pub(super) fn with(
        server: Address,
        key: Option<PublicKey>,
        bytes: u32,
        mut random: Random,
    ) -> Result<Self> {
        let mut nonce = [0; NONCE];
        random.fill(&mut nonce)?;
        Ok(Self {
            server,
            key,
            met: None,
            bytes,
            random,
            stage: Stage::Asking { nonce },
            began: None,
            asked: None,
            refused: 0,
            unsent: 0,
        })
    }

    /// The session, once it is open and until it ends.
    pub fn session(&mut self) -> Option<&mut Session> {
        match &mut self.stage {
            Stage::Open(session) => Some(session),
            _ => None,
        }
    }

    /// The key of the server that answered.
    #[must_use]
    pub fn server_key(&self) -> Option<PublicKey> {
        self.met
    }

    /// The datagrams that were dropped because nobody could vouch for them.
    #[must_use]
    pub fn refused(&self) -> u64 {
        self.refused
    }

    /// The questions the system refused to send.
    #[must_use]
    pub fn unsent(&self) -> u64 {
        self.unsent
    }

    /// Takes what came, asks again when nobody answered, and moves the time of the session on.
    /// Call it once a tick.
    pub fn update(
        &mut self,
        now: Duration,
        transport: &mut dyn Transport,
        events: &mut Vec<SessionEvent>,
    ) {
        let mut buffer = [0; MAX_DATAGRAM];
        for _ in 0..WAITING {
            let Some((from, length)) = transport.take(now, &mut buffer) else {
                break;
            };
            if self.take(now, from, &buffer[..length], events).is_none() {
                self.refused += 1;
            }
        }
        let end = match &mut self.stage {
            Stage::Open(session) => {
                let mut told = Vec::new();
                session.update(now, transport, &mut told);
                events.extend(told.into_iter().map(SessionEvent::Channel));
                session.ended
            }
            Stage::Ended => None,
            Stage::Asking { .. } | Stage::Shaking { .. } => {
                let began = *self.began.get_or_insert(now);
                if now.saturating_sub(began) >= PATIENCE {
                    Some(End::NobodyAnswered)
                } else {
                    self.ask(now, transport);
                    None
                }
            }
        };
        if let Some(end) = end {
            self.end(end, events);
        }
    }

    fn end(&mut self, end: End, events: &mut Vec<SessionEvent>) {
        self.stage = Stage::Ended;
        events.push(SessionEvent::Ended(end));
    }

    /// Asks, or asks again.
    fn ask(&mut self, now: Duration, transport: &mut dyn Transport) {
        if let Stage::Shaking { since, .. } = self.stage {
            if now.saturating_sub(since) >= COOKIE_LIFE {
                let mut nonce = [0; NONCE];
                if self.random.fill(&mut nonce).is_err() {
                    return;
                }
                self.stage = Stage::Asking { nonce };
                self.asked = None;
            }
        }
        if self
            .asked
            .is_some_and(|asked| now.saturating_sub(asked) < ASK_AGAIN)
        {
            return;
        }
        self.asked = Some(now);
        let first;
        let bytes = match &self.stage {
            Stage::Asking { nonce } => {
                first = question(ASK, &[nonce]);
                &first
            }
            Stage::Shaking { question, .. } => question,
            Stage::Open(_) | Stage::Ended => return,
        };
        post(transport, now, self.server, bytes, &mut self.unsent);
    }

    /// Takes a datagram; `None` when it is not for this moment or nobody can vouch for it.
    fn take(
        &mut self,
        now: Duration,
        from: Address,
        bytes: &[u8],
        events: &mut Vec<SessionEvent>,
    ) -> Option<()> {
        let (&kind, rest) = bytes.split_first()?;
        match (&mut self.stage, kind) {
            (Stage::Open(session), DATA | CLOSE) => {
                let mut told = Vec::new();
                let good = session.accept(now, from, bytes, &mut told);
                events.extend(told.into_iter().map(SessionEvent::Channel));
                good.then_some(())
            }
            (Stage::Asking { nonce }, ANSWER) if from == self.server => {
                let nonce = *nonce;
                let (its_nonce, cookie) = cut::<NONCE>(rest)?;
                if its_nonce != nonce || cookie.len() != COOKIE {
                    return None;
                }
                let (asked, first) = Asked::new(&mut self.random).ok()?;
                self.stage = Stage::Shaking {
                    nonce,
                    asked: Box::new(asked),
                    question: question(OPEN, &[&nonce, cookie, &first]),
                    since: now,
                };
                self.asked = None;
                Some(())
            }
            (Stage::Shaking { nonce, asked, .. }, REPLY) if from == self.server => {
                let (its_nonce, second) = cut::<NONCE>(rest)?;
                if its_nonce != *nonce {
                    return None;
                }
                let id = asked.read(second).ok()?;
                let nonce = *nonce;
                let stage = std::mem::replace(&mut self.stage, Stage::Asking { nonce });
                let Stage::Shaking { asked, .. } = stage else {
                    return None;
                };
                let (met, seal) = asked.finish().ok()?;
                self.met = Some(met);
                if self.key.is_some_and(|key| key != met) {
                    self.end(End::OtherKey, events);
                    return Some(());
                }
                let id = u32::from_le_bytes(id);
                let session = Session::new(id, from, seal, self.bytes, now);
                self.stage = Stage::Open(Box::new(session));
                events.push(SessionEvent::Opened);
                Some(())
            }
            _ => None,
        }
    }

    /// Leaves, and says so to the server. Nothing more is told.
    pub fn close(&mut self, now: Duration, transport: &mut dyn Transport) {
        if let Some(session) = self.session() {
            session.goodbye(now, transport);
        }
        self.stage = Stage::Ended;
    }
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
