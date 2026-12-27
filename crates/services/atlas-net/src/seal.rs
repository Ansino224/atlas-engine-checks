//! Keys, the handshake and the seal. The cryptography is of the crate `snow`, and no other file
//! names it. Nothing here is written to a text: not a key, not a nonce, not a cookie.

use std::fmt;
use std::net::IpAddr;

use atlas_core::{bail, ensure, err, AtlasError, Result};
use snow::params::{CipherChoice, DHChoice, HashChoice, NoiseParams};
use snow::resolvers::{CryptoResolver, DefaultResolver};
use snow::{types, HandshakeState, StatelessTransportState};

use crate::errors;
use crate::packet::SEAL;
use crate::transport::Address;

/// The bytes of a key.
// fixed: Curve25519
pub(crate) const KEY: usize = 32;

/// The random bytes that tell one try to join from another.
// fixed: the format on the wire
pub(crate) const NONCE: usize = 8;

/// The bytes that prove that somebody receives at the address they send from.
// fixed: section 3.3 of the design
pub(crate) const COOKIE: usize = 16;

/// How many seconds after the one it was made in a cookie still holds.
// fixed: section 3.3 of the design
const COOKIE_SECONDS: u64 = 2;

/// The first message of the handshake: the key of this try of the client.
// fixed: the pattern NX
pub(crate) const FIRST: usize = KEY;

/// What the server says inside the handshake: the number of the connection.
// fixed: the format on the wire
const PAYLOAD: usize = 4;

/// The second message: the key of this try of the server, its own key and the payload, both sealed.
// fixed: the pattern NX
pub(crate) const SECOND: usize = KEY + KEY + SEAL + PAYLOAD + SEAL;

// fixed: a name of the Noise specification (section 3.3 of the design)
const PATTERN: &str = "Noise_NX_25519_ChaChaPoly_BLAKE2s";

/// Both sides put it in the handshake, so one of another protocol or format does not fit.
// fixed: the format on the wire; the number goes up with it
const PROTOCOL: &[u8] = b"atlas-net 1";

/// The key a server is known by. A person who joins compares it with the one of the address.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PublicKey([u8; KEY]);

impl PublicKey {
    /// The key with these bytes.
    #[must_use]
    pub const fn new(bytes: [u8; KEY]) -> Self {
        Self(bytes)
    }

    /// Its bytes, to give to those who join.
    #[must_use]
    pub const fn bytes(self) -> [u8; KEY] {
        self.0
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PublicKey(..)")
    }
}

/// The secret key of a server.
pub struct ServerKey([u8; KEY]);

impl ServerKey {
    /// A new one, from the random bytes of the operating system.
    ///
    /// # Errors
    /// `ATL-NET-0010` when the system gives none.
    pub fn new() -> Result<Self> {
        let mut bytes = [0; KEY];
        Random::System.fill(&mut bytes)?;
        Ok(Self(bytes))
    }

    /// The key with these 32 secret bytes, for a server that keeps its key between runs. They
    /// must be random: whoever guesses them can pretend to be the server.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; KEY]) -> Self {
        Self(bytes)
    }

    /// The key those who join may be given.
    ///
    /// # Errors
    /// `ATL-NET-0010` when the cryptography is not there (it always is in a build of ours).
    pub fn public_key(&self) -> Result<PublicKey> {
        let Some(mut pair) = DefaultResolver.resolve_dh(&DHChoice::Curve25519) else {
            return Err(not_there());
        };
        pair.set(&self.0);
        key(pair.pubkey())
    }
}

impl fmt::Debug for ServerKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ServerKey(..)")
    }
}

fn key(bytes: &[u8]) -> Result<PublicKey> {
    let bytes = bytes.try_into().map_err(|_| not_there())?;
    Ok(PublicKey(bytes))
}

fn not_there() -> AtlasError {
    err!(
        errors::SYSTEM_REFUSED,
        what = "the cryptography",
        error = "it is not in this build"
    )
}

fn does_not_fit(error: &snow::Error) -> AtlasError {
    if *error == snow::Error::Rng {
        return err!(
            errors::SYSTEM_REFUSED,
            what = "random bytes",
            error = "it gave none"
        );
    }
    err!(
        errors::DATAGRAM_DAMAGED,
        reason = "it was changed on the way, or is not of this session"
    )
}

/// Where the random bytes come from. Those of the system, always, except in the tests that need
/// the same run again.
pub(crate) enum Random {
    System,
    #[cfg(test)]
    Fixed(atlas_math::Pcg32),
}

impl Random {
    #[cfg(test)]
    pub(crate) fn fixed(seed: u64) -> Self {
        Self::Fixed(atlas_math::Seed::new(seed).rng())
    }

    pub(crate) fn fill(&mut self, into: &mut [u8]) -> Result<()> {
        match self {
            Self::System => DefaultResolver
                .resolve_rng()
                .ok_or_else(not_there)?
                .try_fill_bytes(into)
                .map_err(|error| does_not_fit(&error)),
            #[cfg(test)]
            Self::Fixed(random) => {
                into.fill_with(|| random.next_u32() as u8);
                Ok(())
            }
        }
    }
}

/// Seals what one side sends and opens what the other sealed. The number of a datagram is the
/// nonce, so who seals never uses one twice.
pub(crate) trait Seal: Send {
    /// Adds `plain`, sealed, to `into`: [`SEAL`] bytes more than it has. The seal also covers
    /// `head`, which travels open.
    fn seal(&self, number: u64, head: &[u8], plain: &[u8], into: &mut Vec<u8>) -> Result<()>;

    /// Adds what was sealed to `into`, or refuses it whole and adds nothing.
    fn open(&self, number: u64, head: &[u8], sealed: &[u8], into: &mut Vec<u8>) -> Result<()>;
}

impl Seal for StatelessTransportState {
    fn seal(&self, number: u64, head: &[u8], plain: &[u8], into: &mut Vec<u8>) -> Result<()> {
        let start = into.len();
        into.resize(start + plain.len() + SEAL, 0);
        self.write_message_with_additional_data(number, head, plain, &mut into[start..])
            .map_err(|error| does_not_fit(&error))?;
        Ok(())
    }

    fn open(&self, number: u64, head: &[u8], sealed: &[u8], into: &mut Vec<u8>) -> Result<()> {
        let start = into.len();
        into.resize(start + sealed.len().saturating_sub(SEAL), 0);
        let opened =
            self.read_message_with_additional_data(number, head, sealed, &mut into[start..]);
        if let Err(error) = opened {
            into.truncate(start);
            return Err(does_not_fit(&error));
        }
        Ok(())
    }
}

/// The primitives of `snow`, with the random bytes we drew: it takes them once, for the key of
/// this try.
struct Primitives([u8; KEY]);

struct Drawn(Option<[u8; KEY]>);

impl types::Random for Drawn {
    fn try_fill_bytes(&mut self, into: &mut [u8]) -> Result<(), snow::Error> {
        match self.0.take() {
            Some(bytes) if bytes.len() == into.len() => into.copy_from_slice(&bytes),
            _ => return Err(snow::Error::Rng),
        }
        Ok(())
    }
}

impl CryptoResolver for Primitives {
    fn resolve_rng(&self) -> Option<Box<dyn types::Random>> {
        Some(Box::new(Drawn(Some(self.0))))
    }

    fn resolve_dh(&self, choice: &DHChoice) -> Option<Box<dyn types::Dh>> {
        DefaultResolver.resolve_dh(choice)
    }

    fn resolve_hash(&self, choice: &HashChoice) -> Option<Box<dyn types::Hash>> {
        DefaultResolver.resolve_hash(choice)
    }

    fn resolve_cipher(&self, choice: &CipherChoice) -> Option<Box<dyn types::Cipher>> {
        DefaultResolver.resolve_cipher(choice)
    }
}

/// A handshake of one try: of the server when it has a key, of a client when it has none.
fn handshake(random: &mut Random, server: Option<&ServerKey>) -> Result<HandshakeState> {
    let mut drawn = [0; KEY];
    random.fill(&mut drawn)?;
    let build = || -> Result<HandshakeState, snow::Error> {
        let pattern: NoiseParams = PATTERN.parse()?;
        let builder = snow::Builder::with_resolver(pattern, Box::new(Primitives(drawn)))
            .prologue(PROTOCOL)?;
        match server {
            Some(key) => builder.local_private_key(&key.0)?.build_responder(),
            None => builder.build_initiator(),
        }
    };
    build().map_err(|error| does_not_fit(&error))
}

/// The seal of a handshake that is done.
fn done(handshake: HandshakeState) -> Result<Box<dyn Seal>> {
    let seal = handshake
        .into_stateless_transport_mode()
        .map_err(|error| does_not_fit(&error))?;
    Ok(Box::new(seal))
}

/// The handshake of a client that waits for the answer.
pub(crate) struct Asked(HandshakeState);

impl Asked {
    /// Starts one: its first message.
    pub(crate) fn new(random: &mut Random) -> Result<(Self, [u8; FIRST])> {
        let mut state = handshake(random, None)?;
        let mut first = [0; FIRST];
        state
            .write_message(&[], &mut first)
            .map_err(|error| does_not_fit(&error))?;
        Ok((Self(state), first))
    }

    /// Reads the second message and answers its payload. One that is refused changes nothing.
    pub(crate) fn read(&mut self, second: &[u8]) -> Result<[u8; PAYLOAD]> {
        // Longer than the payload by a seal: `snow` opens in this place.
        let mut payload = [0; PAYLOAD + SEAL];
        ensure!(
            second.len() == SECOND,
            errors::DATAGRAM_DAMAGED,
            reason = "its length is not the one of a handshake"
        );
        self.0
            .read_message(second, &mut payload)
            .map_err(|error| does_not_fit(&error))?;
        let mut number = [0; PAYLOAD];
        number.copy_from_slice(&payload[..PAYLOAD]);
        Ok(number)
    }

    /// The key of the server that answered, and the seal, after [`Asked::read`].
    pub(crate) fn finish(self) -> Result<(PublicKey, Box<dyn Seal>)> {
        let server = key(self.0.get_remote_static().unwrap_or_default())?;
        Ok((server, done(self.0)?))
    }
}

/// The server's part: the second message, with the payload, and the seal.
pub(crate) fn answer(
    key: &ServerKey,
    random: &mut Random,
    first: &[u8],
    payload: [u8; PAYLOAD],
) -> Result<([u8; SECOND], Box<dyn Seal>)> {
    let mut state = handshake(random, Some(key))?;
    let mut second = [0; SECOND];
    let mut talk = || -> Result<usize, snow::Error> {
        state.read_message(first, &mut [0; SEAL])?;
        state.write_message(&payload, &mut second)
    };
    if talk().map_err(|error| does_not_fit(&error))? != SECOND {
        bail!(
            errors::DATAGRAM_DAMAGED,
            reason = "its length is not the one of a handshake"
        );
    }
    Ok((second, done(state)?))
}

/// The cookies of a server: a keyed hash of who asks and when, so nothing is kept about them.
pub(crate) struct Cookies([u8; KEY]);

impl Cookies {
    /// With a secret of its own.
    pub(crate) fn new(random: &mut Random) -> Result<Self> {
        let mut secret = [0; KEY];
        random.fill(&mut secret)?;
        Ok(Self(secret))
    }

    /// The cookie for this address and try, in this second.
    pub(crate) fn make(
        &self,
        from: Address,
        nonce: [u8; NONCE],
        second: u64,
    ) -> Result<[u8; COOKIE]> {
        let address = from.socket_address();
        let machine = match address.ip() {
            IpAddr::V4(ip) => ip.to_ipv6_mapped(),
            IpAddr::V6(ip) => ip,
        };
        // Every part has one length, so two different ones never give the same bytes.
        let mut asked = Vec::with_capacity(34);
        asked.extend(machine.octets());
        asked.extend(address.port().to_le_bytes());
        asked.extend(nonce);
        asked.extend(second.to_le_bytes());
        let mut hash = DefaultResolver
            .resolve_hash(&HashChoice::Blake2s)
            .ok_or_else(not_there)?;
        let mut whole = [0; KEY];
        hash.hmac(&self.0, &asked, &mut whole);
        let mut cookie = [0; COOKIE];
        cookie.copy_from_slice(&whole[..COOKIE]);
        Ok(cookie)
    }

    /// Whether we made this cookie for this address and try at most two seconds before.
    pub(crate) fn holds(
        &self,
        from: Address,
        nonce: [u8; NONCE],
        now: u64,
        cookie: [u8; COOKIE],
    ) -> bool {
        (now.saturating_sub(COOKIE_SECONDS)..=now).any(|second| {
            self.make(from, nonce, second)
                .is_ok_and(|made| same(made, cookie))
        })
    }
}

/// Compares without telling by its time how much was right.
fn same(a: [u8; COOKIE], b: [u8; COOKIE]) -> bool {
    let differ = a.iter().zip(b).fold(0, |differ, (a, b)| differ | (a ^ b));
    std::hint::black_box(differ) == 0
}

#[cfg(test)]
#[path = "seal_tests.rs"]
mod tests;
