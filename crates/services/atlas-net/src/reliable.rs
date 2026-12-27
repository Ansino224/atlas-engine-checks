//! The reliable channel: every message arrives once and in order. Messages are cut into numbered
//! pieces; a piece goes again when the datagram that carried it was lost.

use std::collections::{BTreeMap, VecDeque};

use atlas_core::{bail, ensure, Result};

use crate::connection::Event;
use crate::errors;
use crate::packet::{Part, Piece};

/// The most bytes of a reliable message.
// fixed: section 3.2 of the design
pub const RELIABLE_LIMIT: usize = 16 * 1024;

/// The most bytes of a piece; two fit in a datagram, or one beside the state of a tick.
// fixed: the format on the wire
pub(crate) const PIECE: usize = 512;

/// The bytes a side keeps at most, from the oldest piece that has not arrived to the newest.
// fixed: section 3.2 of the design
pub(crate) const WAITING_BYTES: usize = 64 * 1024;

/// The same limit in pieces, so many small messages do not take more memory than a few long ones.
// fixed: 64 bytes of bookkeeping for each make 64 KB, as much as the bytes
pub(crate) const WAITING_PIECES: usize = 1024;

struct Sending {
    bytes: Vec<u8>,
    more: bool,
    /// The datagram that carries it now; 0 when it has to go, or go again.
    carrier: u64,
    arrived: bool,
}

/// The side that sends.
#[derive(Default)]
pub(crate) struct Outgoing {
    /// From the oldest that has not arrived.
    pieces: VecDeque<Sending>,
    /// The number of the first of them.
    first: u64,
    bytes: usize,
}

/// How many pieces a message takes; an empty one takes one.
fn pieces_of(length: usize) -> usize {
    length.div_ceil(PIECE).max(1)
}

impl Outgoing {
    /// Whether a message of this length may wait beside the others.
    pub(crate) fn fits(&self, length: usize) -> bool {
        length <= RELIABLE_LIMIT
            && self.bytes + length <= WAITING_BYTES
            && self.pieces.len() + pieces_of(length) <= WAITING_PIECES
    }

    /// Takes a message to send.
    pub(crate) fn push(&mut self, message: &[u8]) -> Result<()> {
        ensure!(
            message.len() <= RELIABLE_LIMIT,
            errors::MESSAGE_TOO_LONG,
            what = "reliable message",
            bytes = message.len(),
            limit = RELIABLE_LIMIT
        );
        if !self.fits(message.len()) {
            return Err(window_full());
        }
        let count = pieces_of(message.len());
        for place in 0..count {
            let start = place * PIECE;
            let end = message.len().min(start + PIECE);
            self.pieces.push_back(Sending {
                bytes: message[start..end].to_vec(),
                more: place + 1 < count,
                carrier: 0,
                arrived: false,
            });
        }
        self.bytes += message.len();
        Ok(())
    }

    /// Writes the pieces that have to go into the datagram `carrier`, as long as they fit under
    /// `limit` bytes.
    pub(crate) fn write(&mut self, carrier: u64, limit: usize, into: &mut Vec<u8>) {
        for (number, piece) in (self.first..).zip(&mut self.pieces) {
            if piece.arrived || piece.carrier != 0 {
                continue;
            }
            let part = Part::Reliable(Piece {
                number,
                more: piece.more,
                bytes: &piece.bytes,
            });
            if into.len() + part.size() > limit {
                return;
            }
            part.write(into);
            piece.carrier = carrier;
        }
    }

    /// The datagram `carrier` arrived.
    pub(crate) fn acknowledged(&mut self, carrier: u64) {
        for piece in &mut self.pieces {
            piece.arrived |= piece.carrier == carrier;
        }
        while self.pieces.front().is_some_and(|piece| piece.arrived) {
            if let Some(piece) = self.pieces.pop_front() {
                self.bytes -= piece.bytes.len();
                self.first += 1;
            }
        }
    }

    /// The datagram `carrier` was lost: what it carried goes again.
    pub(crate) fn lost(&mut self, carrier: u64) {
        for piece in &mut self.pieces {
            if piece.carrier == carrier {
                piece.carrier = 0;
            }
        }
    }
}

pub(crate) fn window_full() -> atlas_core::AtlasError {
    atlas_core::err!(
        errors::WINDOW_FULL,
        limit = WAITING_BYTES,
        pieces = WAITING_PIECES
    )
}

struct Received {
    bytes: Vec<u8>,
    more: bool,
}

/// The side that receives.
#[derive(Default)]
pub(crate) struct Incoming {
    /// The number of the next piece in order.
    next: u64,
    /// The pieces that came before their turn.
    ahead: BTreeMap<u64, Received>,
    /// The bytes in `ahead`.
    bytes: usize,
    /// The start of a message whose end has not come.
    started: Vec<u8>,
}

impl Incoming {
    /// Takes the pieces of one datagram, all of them or none.
    pub(crate) fn accept<'a>(&mut self, pieces: impl Iterator<Item = Piece<'a>>) -> Result<()> {
        let mut added = Vec::new();
        for piece in pieces {
            if piece.number < self.next || self.ahead.contains_key(&piece.number) {
                continue;
            }
            self.bytes += piece.bytes.len();
            self.ahead.insert(
                piece.number,
                Received {
                    bytes: piece.bytes.to_vec(),
                    more: piece.more,
                },
            );
            added.push(piece.number);
        }
        let result = self.check();
        if result.is_err() {
            for number in added {
                if let Some(piece) = self.ahead.remove(&number) {
                    self.bytes -= piece.bytes.len();
                }
            }
        }
        result
    }

    /// Whether what waits is what an honest side can have sent.
    fn check(&self) -> Result<()> {
        if self.bytes > WAITING_BYTES || self.ahead.len() > WAITING_PIECES {
            bail!(
                errors::DATAGRAM_DAMAGED,
                reason = "more reliable messages wait than may"
            );
        }
        let mut length = self.started.len();
        for (number, (at, piece)) in (self.next..).zip(&self.ahead) {
            if *at != number {
                break;
            }
            length += piece.bytes.len();
            if length > RELIABLE_LIMIT {
                bail!(
                    errors::DATAGRAM_DAMAGED,
                    reason = "a reliable message is over its limit"
                );
            }
            if !piece.more {
                length = 0;
            }
        }
        Ok(())
    }

    /// Hands over the messages that are whole and in order.
    pub(crate) fn deliver(&mut self, events: &mut Vec<Event>) {
        while let Some(piece) = self.ahead.remove(&self.next) {
            self.next += 1;
            self.bytes -= piece.bytes.len();
            self.started.extend(piece.bytes);
            if !piece.more {
                events.push(Event::Reliable(std::mem::take(&mut self.started)));
            }
        }
    }

    /// The bytes and the pieces it keeps.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> (usize, usize) {
        (self.bytes + self.started.len(), self.ahead.len())
    }
}

#[cfg(test)]
impl Outgoing {
    /// The bytes and the pieces it keeps.
    pub(crate) fn kept(&self) -> (usize, usize) {
        (self.bytes, self.pieces.len())
    }
}
