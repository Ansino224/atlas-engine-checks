//! One connection between two machines: the numbers of its datagrams, what arrived and what was
//! lost, its budget, and its four channels.

use std::collections::VecDeque;
use std::time::Duration;

use atlas_core::{bail, ensure, Result};

use crate::budget::Budget;
use crate::errors;
use crate::packet::{Acknowledged, Input, Packet, Part, HEAD, PLAIN_HEAD, ROOM, SEAL};
use crate::reliable::{window_full, Incoming, Outgoing};
use crate::transport::MAX_DATAGRAM;

/// The most bytes of a loose message.
// fixed: section 4.2 of the design gives an entity the same; it fits beside a few inputs
pub const LOOSE_LIMIT: usize = 1000;

/// The most bytes of the input of one tick.
// fixed: all the ticks of `INPUT_TICKS` fit in one datagram with it
pub const INPUT_LIMIT: usize = 32;

/// How far back input is sent again, in ticks.
// fixed: section 3.2 of the design
pub const INPUT_TICKS: u64 = 32;

/// The loose messages that wait for a datagram; over it the oldest go.
// fixed: a few datagrams; a loose message that waits longer has lost its use
const LOOSE_WAITING_BYTES: usize = 16 * 1024;
// fixed: the same limit for small ones
const LOOSE_WAITING: usize = 256;

/// The numbers a side remembers to refuse a datagram that comes twice.
// fixed: section 3.2 of the design
pub(crate) const WINDOW: usize = 256;

/// A datagram is lost when this many later ones have arrived.
// fixed: section 3.2 of the design
const LATER: u32 = 3;

/// The datagrams whose arrival is still followed; with more on the way none is sent.
// fixed: a second of the smallest datagrams at the default budget, in 48 KB
pub(crate) const FOLLOWED: usize = 1024;

/// The round trip before the first one is measured.
// fixed: longer than most; a guess too short would send everything twice at the start
const FIRST_ROUND_TRIP: Duration = Duration::from_millis(200);

/// A datagram is never lost by time sooner than this.
// fixed: three sends of 30 a second, since the other side answers with its next datagram
const LEAST_PATIENCE: Duration = Duration::from_millis(100);

/// What the network adds to each datagram, counted in the budget.
// fixed: 20 bytes of IPv4 and 8 of UDP
const OUTSIDE: usize = 28;

/// What a connection tells its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The datagram with this number arrived. Told once.
    Acknowledged(u64),
    /// The datagram with this number counts as lost. Told once, and never after `Acknowledged`;
    /// if it arrives after all, nothing more is said.
    Lost(u64),
    /// State, with the number of the datagram that brought it.
    ///
    /// State that comes late is handed over too, because its arrival was acknowledged: the reader
    /// keeps, for each entity, the newest number it applied, and skips what is older.
    State {
        /// The number of the datagram.
        number: u64,
        /// What [`Connection::write`] was given.
        bytes: Vec<u8>,
    },
    /// The input of a tick. Each comes once and in the order of the ticks; one may be missing.
    Input {
        /// The tick.
        tick: u64,
        /// What [`Connection::send_input`] was given.
        bytes: Vec<u8>,
    },
    /// A reliable message.
    Reliable(Vec<u8>),
    /// A loose message.
    Loose(Vec<u8>),
}

/// The numbers that arrived: each in the place of its number modulo the window.
pub(crate) struct Arrived {
    pub newest: u64,
    numbers: [u64; WINDOW],
}

impl Arrived {
    /// None yet.
    pub(crate) fn new() -> Self {
        Self {
            newest: 0,
            numbers: [0; WINDOW],
        }
    }

    fn holds(&self, number: u64) -> bool {
        number > 0 && self.numbers[(number % WINDOW as u64) as usize] == number
    }

    /// Whether a datagram with this number is neither a repeat nor too old to tell.
    pub(crate) fn is_new(&self, number: u64) -> bool {
        self.newest.saturating_sub(number) < WINDOW as u64 && !self.holds(number)
    }

    pub(crate) fn add(&mut self, number: u64) {
        self.newest = self.newest.max(number);
        self.numbers[(number % WINDOW as u64) as usize] = number;
    }

    fn acknowledged(&self) -> Acknowledged {
        let mask = (0..32).fold(0, |mask, bit| {
            let number = self.newest.saturating_sub(bit + 1);
            mask | u32::from(self.holds(number)) << bit
        });
        Acknowledged {
            newest: self.newest,
            mask,
        }
    }
}

/// A datagram that was sent and not yet acknowledged.
#[derive(Clone, Copy)]
struct Followed {
    number: u64,
    sent: Duration,
    /// How many later ones have arrived.
    later: u32,
    lost: bool,
    /// The newest tick of input it carried.
    input: Option<u64>,
}

/// One connection. It opens no socket, reads no clock and starts no thread: its owner gives it
/// the time and the datagrams that came, and sends what it writes.
///
/// In a tick: [`Connection::receive`] for each datagram that came, [`Connection::update`], then
/// [`Connection::write`] until it answers `None`.
///
/// What it keeps has limits, whatever the other side does: 64 KB in at most 1 024 pieces of
/// reliable messages for each direction, 16 KB of a message that is arriving, 16 KB of loose
/// messages, 32 inputs and 1 024 numbers.
pub struct Connection {
    /// The number both sides know it by.
    id: u32,
    ended: bool,
    budget: Budget,

    last: u64,
    followed: VecDeque<Followed>,
    round_trip: Option<Duration>,
    outgoing: Outgoing,
    inputs: VecDeque<(u64, Vec<u8>)>,
    last_input: Option<u64>,
    /// The inputs have to go in the next datagram.
    input_due: bool,
    loose: VecDeque<Vec<u8>>,
    loose_bytes: usize,

    arrived: Arrived,
    /// The other side waits to hear that something arrived.
    answer_due: bool,
    incoming: Incoming,
    newest_input: Option<u64>,
    /// The newest datagram that brought loose messages.
    newest_loose: u64,
}

fn too_long(what: &str, bytes: usize, limit: usize) -> Result<()> {
    ensure!(
        bytes <= limit,
        errors::MESSAGE_TOO_LONG,
        what = what,
        bytes = bytes,
        limit = limit
    );
    Ok(())
}

impl Connection {
    /// A connection with the number both sides know it by, that sends at most `bytes` a second
    /// (at least 8 000; [`DEFAULT_BYTES`](crate::DEFAULT_BYTES) is the usual).
    #[must_use]
    pub fn new(connection: u32, bytes: u32) -> Self {
        Self {
            id: connection,
            ended: false,
            budget: Budget::new(bytes),
            last: 0,
            followed: VecDeque::new(),
            round_trip: None,
            outgoing: Outgoing::default(),
            inputs: VecDeque::new(),
            last_input: None,
            input_due: false,
            loose: VecDeque::new(),
            loose_bytes: 0,
            arrived: Arrived::new(),
            answer_due: false,
            incoming: Incoming::default(),
            newest_input: None,
            newest_loose: 0,
        }
    }

    /// Whether the connection ended because too many reliable messages waited. Then every call
    /// that sends or receives answers `ATL-NET-0008`, and nothing is kept.
    #[must_use]
    pub fn has_ended(&self) -> bool {
        self.ended
    }

    /// How long a datagram and its answer take, smoothed; `None` before the first answer.
    #[must_use]
    pub fn round_trip(&self) -> Option<Duration> {
        self.round_trip
    }

    /// The bytes a second it may send now: less after losses, and back again without them.
    #[must_use]
    pub fn bytes_per_second(&self) -> u32 {
        self.budget.rate()
    }

    fn alive(&self) -> Result<()> {
        if self.ended {
            return Err(window_full());
        }
        Ok(())
    }

    /// Whether [`Connection::send_reliable`] takes a message of this length now.
    #[must_use]
    pub fn fits_reliable(&self, length: usize) -> bool {
        !self.ended && self.outgoing.fits(length)
    }

    /// Sends a message that arrives once and in the order of the others.
    ///
    /// # Errors
    /// `ATL-NET-0006` for more than [`RELIABLE_LIMIT`](crate::RELIABLE_LIMIT) bytes.
    /// `ATL-NET-0008` when more than 64 KB wait: the connection ends, because a message that must
    /// arrive could not.
    pub fn send_reliable(&mut self, message: &[u8]) -> Result<()> {
        self.alive()?;
        let long = message.len() > crate::RELIABLE_LIMIT;
        let result = self.outgoing.push(message);
        if result.is_err() && !long {
            self.end();
        }
        result
    }

    /// Lets go of everything it keeps, except the number of the last datagram: the numbers of a
    /// connection are the nonces of its seal, and the goodbye after the end needs a new one.
    fn end(&mut self) {
        *self = Self {
            ended: true,
            last: self.last,
            ..Self::new(self.id, 0)
        };
    }

    /// Sends a message that may be lost, and that is dropped when a newer one came first.
    ///
    /// # Errors
    /// `ATL-NET-0006` for more than [`LOOSE_LIMIT`] bytes, `ATL-NET-0008` after the end.
    pub fn send_loose(&mut self, message: &[u8]) -> Result<()> {
        self.alive()?;
        too_long("loose message", message.len(), LOOSE_LIMIT)?;
        self.loose.push_back(message.to_vec());
        self.loose_bytes += message.len();
        while self.loose.len() > LOOSE_WAITING || self.loose_bytes > LOOSE_WAITING_BYTES {
            self.drop_loose();
        }
        Ok(())
    }

    fn drop_loose(&mut self) {
        if let Some(message) = self.loose.pop_front() {
            self.loose_bytes -= message.len();
        }
    }

    /// Sends the input of a tick, again and again until it arrives or is [`INPUT_TICKS`] old.
    ///
    /// # Errors
    /// `ATL-NET-0006` for more than [`INPUT_LIMIT`] bytes, `ATL-NET-0009` when the tick is not
    /// after the last one, `ATL-NET-0008` after the end.
    pub fn send_input(&mut self, tick: u64, input: &[u8]) -> Result<()> {
        self.alive()?;
        too_long("input", input.len(), INPUT_LIMIT)?;
        if let Some(last) = self.last_input.filter(|last| *last >= tick) {
            bail!(errors::INPUT_ORDER, tick = tick, last = last);
        }
        self.last_input = Some(tick);
        self.inputs.push_back((tick, input.to_vec()));
        self.inputs.retain(|(old, _)| tick - old < INPUT_TICKS);
        self.input_due = true;
        Ok(())
    }

    /// The input the next datagram carries.
    fn input_part(&self) -> Option<Part<'_>> {
        (self.input_due && !self.inputs.is_empty()).then(|| {
            Part::Input(
                self.inputs
                    .iter()
                    .map(|(tick, bytes)| Input { tick: *tick, bytes })
                    .collect(),
            )
        })
    }

    /// The most bytes of state the next [`Connection::write`] takes; 0 when none may leave now.
    pub fn room(&mut self, now: Duration) -> usize {
        self.budget.advance(now);
        let full = self.followed.len() >= FOLLOWED && !self.followed[0].lost;
        if self.ended || full || !self.budget.open() {
            return 0;
        }
        let input = self.input_part().map_or(0, |part| part.size());
        ROOM - input - PLAIN_HEAD
    }

    /// Writes the next datagram into `into` and answers its number, or `None` when there is
    /// nothing to say or no budget to say it with.
    ///
    /// It carries first the inputs, then `state` (empty for none), then what waits in the
    /// reliable and the loose channel, as much as fits. With `None` the state was not sent: ask
    /// [`Connection::room`] before making it. State that takes every datagram of a tick leaves
    /// the reliable channel waiting, so its owner keeps some budget for it.
    ///
    /// # Errors
    /// `ATL-NET-0006` when the state is longer than the room, `ATL-NET-0008` after the end.
    pub fn write(
        &mut self,
        now: Duration,
        state: &[u8],
        into: &mut Vec<u8>,
    ) -> Result<Option<u64>> {
        self.alive()?;
        into.clear();
        let room = self.room(now);
        if room == 0 {
            return Ok(None);
        }
        too_long("state", state.len(), room)?;

        let number = self.last + 1;
        let limit = MAX_DATAGRAM - SEAL;
        Packet::write_head(into, self.id, number, self.arrived.acknowledged());
        let mut input = None;
        if let Some(part) = self.input_part() {
            part.write(into);
            input = self.last_input;
        }
        if !state.is_empty() {
            Part::State(state).write(into);
        }
        self.outgoing.write(number, limit, into);
        while let Some(message) = self.loose.front() {
            let part = Part::Loose(message);
            if into.len() + part.size() > limit {
                break;
            }
            part.write(into);
            self.drop_loose();
        }

        let only_answers = into.len() == HEAD;
        if only_answers && !self.answer_due {
            into.clear();
            return Ok(None);
        }
        self.last = number;
        self.input_due = false;
        self.answer_due = false;
        self.budget.spend(into.len() + SEAL + OUTSIDE);
        if !only_answers {
            // The other side answers a datagram with parts only, so only those are followed.
            if self.followed.len() >= FOLLOWED {
                self.followed.pop_front();
            }
            self.followed.push_back(Followed {
                number,
                sent: now,
                later: 0,
                lost: false,
                input,
            });
        }
        Ok(Some(number))
    }

    /// Writes a datagram that only says what arrived, whatever the budget is and also after the
    /// end, and answers its number. It is not followed.
    #[cfg(all(feature = "seal", not(target_arch = "wasm32")))]
    pub(crate) fn write_empty(&mut self, into: &mut Vec<u8>) -> u64 {
        into.clear();
        self.last += 1;
        Packet::write_head(into, self.id, self.last, self.arrived.acknowledged());
        self.answer_due = false;
        self.budget.spend(into.len() + SEAL + OUTSIDE);
        self.last
    }

    /// Takes a datagram that came and adds what it says to `events`. A repeat, and one older than
    /// the last 256, say nothing.
    ///
    /// # Errors
    /// `ATL-NET-0001` when it is damaged, not of this connection, or says what cannot be; then
    /// nothing of it was taken. `ATL-NET-0008` after the end.
    pub fn receive(&mut self, now: Duration, bytes: &[u8], events: &mut Vec<Event>) -> Result<()> {
        self.alive()?;
        let packet = Packet::read(bytes)?;
        ensure!(
            packet.connection == self.id,
            errors::DATAGRAM_DAMAGED,
            reason = "it is of another connection"
        );
        ensure!(
            packet.acknowledged.newest <= self.last,
            errors::DATAGRAM_DAMAGED,
            reason = "it acknowledges a datagram that was never sent"
        );
        if !self.arrived.is_new(packet.number) {
            return Ok(());
        }
        self.incoming
            .accept(packet.parts.iter().filter_map(|part| match part {
                Part::Reliable(piece) => Some(*piece),
                _ => None,
            }))?;

        self.arrived.add(packet.number);
        self.answer_due |= !packet.parts.is_empty();
        self.acknowledge(now, packet.acknowledged, events);
        let loose_is_new = packet.number > self.newest_loose;
        for part in packet.parts {
            match part {
                Part::State(bytes) => events.push(Event::State {
                    number: packet.number,
                    bytes: bytes.to_vec(),
                }),
                Part::Input(inputs) => {
                    for input in inputs {
                        if self.newest_input.is_none_or(|newest| input.tick > newest) {
                            self.newest_input = Some(input.tick);
                            events.push(Event::Input {
                                tick: input.tick,
                                bytes: input.bytes.to_vec(),
                            });
                        }
                    }
                }
                Part::Loose(bytes) if loose_is_new => {
                    self.newest_loose = packet.number;
                    events.push(Event::Loose(bytes.to_vec()));
                }
                Part::Loose(_) | Part::Reliable(_) => {}
            }
        }
        self.incoming.deliver(events);
        Ok(())
    }

    /// Follows what the other side says arrived.
    fn acknowledge(&mut self, now: Duration, told: Acknowledged, events: &mut Vec<Event>) {
        let mut arrived = Vec::new();
        self.followed.retain(|sent| {
            let holds = told.holds(sent.number);
            if holds {
                arrived.push(*sent);
            }
            !holds
        });
        let Some(newest) = arrived.last() else {
            return;
        };
        let sample = now.saturating_sub(newest.sent);
        self.round_trip = Some(self.round_trip.map_or(sample, |smooth| {
            smooth.saturating_mul(7).saturating_add(sample) / 8
        }));
        for sent in &arrived {
            if let Some(tick) = sent.input {
                self.inputs.retain(|(waiting, _)| *waiting > tick);
            }
            if !sent.lost {
                self.budget.arrived();
                self.outgoing.acknowledged(sent.number);
                events.push(Event::Acknowledged(sent.number));
            }
        }
        for sent in &mut self.followed {
            sent.later += arrived.iter().filter(|a| a.number > sent.number).count() as u32;
        }
        self.lose(events, |sent| sent.later >= LATER);
    }

    /// Moves the time on: tells the datagrams that are lost because no answer came for one and a
    /// half round trips. Call it once a tick, after [`Connection::receive`].
    pub fn update(&mut self, now: Duration, events: &mut Vec<Event>) {
        self.budget.advance(now);
        let round_trip = self.round_trip.unwrap_or(FIRST_ROUND_TRIP);
        let patience = round_trip
            .saturating_add(round_trip / 2)
            .max(LEAST_PATIENCE);
        self.lose(events, |sent| now.saturating_sub(sent.sent) > patience);
    }

    fn lose(&mut self, events: &mut Vec<Event>, is_lost: impl Fn(&Followed) -> bool) {
        for sent in &mut self.followed {
            if sent.lost || !is_lost(sent) {
                continue;
            }
            sent.lost = true;
            self.input_due |= sent.input.is_some();
            self.budget.lost();
            self.outgoing.lost(sent.number);
            events.push(Event::Lost(sent.number));
        }
    }

    /// The bytes of messages and the pieces it keeps, in both directions.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> (usize, usize) {
        let (sent, sent_pieces) = self.outgoing.kept();
        let (came, came_pieces) = self.incoming.kept();
        (sent + came + self.loose_bytes, sent_pieces + came_pieces)
    }
}
