//! Streaming a long sound from its file a chunk at a time ([`WavStream`]), decoding a coded one
//! from memory while it plays ([`CodedStream`]), and the frame source a voice reads, held or
//! streamed ([`Source`]).
//!
//! A stream keeps one chunk of decoded frames (4096 by default) and reads the next when the
//! voice reaches its end; a loop seeks back to the first sample; skipping (a virtual voice)
//! seeks instead of decoding. In v0 the mixer runs on the game thread, so the reads happen
//! there, never on the device's thread.

use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use atlas_core::{err, Result};

use crate::clip::{check_loop, loop_of, Clip};
use crate::decoder::{open_decoder, unsupported, Decoder};
use crate::errors::BAD_WAV;
use crate::wav::{convert, io_error, read_exact, read_info, SampleFormat, WavInfo};

/// Frames decoded per read of a stream.
const DEFAULT_CHUNK_FRAMES: usize = 4096; // fixed: about 85 ms at 48 kHz; small next to the file, large next to a block

/// Anything a stream can read from: a file, or bytes in memory.
pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

/// A WAV file played from its reader without decoding it all.
pub struct WavStream {
    name: String,
    reader: Box<dyn ReadSeek>,
    info: WavInfo,
    chunk_frames: usize,
    bytes: Vec<u8>,
    chunk: Vec<f32>,
    /// The frame of the file that `chunk` starts at.
    chunk_start: u64,
    /// Frames in `chunk`.
    len: usize,
    /// The next frame of `chunk` to give.
    at: usize,
    /// The frame the reader is at.
    file_frame: u64,
    loop_points: Option<[u64; 2]>,
}

impl std::fmt::Debug for WavStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WavStream")
            .field("name", &self.name)
            .field("info", &self.info)
            .field("chunk_frames", &self.chunk_frames)
            .finish_non_exhaustive()
    }
}

impl WavStream {
    /// Opens a stream over `reader`, reading only its header. `name` is how errors name it.
    ///
    /// # Errors
    /// As `read_info`: a damaged file, an unsupported format, a failed read; `ATL-AUDIO-0012`
    /// for IMA ADPCM, which plays decoded, not streamed (L-audio-03).
    pub fn open(name: &str, reader: impl Read + Seek + Send + 'static) -> Result<Self> {
        let mut reader = reader;
        let info = read_info(name, &mut reader)?;
        if info.format == SampleFormat::ImaAdpcm {
            return Err(unsupported(name, "IMA ADPCM played as a stream"));
        }
        Ok(Self {
            name: name.to_owned(),
            reader: Box::new(reader),
            info,
            chunk_frames: DEFAULT_CHUNK_FRAMES,
            bytes: Vec::new(),
            chunk: Vec::new(),
            chunk_start: 0,
            len: 0,
            at: 0,
            file_frame: 0,
            loop_points: None,
        })
    }

    /// The same stream decoding `frames` frames per read (at least 1).
    #[must_use]
    pub fn with_chunk_frames(mut self, frames: usize) -> Self {
        self.chunk_frames = frames.max(1);
        self
    }

    /// The same stream repeating the frames of `points`, the last one not included, when its
    /// voice loops (all of them for `None`).
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for points that are not inside the sound, the first one first.
    pub fn with_loop(mut self, points: Option<[u64; 2]>) -> Result<Self> {
        if let Some(points) = points {
            check_loop(points, self.info.frames)?;
        }
        self.loop_points = points;
        Ok(self)
    }

    /// What the header says.
    #[must_use]
    pub fn info(&self) -> &WavInfo {
        &self.info
    }

    /// The frame it starts again at, and the one it ends at.
    fn bounds(&self, looping: bool) -> [u64; 2] {
        let total = self.info.frames;
        loop_of(self.loop_points.filter(|_| looping), total)
    }

    /// Reads the chunk after the current one (from the loop's start when looping past its end);
    /// `false` at the end.
    fn refill(&mut self, looping: bool) -> Result<bool> {
        let [first, total] = self.bounds(looping);
        let mut start = self.chunk_start + self.len as u64;
        if start >= total {
            if !looping || total == 0 {
                return Ok(false);
            }
            start = first;
        }
        let align = self.info.block_align();
        if start != self.file_frame {
            let offset = self.info.data_offset + start * align as u64;
            self.reader
                .seek(SeekFrom::Start(offset))
                .map_err(|e| io_error(&self.name, &e))?;
        }
        let frames = (total - start).min(self.chunk_frames as u64) as usize;
        self.bytes.resize(frames * align, 0);
        read_exact(&self.name, &mut self.reader, &mut self.bytes, "the samples")?;
        self.chunk.clear();
        if !convert(self.info.format, &self.bytes, &mut self.chunk) {
            return Err(err!(
                BAD_WAV,
                name = self.name,
                reason = "a sample is not a finite number"
            ));
        }
        self.chunk_start = start;
        self.len = frames;
        self.at = 0;
        self.file_frame = start + frames as u64;
        Ok(true)
    }

    fn next_frame(&mut self, looping: bool) -> Result<Option<[f32; 2]>> {
        if self.at >= self.len && !self.refill(looping)? {
            return Ok(None);
        }
        let channels = usize::from(self.info.channels);
        let at = self.at * channels;
        self.at += 1;
        Ok(match self.chunk.get(at..at + channels) {
            Some([l, r]) => Some([*l, *r]),
            Some([m]) => Some([*m, *m]),
            _ => None,
        })
    }

    fn skip(&mut self, frames: u64, looping: bool) -> bool {
        let [first, total] = self.bounds(looping);
        let mut pos = self.chunk_start + self.at as u64 + frames;
        if pos >= total {
            if !looping || total == 0 {
                self.chunk_start = total;
                self.len = 0;
                self.at = 0;
                return false;
            }
            pos = wrapped(pos, [first, total]);
        }
        if pos >= self.chunk_start && pos < self.chunk_start + self.len as u64 {
            self.at = (pos - self.chunk_start) as usize;
        } else {
            self.chunk_start = pos;
            self.len = 0;
            self.at = 0;
        }
        true
    }
}

/// The frame of the loop of `bounds` that a play `pos` frames long has reached, past its end.
fn wrapped(pos: u64, [first, end]: [u64; 2]) -> u64 {
    first + (pos - first) % (end - first)
}

/// A sound file held in memory and decoded while it plays (QOA, Ogg Vorbis or WAV). A loop and a
/// skip decode again what is before the frame they go to.
pub struct CodedStream {
    decoder: Box<dyn Decoder>,
    /// Samples per frame.
    channels: u16,
    rate: u32,
    frames: u64,
    loop_points: Option<[u64; 2]>,
    chunk: Vec<f32>,
    /// The frame of the sound that `chunk` starts at.
    chunk_start: u64,
    /// The next frame to give.
    pos: u64,
}

impl std::fmt::Debug for CodedStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodedStream")
            .field("rate", &self.rate)
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

impl CodedStream {
    /// A stream over the file `bytes` of `frames` frames, whose voice repeats the frames of
    /// `points` when it loops (all of them for `None`). `name` is how errors name it.
    ///
    /// # Errors
    /// As `open_decoder`; `ATL-AUDIO-0003` for points that are not inside the sound.
    pub fn open(
        name: &str,
        bytes: Arc<[u8]>,
        frames: u64,
        points: Option<[u64; 2]>,
    ) -> Result<Self> {
        if let Some(points) = points {
            check_loop(points, frames)?;
        }
        let decoder = open_decoder(name, bytes)?;
        Ok(Self {
            channels: decoder.channels(),
            rate: decoder.rate(),
            decoder,
            frames,
            loop_points: points,
            chunk: Vec::new(),
            chunk_start: 0,
            pos: 0,
        })
    }

    /// The frame after the chunk.
    fn chunk_end(&self) -> u64 {
        self.chunk_start + (self.chunk.len() / usize::from(self.channels)) as u64
    }

    /// Decodes until the chunk holds the frame at `pos`; `false` when the file ends before it.
    fn seek(&mut self) -> Result<bool> {
        if self.pos < self.chunk_start {
            self.decoder.rewind()?;
            self.chunk.clear();
            self.chunk_start = 0;
        }
        while self.pos >= self.chunk_end() {
            self.chunk_start = self.chunk_end();
            self.chunk.clear();
            if self.decoder.decode_next(&mut self.chunk)? == 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn next_frame(&mut self, looping: bool) -> Result<Option<[f32; 2]>> {
        let [first, end] = loop_of(self.loop_points.filter(|_| looping), self.frames);
        if self.pos >= end {
            if !looping || end == 0 {
                return Ok(None);
            }
            self.pos = first;
        }
        if !self.seek()? {
            return Ok(None);
        }
        let channels = usize::from(self.channels);
        let at = (self.pos - self.chunk_start) as usize * channels;
        self.pos += 1;
        Ok(match self.chunk.get(at..at + channels) {
            Some([l, r]) => Some([*l, *r]),
            Some([m]) => Some([*m, *m]),
            _ => None,
        })
    }

    fn skip(&mut self, frames: u64, looping: bool) -> bool {
        let [first, end] = loop_of(self.loop_points.filter(|_| looping), self.frames);
        self.pos += frames;
        if self.pos >= end {
            if !looping || end == 0 {
                self.pos = self.frames;
                return false;
            }
            self.pos = wrapped(self.pos, [first, end]);
        }
        true
    }
}

/// Where a voice reads its frames: a clip in memory or a stream.
pub(crate) enum Source {
    /// A held clip and the next frame to give.
    Clip { clip: Arc<Clip>, pos: u64 },
    /// A stream.
    Stream(Box<WavStream>),
    /// A coded file in memory.
    Coded(Box<CodedStream>),
}

impl Source {
    /// Frames per second of the sound.
    pub(crate) fn rate(&self) -> u32 {
        match self {
            Self::Clip { clip, .. } => clip.rate(),
            Self::Stream(s) => s.info.rate,
            Self::Coded(s) => s.rate,
        }
    }

    /// Samples per frame of the sound.
    pub(crate) fn channels(&self) -> u16 {
        match self {
            Self::Clip { clip, .. } => clip.channels(),
            Self::Stream(s) => s.info.channels,
            Self::Coded(s) => s.channels,
        }
    }

    /// The next frame as left and right; `None` at the end (never when looping a sound that
    /// has frames).
    pub(crate) fn next_frame(&mut self, looping: bool) -> Result<Option<[f32; 2]>> {
        match self {
            Self::Clip { clip, pos } => {
                let points = clip.loop_points().filter(|_| looping);
                let [first, end] = loop_of(points, clip.frames());
                if *pos >= end {
                    if !looping || end == 0 {
                        return Ok(None);
                    }
                    *pos = first;
                }
                let frame = clip.frame(*pos);
                *pos += 1;
                Ok(frame)
            }
            Self::Stream(s) => s.next_frame(looping),
            Self::Coded(s) => s.next_frame(looping),
        }
    }

    /// Passes over `frames` frames without reading them; `false` when that reaches the end.
    pub(crate) fn skip(&mut self, frames: u64, looping: bool) -> bool {
        match self {
            Self::Clip { clip, pos } => {
                let points = clip.loop_points().filter(|_| looping);
                let [first, end] = loop_of(points, clip.frames());
                *pos += frames;
                if *pos >= end {
                    if !looping || end == 0 {
                        *pos = end;
                        return false;
                    }
                    *pos = wrapped(*pos, [first, end]);
                }
                true
            }
            Self::Stream(s) => s.skip(frames, looping),
            Self::Coded(s) => s.skip(frames, looping),
        }
    }
}
