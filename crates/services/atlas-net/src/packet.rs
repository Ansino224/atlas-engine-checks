//! The bytes of a datagram: how they are written, and how they are read when a hostile
//! machine may have sent them. Numbers are little-endian.
//!
//! ```text
//! kind 1, connection 4, number 8, newest number received 8, mask of the 32 before it 4
//! then parts: channel 1, and
//!   state    length 2, bytes
//!   input    newest tick 8, count 1, then for each: ticks before the newest 1, length 1, bytes
//!   reliable number 8, more of this message follows 1, length 2, bytes
//!   loose    length 2, bytes
//! ```

use atlas_core::{bail, ensure, Result};

use crate::connection::{INPUT_LIMIT, INPUT_TICKS, LOOSE_LIMIT};
use crate::errors;
use crate::reliable::PIECE;
use crate::transport::MAX_DATAGRAM;

/// The kind of a datagram of an open connection; the others are in `session.rs`.
// fixed: the format on the wire
pub(crate) const DATA: u8 = 1;

/// The bytes before the parts.
// fixed: the format on the wire (section 3.2 of the design)
pub(crate) const HEAD: usize = 25;

/// What the seal adds at the end; kept free with or without one, so sizes do not change.
// fixed: the tag of ChaCha20-Poly1305
pub(crate) const SEAL: usize = 16;

/// The bytes a datagram has for its parts.
// fixed: follows from the three above
pub(crate) const ROOM: usize = MAX_DATAGRAM - HEAD - SEAL;

/// The channel and the length before the bytes of a state or a loose part.
// fixed: the format on the wire
pub(crate) const PLAIN_HEAD: usize = 3;

// fixed: the format on the wire
const STATE: u8 = 1;
// fixed: the format on the wire
const INPUT: u8 = 2;
// fixed: the format on the wire
const RELIABLE: u8 = 3;
// fixed: the format on the wire
const LOOSE: u8 = 4;

/// What one tick's input is on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Input<'a> {
    pub tick: u64,
    pub bytes: &'a [u8],
}

/// A piece of the reliable channel: the messages one after another, cut and numbered from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Piece<'a> {
    pub number: u64,
    /// The message goes on in the next piece. Then this one is full.
    pub more: bool,
    pub bytes: &'a [u8],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Part<'a> {
    State(&'a [u8]),
    /// From the oldest tick to the newest, never empty.
    Input(Vec<Input<'a>>),
    Reliable(Piece<'a>),
    Loose(&'a [u8]),
}

impl Part<'_> {
    /// How many bytes [`Part::write`] adds.
    pub(crate) fn size(&self) -> usize {
        match self {
            Self::State(bytes) | Self::Loose(bytes) => PLAIN_HEAD + bytes.len(),
            Self::Input(inputs) => 10 + inputs.iter().map(|i| 2 + i.bytes.len()).sum::<usize>(),
            Self::Reliable(piece) => 12 + piece.bytes.len(),
        }
    }

    /// Adds the part to a datagram. Its caller keeps the limits [`Packet::read`] checks.
    pub(crate) fn write(&self, into: &mut Vec<u8>) {
        match self {
            Self::State(bytes) => plain(into, STATE, bytes),
            Self::Loose(bytes) => plain(into, LOOSE, bytes),
            Self::Input(inputs) => {
                let newest = inputs.last().map_or(0, |input| input.tick);
                into.push(INPUT);
                into.extend(newest.to_le_bytes());
                into.push(inputs.len() as u8);
                for input in inputs {
                    into.push((newest - input.tick) as u8);
                    into.push(input.bytes.len() as u8);
                    into.extend(input.bytes);
                }
            }
            Self::Reliable(piece) => {
                into.push(RELIABLE);
                into.extend(piece.number.to_le_bytes());
                into.push(u8::from(piece.more));
                into.extend((piece.bytes.len() as u16).to_le_bytes());
                into.extend(piece.bytes);
            }
        }
    }
}

fn plain(into: &mut Vec<u8>, channel: u8, bytes: &[u8]) {
    into.push(channel);
    into.extend((bytes.len() as u16).to_le_bytes());
    into.extend(bytes);
}

/// What a datagram says about those of the other side: the newest number that arrived (0 when
/// none has) and, bit by bit, which of the 32 before it did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Acknowledged {
    pub newest: u64,
    pub mask: u32,
}

impl Acknowledged {
    /// Whether the datagram with this number arrived, as far as this one says. Numbers over the
    /// end of the mask are old: nothing is said about them.
    pub(crate) fn holds(self, number: u64) -> bool {
        match self.newest.checked_sub(number) {
            Some(0) => number > 0,
            Some(back) => back <= 32 && self.mask >> (back - 1) & 1 == 1,
            None => false,
        }
    }
}

/// A datagram, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Packet<'a> {
    pub connection: u32,
    /// From 1, one more for each datagram.
    pub number: u64,
    pub acknowledged: Acknowledged,
    pub parts: Vec<Part<'a>>,
}

impl<'a> Packet<'a> {
    /// Writes the bytes before the parts.
    pub(crate) fn write_head(
        into: &mut Vec<u8>,
        connection: u32,
        number: u64,
        acknowledged: Acknowledged,
    ) {
        into.push(DATA);
        into.extend(connection.to_le_bytes());
        into.extend(number.to_le_bytes());
        into.extend(acknowledged.newest.to_le_bytes());
        into.extend(acknowledged.mask.to_le_bytes());
    }

    /// Reads a datagram whole, or refuses it. What it keeps are slices of `bytes`, so it takes
    /// no memory a length of the sender asks for.
    pub(crate) fn read(bytes: &'a [u8]) -> Result<Self> {
        ensure!(
            bytes.len() <= MAX_DATAGRAM - SEAL,
            errors::DATAGRAM_DAMAGED,
            reason = "it is too long"
        );
        let mut reader = Reader(bytes);
        if reader.u8()? != DATA {
            return damaged("its kind is unknown");
        }
        let connection = u32::from_le_bytes(reader.array()?);
        let number = u64::from_le_bytes(reader.array()?);
        let newest = u64::from_le_bytes(reader.array()?);
        let mask = u32::from_le_bytes(reader.array()?);
        if number == 0 {
            return damaged("its number is zero");
        }
        if newest <= 32 && mask >> newest.saturating_sub(1) != 0 {
            return damaged("it acknowledges a number below one");
        }
        let mut parts = Vec::new();
        while !reader.0.is_empty() {
            parts.push(reader.part()?);
        }
        Ok(Self {
            connection,
            number,
            acknowledged: Acknowledged { newest, mask },
            parts,
        })
    }
}

fn damaged<T>(reason: &str) -> Result<T> {
    bail!(errors::DATAGRAM_DAMAGED, reason = reason)
}

/// The bytes that are left.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, count: usize) -> Result<&'a [u8]> {
        let Some((taken, rest)) = self.0.split_at_checked(count) else {
            return damaged("it ends too early");
        };
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut array = [0; N];
        array.copy_from_slice(self.bytes(N)?);
        Ok(array)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    fn sized(&mut self, limit: usize) -> Result<&'a [u8]> {
        let length = usize::from(u16::from_le_bytes(self.array()?));
        if length > limit {
            return damaged("a part is over its limit");
        }
        self.bytes(length)
    }

    fn part(&mut self) -> Result<Part<'a>> {
        match self.u8()? {
            STATE => Ok(Part::State(self.sized(ROOM)?)),
            INPUT => self.input(),
            RELIABLE => {
                let number = u64::from_le_bytes(self.array()?);
                let more = match self.u8()? {
                    0 => false,
                    1 => true,
                    _ => return damaged("a mark is neither 0 nor 1"),
                };
                let bytes = self.sized(PIECE)?;
                if more && bytes.len() != PIECE {
                    return damaged("a piece in the middle of a message is not full");
                }
                Ok(Part::Reliable(Piece {
                    number,
                    more,
                    bytes,
                }))
            }
            LOOSE => Ok(Part::Loose(self.sized(LOOSE_LIMIT)?)),
            _ => damaged("a channel is unknown"),
        }
    }

    fn input(&mut self) -> Result<Part<'a>> {
        let newest = u64::from_le_bytes(self.array()?);
        let count = self.u8()?;
        let mut inputs: Vec<Input<'a>> = Vec::new();
        for _ in 0..count {
            let back = u64::from(self.u8()?);
            let length = usize::from(self.u8()?);
            if back >= INPUT_TICKS || length > INPUT_LIMIT {
                return damaged("an input is over its limit");
            }
            let Some(tick) = newest.checked_sub(back) else {
                return damaged("an input is before the first tick");
            };
            if inputs.last().is_some_and(|last| last.tick >= tick) {
                return damaged("its inputs are out of order");
            }
            let bytes = self.bytes(length)?;
            inputs.push(Input { tick, bytes });
        }
        if inputs.last().is_none_or(|last| last.tick != newest) {
            return damaged("its newest input is missing");
        }
        Ok(Part::Input(inputs))
    }
}
