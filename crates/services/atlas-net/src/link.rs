//! A network in memory with a seed: what it loses, repeats, delays and damages is the same in
//! every run.

use std::collections::BTreeMap;
use std::net::{Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use atlas_core::{ensure, fuzz, Result};
use atlas_math::{Pcg32, Seed};

use crate::errors;
use crate::transport::{Address, Transport, MAX_DATAGRAM};

/// The datagrams that wait for one end; when they are this many the newest is dropped.
// fixed: the queue of the real socket (section 3.4 of the design), so tests meet the same limit
pub(crate) const WAITING: usize = 4096;

/// How long a datagram out of order is held back, at most.
// fixed: a few sends of 30 a second, so later datagrams pass it even without delay or jitter
const HELD_BACK: Duration = Duration::from_millis(100);

/// What the network does to a datagram. The chances are in percent; 100 and more is always.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Conditions {
    /// How long every datagram travels.
    pub delay: Duration,
    /// What each one takes besides, from nothing to this.
    pub jitter: Duration,
    /// The chance to be lost.
    pub loss: u8,
    /// The chance to arrive twice.
    pub repeat: u8,
    /// The chance to be held back by up to 100 ms, so later ones pass it.
    pub disorder: u8,
    /// The chance to arrive with some bytes changed, added or missing.
    pub damage: u8,
}

struct Waiting {
    from: Address,
    bytes: Vec<u8>,
}

struct Net {
    conditions: Conditions,
    random: Pcg32,
    /// What travels to each end, by when it arrives and then by when it was sent.
    ends: BTreeMap<Address, BTreeMap<(Duration, u64), Waiting>>,
    sent: u64,
}

impl Net {
    /// Whether something with this chance happens.
    fn happens(&mut self, percent: u8) -> bool {
        self.random.next_u32() % 100 < u32::from(percent)
    }

    /// A time from nothing to `most`, in whole numbers so every machine draws the same.
    fn up_to(&mut self, most: Duration) -> Duration {
        let most = u64::try_from(most.as_nanos()).unwrap_or(u64::MAX);
        let part = u128::from(most) * u128::from(self.random.next_u32());
        Duration::from_nanos((part >> 32) as u64)
    }

    fn deliver(&mut self, now: Duration, from: Address, to: Address, bytes: &[u8]) {
        let conditions = self.conditions;
        let jitter = self.up_to(conditions.jitter);
        let held = self.up_to(HELD_BACK);
        let mut at = now.saturating_add(conditions.delay).saturating_add(jitter);
        if self.happens(conditions.disorder) {
            at = at.saturating_add(held);
        }
        let damaged = self.happens(conditions.damage);
        let damage = self.random.next_u64();
        self.sent += 1;
        let order = (at, self.sent);
        let Some(end) = self.ends.get_mut(&to) else {
            return;
        };
        if end.len() >= WAITING {
            return;
        }
        let mut bytes = if damaged {
            fuzz::mutate(bytes, damage)
        } else {
            bytes.to_vec()
        };
        bytes.truncate(MAX_DATAGRAM);
        end.insert(order, Waiting { from, bytes });
    }
}

/// A network in memory. Its ends are [`Transport`]s that live in one process; the time is the
/// one the calls give.
///
/// Datagrams are drawn in the order they are sent, so a run is the same again when its ends send
/// in the same order.
pub struct Link {
    net: Arc<Mutex<Net>>,
}

/// A lock that a failed test left behind still holds a good network: no call here stops halfway.
fn lock(net: &Mutex<Net>) -> MutexGuard<'_, Net> {
    net.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    /// A network with nobody on it.
    #[must_use]
    pub fn new(seed: u64, conditions: Conditions) -> Self {
        Self {
            net: Arc::new(Mutex::new(Net {
                conditions,
                random: Seed::new(seed).rng(),
                ends: BTreeMap::new(),
                sent: 0,
            })),
        }
    }

    /// Changes what happens to the datagrams sent from now on.
    pub fn set_conditions(&self, conditions: Conditions) {
        lock(&self.net).conditions = conditions;
    }

    /// Adds an end with an address of its own.
    #[must_use]
    pub fn end(&self) -> LinkEnd {
        let mut net = lock(&self.net);
        let place = Ipv6Addr::from(net.ends.len() as u128 + 1);
        let address = Address::new(SocketAddr::from((place, 1)));
        net.ends.insert(address, BTreeMap::new());
        LinkEnd {
            address,
            net: Arc::clone(&self.net),
        }
    }
}

/// One end of a [`Link`].
pub struct LinkEnd {
    address: Address,
    net: Arc<Mutex<Net>>,
}

impl LinkEnd {
    /// The address the others send to.
    #[must_use]
    pub fn address(&self) -> Address {
        self.address
    }
}

impl Transport for LinkEnd {
    fn send(&mut self, now: Duration, to: Address, bytes: &[u8]) -> Result<()> {
        ensure!(
            bytes.len() <= MAX_DATAGRAM,
            errors::MESSAGE_TOO_LONG,
            what = "datagram",
            bytes = bytes.len(),
            limit = MAX_DATAGRAM
        );
        let mut net = lock(&self.net);
        let conditions = net.conditions;
        let lost = net.happens(conditions.loss);
        let twice = net.happens(conditions.repeat);
        if !lost {
            net.deliver(now, self.address, to, bytes);
            if twice {
                net.deliver(now, self.address, to, bytes);
            }
        }
        Ok(())
    }

    fn take(&mut self, now: Duration, into: &mut [u8; MAX_DATAGRAM]) -> Option<(Address, usize)> {
        let mut net = lock(&self.net);
        let waiting = net.ends.get_mut(&self.address)?.first_entry()?;
        if waiting.key().0 > now {
            return None;
        }
        let Waiting { from, bytes } = waiting.remove();
        into.get_mut(..bytes.len())?.copy_from_slice(&bytes);
        Some((from, bytes.len()))
    }
}
