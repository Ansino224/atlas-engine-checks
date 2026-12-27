//! The own WAV reader (ADR 0044: WAV and PCM are own and small): RIFF WAVE files of 8, 16, 24 or
//! 32-bit integer PCM, 32-bit float or IMA ADPCM samples, mono or stereo, in the plain or the
//! `WAVE_FORMAT_EXTENSIBLE` form; and the 16-bit writer the importer cooks with.
//!
//! The header is read chunk by chunk up to the `data` chunk (unknown chunks such as `LIST` are
//! skipped with their pad byte); every size is checked against the length of the file before
//! anything is allocated, so a damaged file is a coded error (`ATL-AUDIO-0001` or `0002`),
//! never a panic or a huge allocation.

use std::io::{Cursor, ErrorKind, Read, Seek, SeekFrom};

use atlas_core::{err, AtlasError, Result};

use crate::adpcm;
use crate::clip::{check_layout, Clip};
use crate::decoder::{too_long, Decoder};
use crate::errors::{BAD_WAV, SOUND_IO, UNSUPPORTED_WAV};

/// Chunks read before the `data` chunk at most.
const MAX_CHUNKS: usize = 64; // fixed: real files have a handful; bounds the work on a damaged one
/// The largest `fmt` chunk read (the extensible form has 40 bytes).
const MAX_FMT: u64 = 64; // fixed: larger is not a WAV format chunk
/// `WAVE_FORMAT_PCM`.
const TAG_PCM: u16 = 1; // fixed: the WAV format tag
/// `WAVE_FORMAT_IEEE_FLOAT`.
const TAG_FLOAT: u16 = 3; // fixed: the WAV format tag
/// `WAVE_FORMAT_IMA_ADPCM` (also called DVI ADPCM).
const TAG_IMA_ADPCM: u16 = 0x11; // fixed: the WAV format tag
/// `WAVE_FORMAT_EXTENSIBLE`: the real tag is the first two bytes of the subformat GUID.
const TAG_EXTENSIBLE: u16 = 0xFFFE; // fixed: the WAV format tag
/// The GUID bytes after the tag in every `KSDATAFORMAT_SUBTYPE_*` of the extensible form.
const GUID_TAIL: [u8; 14] = [
    0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
]; // fixed: the published GUID of the WAV subformats
/// Frames a [`WavDecoder`] gives per call for PCM (ADPCM gives one block).
const CHUNK_FRAMES: u64 = 4096; // fixed: about 85 ms at 48 kHz, as the stream's chunk

/// How the samples of a WAV file are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SampleFormat {
    /// Unsigned 8-bit integers, 128 is silence.
    Pcm8,
    /// Signed 16-bit integers.
    Pcm16,
    /// Signed 24-bit integers.
    Pcm24,
    /// Signed 32-bit integers.
    Pcm32,
    /// 32-bit IEEE floats.
    Float32,
    /// IMA ADPCM: blocks of 4-bit codes (see [`WavInfo::frames_per_block`]).
    ImaAdpcm,
}

impl SampleFormat {
    /// Bytes per sample; `None` for IMA ADPCM, which is stored in blocks.
    #[must_use]
    pub fn bytes(self) -> Option<usize> {
        match self {
            Self::Pcm8 => Some(1),
            Self::Pcm16 => Some(2),
            Self::Pcm24 => Some(3),
            Self::Pcm32 | Self::Float32 => Some(4),
            Self::ImaAdpcm => None,
        }
    }
}

/// What the header of a WAV file says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WavInfo {
    /// Samples per frame: 1 or 2.
    pub channels: u16,
    /// Frames per second.
    pub rate: u32,
    /// How each sample is stored.
    pub format: SampleFormat,
    /// Whole frames of sound (for IMA ADPCM, the `fact` chunk's count when it has one).
    pub frames: u64,
    /// Where the samples start in the file.
    pub data_offset: u64,
    /// Bytes per block: a frame for PCM, the block of the `fmt` chunk for IMA ADPCM.
    pub block: u32,
    /// Frames per block: 1 for PCM.
    pub frames_per_block: u32,
}

impl WavInfo {
    /// Bytes per block (a frame for PCM).
    #[must_use]
    pub fn block_align(&self) -> usize {
        self.block as usize
    }
}

/// The format chunk: format, channels, rate, block bytes, frames per block.
struct Fmt {
    format: SampleFormat,
    channels: u16,
    rate: u32,
    block: u32,
    frames_per_block: u32,
}

fn bad(name: &str, reason: impl std::fmt::Display) -> AtlasError {
    err!(BAD_WAV, name = name, reason = reason)
}

fn unsupported(name: &str, what: impl std::fmt::Display) -> AtlasError {
    err!(UNSUPPORTED_WAV, name = name, what = what)
}

pub(crate) fn io_error(name: &str, error: &std::io::Error) -> AtlasError {
    err!(SOUND_IO, path = name, reason = error)
}

/// Reads exactly `buf.len()` bytes; the end of the file is a damaged file.
pub(crate) fn read_exact(name: &str, r: &mut impl Read, buf: &mut [u8], what: &str) -> Result<()> {
    r.read_exact(buf).map_err(|e| {
        if e.kind() == ErrorKind::UnexpectedEof {
            bad(name, format!("the file ends inside {what}"))
        } else {
            io_error(name, &e)
        }
    })
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The format of a `fmt` chunk body (16 to 64 bytes).
fn parse_fmt(name: &str, body: &[u8]) -> Result<Fmt> {
    let mut tag = u16_at(body, 0);
    let channels = u16_at(body, 2);
    let rate = u32_at(body, 4);
    let align = u16_at(body, 12);
    let bits = u16_at(body, 14);
    if tag == TAG_EXTENSIBLE {
        if body.len() < 40 {
            return Err(bad(
                name,
                "the extensible fmt chunk is shorter than 40 bytes",
            ));
        }
        if body[26..40] != GUID_TAIL {
            return Err(unsupported(name, "an unknown extensible subformat"));
        }
        tag = u16_at(body, 24);
    }
    let format = match (tag, bits) {
        (TAG_PCM, 8) => SampleFormat::Pcm8,
        (TAG_PCM, 16) => SampleFormat::Pcm16,
        (TAG_PCM, 24) => SampleFormat::Pcm24,
        (TAG_PCM, 32) => SampleFormat::Pcm32,
        (TAG_FLOAT, 32) => SampleFormat::Float32,
        (TAG_IMA_ADPCM, 4) => SampleFormat::ImaAdpcm,
        (TAG_PCM, b) => return Err(unsupported(name, format!("{b}-bit PCM"))),
        (TAG_FLOAT, b) => return Err(unsupported(name, format!("{b}-bit float"))),
        (TAG_IMA_ADPCM, b) => return Err(unsupported(name, format!("{b}-bit IMA ADPCM"))),
        (t, _) => return Err(unsupported(name, format!("format tag {t}"))),
    };
    check_layout(name, rate, channels)?;
    let Some(bytes) = format.bytes() else {
        // IMA ADPCM: the block and its frames, which the extra bytes repeat.
        let fpb = adpcm::frames_per_block(usize::from(align), usize::from(channels))
            .ok_or_else(|| bad(name, format!("an IMA ADPCM block of {align} bytes")))?;
        if body.len() >= 20 && usize::from(u16_at(body, 18)) != fpb {
            return Err(bad(
                name,
                format!(
                    "the fmt chunk says {} frames a block, the block holds {fpb}",
                    u16_at(body, 18)
                ),
            ));
        }
        return Ok(Fmt {
            format,
            channels,
            rate,
            block: u32::from(align),
            frames_per_block: fpb as u32,
        });
    };
    let expected = usize::from(channels) * bytes;
    if usize::from(align) != expected {
        return Err(bad(
            name,
            format!("the block align is {align}, not {expected}"),
        ));
    }
    Ok(Fmt {
        format,
        channels,
        rate,
        block: u32::from(align),
        frames_per_block: 1,
    })
}

/// Whole frames in `size` bytes of data.
fn frames_in(fmt: &Fmt, size: u64) -> u64 {
    let block = u64::from(fmt.block);
    let whole = size / block * u64::from(fmt.frames_per_block);
    if fmt.frames_per_block == 1 {
        return whole;
    }
    // A cut last ADPCM block holds its header's frame and 8 frames per whole group.
    let rest = size % block;
    let head = 4 * u64::from(fmt.channels);
    if rest < head {
        whole
    } else {
        whole + 1 + (rest - head) / head * 8
    }
}

/// Reads the header of a WAV file up to its samples and leaves `r` at the first sample.
///
/// # Errors
/// `ATL-AUDIO-0001` for a damaged or cut file; `ATL-AUDIO-0002` for a format other than 8, 16,
/// 24 or 32-bit PCM, 32-bit float or IMA ADPCM, mono or stereo, at 8000 to 192000 Hz;
/// `ATL-AUDIO-0007` when reading fails.
pub fn read_info<R: Read + Seek>(name: &str, r: &mut R) -> Result<WavInfo> {
    let len = r.seek(SeekFrom::End(0)).map_err(|e| io_error(name, &e))?;
    r.seek(SeekFrom::Start(0)).map_err(|e| io_error(name, &e))?;
    let mut head = [0u8; 12];
    read_exact(name, r, &mut head, "the RIFF header")?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return Err(bad(name, "it does not start with RIFF and WAVE"));
    }
    let mut pos = 12u64;
    let mut fmt = None;
    let mut fact = None;
    for _ in 0..MAX_CHUNKS {
        let mut chunk = [0u8; 8];
        read_exact(name, r, &mut chunk, "a chunk header")?;
        pos += 8;
        let size = u64::from(u32_at(&chunk, 4));
        let left = len.saturating_sub(pos);
        match &chunk[0..4] {
            b"data" => {
                let Some(fmt) = fmt else {
                    return Err(bad(name, "the data chunk comes before the fmt chunk"));
                };
                if size > left {
                    return Err(bad(
                        name,
                        format!("the data chunk says {size} bytes, the file has {left}"),
                    ));
                }
                let mut frames = frames_in(&fmt, size);
                if let (SampleFormat::ImaAdpcm, Some(counted)) = (fmt.format, fact) {
                    frames = frames.min(counted);
                }
                return Ok(WavInfo {
                    channels: fmt.channels,
                    rate: fmt.rate,
                    format: fmt.format,
                    frames,
                    data_offset: pos,
                    block: fmt.block,
                    frames_per_block: fmt.frames_per_block,
                });
            }
            b"fmt " | b"fact" => {
                let fmt_chunk = &chunk[0..4] == b"fmt ";
                let low = if fmt_chunk { 16 } else { 4 };
                if !(low..=MAX_FMT).contains(&size) || size > left {
                    return Err(bad(name, format!("a format chunk has {size} bytes")));
                }
                let mut body = [0u8; MAX_FMT as usize];
                let body = &mut body[..size as usize];
                read_exact(name, r, body, "a format chunk")?;
                if fmt_chunk {
                    fmt = Some(parse_fmt(name, body)?);
                } else {
                    fact = Some(u64::from(u32_at(body, 0)));
                }
                if size % 2 == 1 {
                    r.seek(SeekFrom::Current(1))
                        .map_err(|e| io_error(name, &e))?;
                }
                pos += size + size % 2;
            }
            _ => {
                let padded = size + size % 2;
                if padded > left {
                    return Err(bad(name, "a chunk before the data is cut short"));
                }
                let step = i64::try_from(padded).map_err(|_| bad(name, "a chunk is too long"))?;
                r.seek(SeekFrom::Current(step))
                    .map_err(|e| io_error(name, &e))?;
                pos += padded;
            }
        }
    }
    Err(bad(
        name,
        format!("no data chunk in the first {MAX_CHUNKS} chunks"),
    ))
}

/// Appends the samples of `bytes` (whole samples of a PCM or float `format`) to `out` as `f32`;
/// `false` when a float sample is not finite or the format is IMA ADPCM.
pub(crate) fn convert(format: SampleFormat, bytes: &[u8], out: &mut Vec<f32>) -> bool {
    match format {
        SampleFormat::Pcm8 => {
            out.extend(bytes.iter().map(|&b| (f32::from(b) - 128.0) / 128.0));
        }
        SampleFormat::Pcm16 => out.extend(
            bytes
                .chunks_exact(2)
                .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0),
        ),
        SampleFormat::Pcm24 => out.extend(
            bytes
                .chunks_exact(3)
                .map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0),
        ),
        SampleFormat::Pcm32 => out.extend(
            bytes
                .chunks_exact(4)
                .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0),
        ),
        SampleFormat::Float32 => {
            let start = out.len();
            out.extend(
                bytes
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            );
            return out[start..].iter().all(|s| s.is_finite());
        }
        SampleFormat::ImaAdpcm => return false,
    }
    true
}

/// A WAV file held in memory, decoded a chunk (PCM) or a block (IMA ADPCM) at a time.
pub struct WavDecoder<B> {
    name: String,
    bytes: B,
    info: WavInfo,
    /// The next frame to give.
    frame: u64,
}

impl<B: AsRef<[u8]>> WavDecoder<B> {
    /// Reads the header of `bytes`. `name` is how errors name it.
    ///
    /// # Errors
    /// As [`read_info`].
    pub fn new(name: &str, bytes: B) -> Result<Self> {
        let info = read_info(name, &mut Cursor::new(bytes.as_ref()))?;
        Ok(Self {
            name: name.to_owned(),
            bytes,
            info,
            frame: 0,
        })
    }

    /// What the header says.
    #[must_use]
    pub fn info(&self) -> &WavInfo {
        &self.info
    }
}

impl<B: AsRef<[u8]> + Send> Decoder for WavDecoder<B> {
    fn rate(&self) -> u32 {
        self.info.rate
    }

    fn channels(&self) -> u16 {
        self.info.channels
    }

    fn frames(&self) -> Option<u64> {
        Some(self.info.frames)
    }

    fn decode_next(&mut self, out: &mut Vec<f32>) -> Result<usize> {
        let info = self.info;
        let left = info.frames.saturating_sub(self.frame);
        if left == 0 {
            return Ok(0);
        }
        let fpb = u64::from(info.frames_per_block);
        let block_index = self.frame / fpb;
        let frames = if fpb == 1 {
            left.min(CHUNK_FRAMES)
        } else {
            left.min(fpb)
        };
        let start = info.data_offset + block_index * u64::from(info.block);
        let len = if fpb == 1 {
            frames * u64::from(info.block)
        } else {
            u64::from(info.block)
        };
        let data = self.bytes.as_ref();
        let first = usize::try_from(start).map_err(|_| bad(&self.name, "it is too large"))?;
        let last = usize::try_from(start + len)
            .map_err(|_| bad(&self.name, "it is too large"))?
            .min(data.len());
        let chunk = data
            .get(first..last)
            .ok_or_else(|| bad(&self.name, "the data chunk is cut short"))?;
        let frames = frames as usize;
        let ok = if fpb == 1 {
            convert(info.format, chunk, out)
        } else {
            adpcm::decode_block(chunk, usize::from(info.channels), frames, out)
        };
        if !ok {
            return Err(bad(
                &self.name,
                "a sample is not a finite number or a block is damaged",
            ));
        }
        self.frame += frames as u64;
        Ok(frames)
    }

    fn rewind(&mut self) -> Result<()> {
        self.frame = 0;
        Ok(())
    }
}

/// Decodes a whole WAV file held in memory, `max_frames` at most. `name` is how errors name it.
///
/// # Errors
/// As [`read_info`]; `ATL-AUDIO-0001` when a float sample is not finite or an ADPCM block is
/// damaged; `ATL-AUDIO-0012` when it is longer than `max_frames`.
pub(crate) fn decode(name: &str, bytes: &[u8], max_frames: u64) -> Result<Clip> {
    let mut decoder = WavDecoder::new(name, bytes)?;
    let info = decoder.info;
    if info.frames > max_frames {
        return Err(too_long(name, max_frames));
    }
    let samples = usize::try_from(info.frames * u64::from(info.channels))
        .map_err(|_| bad(name, "it is too large"))?;
    let mut out = Vec::with_capacity(samples);
    while decoder.decode_next(&mut out)? > 0 {}
    Ok(Clip::from_parts(info.rate, info.channels, out))
}

/// A 16-bit PCM WAV file of `clip` (each sample times 32768, rounded half away from zero and
/// clamped), the cooked form of a lossless effect.
#[must_use]
pub fn encode_wav16(clip: &Clip) -> Vec<u8> {
    let data: Vec<u8> = clip
        .samples()
        .iter()
        .flat_map(|&s| to_i16(s).to_le_bytes())
        .collect();
    let channels = clip.channels();
    let align = 2 * channels;
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&TAG_PCM.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&clip.rate().to_le_bytes());
    out.extend_from_slice(&(clip.rate() * u32::from(align)).to_le_bytes());
    out.extend_from_slice(&align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

/// A sample in [-1, 1] as a 16-bit integer: `s * 32768` rounded half away from zero, clamped.
pub(crate) fn to_i16(s: f32) -> i16 {
    (s * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16
}
