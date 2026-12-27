//! The own Ogg Vorbis decoder (AU-P3, feature `vorbis`), written from the Vorbis I specification
//! (Xiph.Org, 2020 revision) and the Ogg page format (RFC 3533); no code taken from any decoder.
//!
//! ```text
//!   Ogg pages ──ogg──▶ packets ──setup──▶ codebooks, floors, residues, mappings, modes
//!   audio packet ──▶ floors (per channel) ──▶ residues (per submap) ──▶ inverse coupling
//!                ──▶ floor x residue ──▶ inverse MDCT ──▶ window ──▶ overlap-add ──▶ frames
//! ```
//!
//! Floor type 0 and more than two channels are refused (`ATL-AUDIO-0012`); a damaged stream is
//! `ATL-AUDIO-0010` (container) or `0011` (codec), never a panic. The last page's granule
//! position trims the end, so a file decodes to the length its encoder was given.

pub(crate) mod bits;
pub(crate) mod codebook;
mod floor;
pub(crate) mod mdct;
pub(crate) mod ogg;
mod residue;
mod setup;

use atlas_core::{err, AtlasError, Result};

use self::bits::BitReader;
use self::codebook::ilog;
use self::mdct::{slope, Imdct};
use self::ogg::OggCursor;
use self::setup::{check_comment, read_ident, read_setup, HeaderError, Setup};
use crate::decoder::{check_sound, unsupported, Decoder};
use crate::errors::BAD_VORBIS;

fn bad(name: &str, reason: impl std::fmt::Display) -> AtlasError {
    err!(BAD_VORBIS, name = name, reason = reason)
}

fn header_error(name: &str, error: &HeaderError) -> AtlasError {
    match error {
        HeaderError::Bad(reason) => bad(name, *reason),
        HeaderError::Unsupported(what) => unsupported(name, *what),
    }
}

/// A Vorbis stream after its three headers: the setup, and the overlap state between packets.
pub(crate) struct Stream {
    name: String,
    channels: usize,
    rate: u32,
    blocks: [usize; 2],
    setup: Setup,
    imdct: [Imdct; 2],
    /// The rising window slope of a short and of a long block (half a block each).
    slopes: [Vec<f32>; 2],
    /// The size of the previous block, `None` before the first audio packet.
    previous: Option<usize>,
    /// Per channel, the windowed right half of the previous block.
    tails: Vec<Vec<f32>>,
    /// Scratch: per channel spectrum, and one block of time samples per channel.
    spectra: Vec<Vec<f32>>,
    times: Vec<Vec<f32>>,
}

impl Stream {
    /// Reads the identification, comment and setup headers.
    pub(crate) fn new(name: &str, ident: &[u8], comment: &[u8], setup: &[u8]) -> Result<Self> {
        let id = read_ident(ident).map_err(|e| header_error(name, &e))?;
        check_sound(
            name,
            "Ogg Vorbis",
            id.rate,
            id.channels.min(usize::from(u16::MAX)) as u16,
        )?;
        check_comment(comment).map_err(|e| header_error(name, &e))?;
        let setup = read_setup(setup, id.channels).map_err(|e| header_error(name, &e))?;
        let imdct = [
            Imdct::new(id.blocks[0]).ok_or_else(|| bad(name, "a block size is out of range"))?,
            Imdct::new(id.blocks[1]).ok_or_else(|| bad(name, "a block size is out of range"))?,
        ];
        Ok(Self {
            name: name.to_owned(),
            channels: id.channels,
            rate: id.rate,
            blocks: id.blocks,
            setup,
            imdct,
            slopes: [slope(id.blocks[0] / 2), slope(id.blocks[1] / 2)],
            previous: None,
            tails: vec![Vec::new(); id.channels],
            spectra: vec![Vec::new(); id.channels],
            times: vec![vec![0.0; id.blocks[1]]; id.channels],
        })
    }

    /// Forgets the overlap, as at the start of the stream.
    fn reset(&mut self) {
        self.previous = None;
    }

    /// Decodes one audio packet (section 4.3) and appends its finished frames to `out`,
    /// interleaved; returns how many (none for the first packet, which only primes the overlap,
    /// and none for a packet that is not audio or ends before its mode).
    pub(crate) fn decode_packet(&mut self, packet: &[u8], out: &mut Vec<f32>) -> Result<usize> {
        let mut r = BitReader::new(packet);
        if r.read(1) != Some(0) {
            return Ok(0);
        }
        let Some(mode) = r.read(ilog(self.setup.modes.len() as u32 - 1)) else {
            return Ok(0);
        };
        let Some(mode) = self.setup.modes.get(mode as usize) else {
            return Err(bad(&self.name, "a packet names a mode that does not exist"));
        };
        let long = mode.long;
        let mapping = &self.setup.mappings[mode.mapping];
        let n = self.blocks[usize::from(long)];
        let (previous_long, next_long) = if long {
            match (r.flag(), r.flag()) {
                (Some(p), Some(x)) => (p, x),
                _ => return Ok(0),
            }
        } else {
            (false, false)
        };
        let half = n / 2;

        // Floors in channel order, then the channels coupled with a used one become used.
        let curves: Vec<_> = (0..self.channels)
            .map(|c| {
                let floor = mapping.submaps[mapping.mux[c]].0;
                self.setup.floors[floor].decode(&mut r, &self.setup.books)
            })
            .collect();
        let mut unused: Vec<bool> = curves.iter().map(Option::is_none).collect();
        for &(m, a) in &mapping.coupling {
            if !unused[m] || !unused[a] {
                unused[m] = false;
                unused[a] = false;
            }
        }
        // Residues in submap order.
        for (s, &(_, residue)) in mapping.submaps.iter().enumerate() {
            let members: Vec<usize> = (0..self.channels)
                .filter(|&c| mapping.mux[c] == s)
                .collect();
            let mut vectors: Vec<Vec<f32>> = members
                .iter()
                .map(|&c| std::mem::take(&mut self.spectra[c]))
                .collect();
            let skip: Vec<bool> = members.iter().map(|&c| unused[c]).collect();
            self.setup.residues[residue].decode(
                &mut r,
                &self.setup.books,
                &mut vectors,
                &skip,
                half,
            );
            for (&c, v) in members.iter().zip(vectors) {
                self.spectra[c] = v;
            }
        }
        // Inverse coupling, last pair first.
        for &(m, a) in mapping.coupling.iter().rev() {
            let (mag, ang) = pair(&mut self.spectra, m, a);
            for (mv, av) in mag.iter_mut().zip(ang.iter_mut()) {
                let (m0, a0) = (*mv, *av);
                (*mv, *av) = match (m0 > 0.0, a0 > 0.0) {
                    (true, true) => (m0, m0 - a0),
                    (true, false) => (m0 + a0, m0),
                    (false, true) => (m0, m0 + a0),
                    (false, false) => (m0 - a0, m0),
                };
            }
        }
        // Floor times residue, the inverse MDCT and the window.
        let index = usize::from(long);
        for (c, curve) in curves.iter().enumerate() {
            let spectrum = &mut self.spectra[c];
            match curve {
                Some(curve) => {
                    let floor = mapping.submaps[mapping.mux[c]].0;
                    self.setup.floors[floor].apply(curve, spectrum);
                }
                None => spectrum.iter_mut().for_each(|v| *v = 0.0),
            }
            let time = &mut self.times[c][..n];
            self.imdct[index].inverse(spectrum, time);
            apply_window(
                time,
                &self.slopes,
                self.blocks[0],
                long,
                previous_long,
                next_long,
            );
        }
        Ok(self.overlap(n, out))
    }

    /// Overlaps the new block of `n` with the previous block's right half and appends the
    /// finished frames, from the centre of the previous block to the centre of this one.
    fn overlap(&mut self, n: usize, out: &mut Vec<f32>) -> usize {
        let frames = match self.previous {
            Some(previous) => {
                let frames = previous / 4 + n / 4;
                let start = out.len();
                out.resize(start + frames * self.channels, 0.0);
                for c in 0..self.channels {
                    let tail = &self.tails[c];
                    let time = &self.times[c];
                    for q in 0..frames {
                        let mut v = tail.get(q).copied().unwrap_or(0.0);
                        if let Some(at) = (q + n / 4).checked_sub(previous / 4) {
                            v += time[at];
                        }
                        out[start + q * self.channels + c] = v;
                    }
                }
                frames
            }
            None => 0,
        };
        for c in 0..self.channels {
            self.tails[c].clear();
            self.tails[c].extend_from_slice(&self.times[c][n / 2..n]);
        }
        self.previous = Some(n);
        frames
    }
}

/// Multiplies a block by its window (section 4.3.1): the halves next to a short block have the
/// short slope, centred on the block's quarter points.
fn apply_window(
    time: &mut [f32],
    slopes: &[Vec<f32>; 2],
    short: usize,
    long: bool,
    previous_long: bool,
    next_long: bool,
) {
    let n = time.len();
    let (left_start, left) = if long && !previous_long {
        (n / 4 - short / 4, &slopes[0])
    } else {
        (0, &slopes[usize::from(long)])
    };
    let (right_start, right) = if long && !next_long {
        (n * 3 / 4 - short / 4, &slopes[0])
    } else {
        (n / 2, &slopes[usize::from(long)])
    };
    let left_end = left_start + left.len();
    let right_end = right_start + right.len();
    for (i, t) in time.iter_mut().enumerate() {
        let w = if i < left_start {
            0.0
        } else if i < left_end {
            left[i - left_start]
        } else if i < right_start {
            1.0
        } else if i < right_end {
            right[right.len() - 1 - (i - right_start)]
        } else {
            0.0
        };
        *t *= w;
    }
}

/// Two distinct vectors of `v`, mutably.
fn pair(v: &mut [Vec<f32>], a: usize, b: usize) -> (&mut Vec<f32>, &mut Vec<f32>) {
    if a < b {
        let (low, high) = v.split_at_mut(b);
        (&mut low[a], &mut high[0])
    } else {
        let (low, high) = v.split_at_mut(a);
        (&mut high[0], &mut low[b])
    }
}

/// An Ogg Vorbis file held in memory, decoded a packet at a time.
pub struct VorbisDecoder<B> {
    name: String,
    bytes: B,
    stream: Stream,
    cursor: OggCursor,
    /// The cursor after the three headers, for a rewind.
    first_audio: OggCursor,
    total: Option<u64>,
    produced: u64,
    ended: bool,
    packet: Vec<u8>,
}

impl<B: AsRef<[u8]>> VorbisDecoder<B> {
    /// Reads the three headers of `bytes`. `name` is how errors name it.
    ///
    /// # Errors
    /// `ATL-AUDIO-0010` for a damaged container, `0011` for a damaged Vorbis header, `0012` for
    /// a stream it does not decode (floor type 0, more than two channels).
    pub fn new(name: &str, bytes: B) -> Result<Self> {
        let data = bytes.as_ref();
        let mut cursor = OggCursor::default();
        let mut headers = [Vec::new(), Vec::new(), Vec::new()];
        for header in &mut headers {
            if cursor.next_packet(name, data, header)?.is_none() {
                return Err(bad(name, "the stream ends before its three headers"));
            }
        }
        let stream = Stream::new(name, &headers[0], &headers[1], &headers[2])?;
        let total = OggCursor::last_granule(name, data)?;
        Ok(Self {
            name: name.to_owned(),
            first_audio: cursor.clone(),
            cursor,
            bytes,
            stream,
            total,
            produced: 0,
            ended: false,
            packet: Vec::new(),
        })
    }
}

impl<B: AsRef<[u8]> + Send> Decoder for VorbisDecoder<B> {
    fn rate(&self) -> u32 {
        self.stream.rate
    }

    fn channels(&self) -> u16 {
        self.stream.channels as u16
    }

    fn frames(&self) -> Option<u64> {
        self.total
    }

    fn decode_next(&mut self, out: &mut Vec<f32>) -> Result<usize> {
        while !self.ended {
            let Some(info) =
                self.cursor
                    .next_packet(&self.name, self.bytes.as_ref(), &mut self.packet)?
            else {
                self.ended = true;
                break;
            };
            let start = out.len();
            let mut frames = self.stream.decode_packet(&self.packet, out)?;
            if info.last {
                self.ended = true;
                if let Some(end) = info.granule {
                    let allowed = end.saturating_sub(self.produced);
                    if (frames as u64) > allowed {
                        frames = allowed as usize;
                        out.truncate(start + frames * self.stream.channels);
                    }
                }
            }
            self.produced += frames as u64;
            if frames > 0 {
                return Ok(frames);
            }
        }
        Ok(0)
    }

    fn rewind(&mut self) -> Result<()> {
        self.cursor = self.first_audio.clone();
        self.stream.reset();
        self.produced = 0;
        self.ended = false;
        Ok(())
    }
}
