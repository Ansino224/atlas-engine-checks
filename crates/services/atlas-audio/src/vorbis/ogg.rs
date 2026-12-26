//! The Ogg container (RFC 3533, the Xiph documentation of the page format): pages of up to 255
//! lacing values, packets made of segments (a lacing value of 255 continues the packet), a
//! CRC-32 per page (polynomial 0x04C11DB7, not reflected, over the page with its checksum field
//! zeroed). The reader follows the first logical stream, skips pages of other streams, and
//! refuses a page whose checksum does not match, a missing page and a packet cut between pages.

use atlas_core::{err, AtlasError, Result};

use crate::errors::BAD_OGG;

/// Bytes of a page header before its lacing values.
const HEADER: usize = 27; // fixed: RFC 3533
/// The header flag of a page that continues the previous page's last packet.
const CONTINUED: u8 = 1; // fixed: RFC 3533
/// The header flag of a stream's first page.
const FIRST: u8 = 2; // fixed: RFC 3533
/// The header flag of a stream's last page.
const LAST: u8 = 4; // fixed: RFC 3533
/// The largest packet the reader assembles.
const MAX_PACKET: usize = 1 << 24; // fixed: bounds memory; a Vorbis packet is far smaller

/// The CRC-32 table of the Ogg polynomial.
const CRC: [u32; 256] = crc_table(); // fixed: derived from the polynomial of RFC 3533

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut r = (i as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            r = if r & 0x8000_0000 != 0 {
                (r << 1) ^ 0x04c1_1db7
            } else {
                r << 1
            };
            bit += 1;
        }
        table[i] = r;
        i += 1;
    }
    table
}

/// The Ogg checksum of `page` with its checksum field (bytes 22 to 25) read as zero.
fn checksum(page: &[u8]) -> u32 {
    let mut crc = 0u32;
    for (i, &b) in page.iter().enumerate() {
        let b = if (22..26).contains(&i) { 0 } else { b };
        crc = (crc << 8) ^ CRC[((crc >> 24) as u8 ^ b) as usize];
    }
    crc
}

/// What the reader knows about a packet it returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PacketInfo {
    /// The page's granule position, on the last packet that ends on a page that has one.
    pub(crate) granule: Option<u64>,
    /// The last packet of the stream.
    pub(crate) last: bool,
}

/// Where a reader is in the bytes of an Ogg file; the bytes are passed to each call, so a
/// decoder can own both.
#[derive(Clone, Debug, Default)]
pub(crate) struct OggCursor {
    /// The next page's first byte.
    next_page: usize,
    serial: Option<u32>,
    sequence: Option<u32>,
    /// The current page's lacing values, the next one to use, and where its data is.
    lacing: Vec<u8>,
    segment: usize,
    data: usize,
    granule: i64,
    page_last: bool,
    page_continued: bool,
    ended: bool,
}

fn bad(name: &str, reason: impl std::fmt::Display) -> AtlasError {
    err!(BAD_OGG, name = name, reason = reason)
}

impl OggCursor {
    /// Reads the next page of the stream into the cursor; `false` at the end of the file.
    fn next_page(&mut self, name: &str, bytes: &[u8]) -> Result<bool> {
        loop {
            let at = self.next_page;
            if at >= bytes.len() {
                return Ok(false);
            }
            let head = bytes
                .get(at..at + HEADER)
                .ok_or_else(|| bad(name, "the file ends inside a page header"))?;
            if &head[0..4] != b"OggS" || head[4] != 0 {
                return Err(bad(name, format!("there is no Ogg page at byte {at}")));
            }
            let flags = head[5];
            let granule = i64::from_le_bytes([
                head[6], head[7], head[8], head[9], head[10], head[11], head[12], head[13],
            ]);
            let serial = u32::from_le_bytes([head[14], head[15], head[16], head[17]]);
            let sequence = u32::from_le_bytes([head[18], head[19], head[20], head[21]]);
            let stored = u32::from_le_bytes([head[22], head[23], head[24], head[25]]);
            let segments = usize::from(head[26]);
            let lacing = bytes
                .get(at + HEADER..at + HEADER + segments)
                .ok_or_else(|| bad(name, "the file ends inside a page header"))?;
            let body: usize = lacing.iter().map(|&l| usize::from(l)).sum();
            let end = at + HEADER + segments + body;
            let page = bytes
                .get(at..end)
                .ok_or_else(|| bad(name, "the file ends inside a page"))?;
            if checksum(page) != stored {
                return Err(bad(
                    name,
                    format!("the checksum of the page at byte {at} does not match"),
                ));
            }
            self.next_page = end;
            match self.serial {
                None if flags & FIRST == 0 => {
                    return Err(bad(name, "the first page does not start a stream"));
                }
                None => self.serial = Some(serial),
                Some(ours) if ours != serial => continue,
                Some(_) => {}
            }
            if self.sequence.is_some_and(|s| s.wrapping_add(1) != sequence) {
                return Err(bad(
                    name,
                    format!("a page is missing before the page at byte {at}"),
                ));
            }
            self.sequence = Some(sequence);
            self.lacing.clear();
            self.lacing.extend_from_slice(lacing);
            self.segment = 0;
            self.data = at + HEADER + segments;
            self.granule = granule;
            self.page_last = flags & LAST != 0;
            self.page_continued = flags & CONTINUED != 0;
            return Ok(true);
        }
    }

    /// The next packet of the stream into `out`; `None` after the last one.
    pub(crate) fn next_packet(
        &mut self,
        name: &str,
        bytes: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<Option<PacketInfo>> {
        out.clear();
        if self.ended {
            return Ok(None);
        }
        let mut started = false;
        loop {
            if self.segment >= self.lacing.len() {
                if self.page_last {
                    self.ended = true;
                    return if started {
                        Err(bad(name, "the last page ends inside a packet"))
                    } else {
                        Ok(None)
                    };
                }
                let first_page = self.serial.is_none();
                if !self.next_page(name, bytes)? {
                    self.ended = true;
                    return if first_page {
                        Err(bad(name, "it has no Ogg page"))
                    } else if started {
                        Err(bad(name, "the file ends inside a packet"))
                    } else {
                        Ok(None)
                    };
                }
                if self.page_continued != started {
                    return Err(bad(name, "a packet is cut between pages"));
                }
                continue;
            }
            let len = usize::from(self.lacing[self.segment]);
            out.extend_from_slice(&bytes[self.data..self.data + len]);
            if out.len() > MAX_PACKET {
                return Err(bad(name, "a packet is larger than 16 MiB"));
            }
            self.data += len;
            self.segment += 1;
            started = true;
            if len < 255 {
                let ends_page = self.lacing[self.segment..].iter().all(|&l| l == 255);
                let granule = (ends_page && self.granule >= 0).then_some(self.granule as u64);
                let last = self.page_last && self.segment == self.lacing.len();
                return Ok(Some(PacketInfo { granule, last }));
            }
        }
    }

    /// The granule position of the stream's last page, read from the page headers only.
    pub(crate) fn last_granule(name: &str, bytes: &[u8]) -> Result<Option<u64>> {
        let mut cursor = Self::default();
        let mut last = None;
        while cursor.next_page(name, bytes)? {
            if cursor.granule >= 0 {
                last = Some(cursor.granule as u64);
            }
            if cursor.page_last {
                break;
            }
        }
        Ok(last)
    }
}

/// A reader of one Ogg file's packets (the tests' view of the cursor).
#[cfg(test)]
pub(crate) struct OggReader<'a> {
    name: &'a str,
    bytes: &'a [u8],
    cursor: OggCursor,
}

#[cfg(test)]
impl<'a> OggReader<'a> {
    /// A reader at the start of `bytes`.
    pub(crate) fn new(name: &'a str, bytes: &'a [u8]) -> Self {
        Self {
            name,
            bytes,
            cursor: OggCursor::default(),
        }
    }

    /// The next packet into `out`; `None` after the last one.
    pub(crate) fn next_packet(&mut self, out: &mut Vec<u8>) -> Result<Option<PacketInfo>> {
        self.cursor.next_packet(self.name, self.bytes, out)
    }
}
