//! The three Vorbis headers (specification sections 4.2 and 5): identification (channels, rate,
//! block sizes), comment (checked, not kept) and setup (codebooks, floors, residues, mappings,
//! modes). Every number the setup names is checked against what exists, so audio decode never
//! indexes past a table.

use super::bits::BitReader;
use super::codebook::{ilog, BookBudget, Codebook, Refusal};
use super::floor::Floor1;
use super::residue::Residue;

/// What the identification header says.
pub(crate) struct Ident {
    pub(crate) channels: usize,
    pub(crate) rate: u32,
    /// The short and the long block size.
    pub(crate) blocks: [usize; 2],
}

/// A mapping: which submap each channel uses, the floor and residue of each submap, and the
/// channel pairs coupled as magnitude and angle.
pub(crate) struct Mapping {
    pub(crate) mux: Vec<usize>,
    pub(crate) submaps: Vec<(usize, usize)>,
    pub(crate) coupling: Vec<(usize, usize)>,
}

/// A mode: its block size (long or short) and its mapping.
pub(crate) struct Mode {
    pub(crate) long: bool,
    pub(crate) mapping: usize,
}

/// The setup header.
pub(crate) struct Setup {
    pub(crate) books: Vec<Codebook>,
    pub(crate) floors: Vec<Floor1>,
    pub(crate) residues: Vec<Residue>,
    pub(crate) mappings: Vec<Mapping>,
    pub(crate) modes: Vec<Mode>,
}

/// Why a header was refused: damaged, or a feature this decoder does not read.
pub(crate) enum HeaderError {
    Bad(Refusal),
    Unsupported(Refusal),
}

impl From<Refusal> for HeaderError {
    fn from(reason: Refusal) -> Self {
        Self::Bad(reason)
    }
}

/// Checks the packet type and the `vorbis` signature of a header.
fn header_start(packet: &[u8], kind: u8) -> Result<BitReader<'_>, Refusal> {
    if packet.get(..7) != Some(&[kind, b'v', b'o', b'r', b'b', b'i', b's'][..]) {
        return Err(match kind {
            1 => "the first packet is not a Vorbis identification header",
            3 => "the second packet is not a Vorbis comment header",
            _ => "the third packet is not a Vorbis setup header",
        });
    }
    Ok(BitReader::new(&packet[7..]))
}

/// Reads the identification header (section 4.2.2).
pub(crate) fn read_ident(packet: &[u8]) -> Result<Ident, HeaderError> {
    const CUT: Refusal = "the identification header is cut short";
    let mut r = header_start(packet, 1)?;
    if r.read(32).ok_or(CUT)? != 0 {
        return Err(HeaderError::Unsupported("a Vorbis version other than 0"));
    }
    let channels = r.read(8).ok_or(CUT)? as usize;
    let rate = r.read(32).ok_or(CUT)?;
    for _ in 0..3 {
        r.read(32).ok_or(CUT)?; // bit rates: hints only
    }
    let short = r.read(4).ok_or(CUT)?;
    let long = r.read(4).ok_or(CUT)?;
    if channels == 0 || rate == 0 || !(6..=13).contains(&short) || !(short..=13).contains(&long) {
        return Err(
            "the identification header has a zero channel count or rate, or bad block sizes".into(),
        );
    }
    if !r.flag().ok_or(CUT)? {
        return Err("the identification header has no framing bit".into());
    }
    Ok(Ident {
        channels,
        rate,
        blocks: [1 << short, 1 << long],
    })
}

/// Checks the comment header's start; its contents are not kept.
pub(crate) fn check_comment(packet: &[u8]) -> Result<(), HeaderError> {
    header_start(packet, 3)?;
    Ok(())
}

/// Reads a count of `bits` bits plus one.
fn count(r: &mut BitReader<'_>, bits: u32, cut: Refusal) -> Result<usize, Refusal> {
    Ok(r.read(bits).ok_or(cut)? as usize + 1)
}

/// Reads the setup header (section 4.2.4) for `channels` channels.
pub(crate) fn read_setup(packet: &[u8], channels: usize) -> Result<Setup, HeaderError> {
    const CUT: Refusal = "the setup header is cut short";
    let mut r = header_start(packet, 5)?;
    let mut budget = BookBudget::default();
    let books = (0..count(&mut r, 8, CUT)?)
        .map(|_| Codebook::read(&mut r, &mut budget))
        .collect::<Result<Vec<_>, _>>()?;
    for _ in 0..count(&mut r, 6, CUT)? {
        if r.read(16).ok_or(CUT)? != 0 {
            return Err("a time-domain transform is not zero".into());
        }
    }
    let mut floors = Vec::new();
    for _ in 0..count(&mut r, 6, CUT)? {
        match r.read(16).ok_or(CUT)? {
            0 => return Err(HeaderError::Unsupported("Vorbis with floor type 0")),
            1 => floors.push(Floor1::read(&mut r, &books)?),
            _ => return Err("a floor type is not 0 or 1".into()),
        }
    }
    let mut residues = Vec::new();
    for _ in 0..count(&mut r, 6, CUT)? {
        let kind = r.read(16).ok_or(CUT)?;
        if kind > 2 {
            return Err("a residue type is not 0, 1 or 2".into());
        }
        residues.push(Residue::read(&mut r, kind as u16, &books)?);
    }
    let mut mappings = Vec::new();
    for _ in 0..count(&mut r, 6, CUT)? {
        mappings.push(read_mapping(
            &mut r,
            channels,
            floors.len(),
            residues.len(),
        )?);
    }
    let mut modes = Vec::new();
    for _ in 0..count(&mut r, 6, CUT)? {
        let long = r.flag().ok_or(CUT)?;
        let window = r.read(16).ok_or(CUT)?;
        let transform = r.read(16).ok_or(CUT)?;
        let mapping = r.read(8).ok_or(CUT)? as usize;
        if window != 0 || transform != 0 || mapping >= mappings.len() {
            return Err("a mode has a window or transform type other than 0 or no mapping".into());
        }
        modes.push(Mode { long, mapping });
    }
    if !r.flag().ok_or(CUT)? {
        return Err("the setup header has no framing bit".into());
    }
    Ok(Setup {
        books,
        floors,
        residues,
        mappings,
        modes,
    })
}

/// Reads one mapping of type 0 (section 4.2.4, step 5).
fn read_mapping(
    r: &mut BitReader<'_>,
    channels: usize,
    floors: usize,
    residues: usize,
) -> Result<Mapping, Refusal> {
    const CUT: Refusal = "the setup header ends inside a mapping";
    if r.read(16).ok_or(CUT)? != 0 {
        return Err("a mapping type is not 0");
    }
    let submap_count = if r.flag().ok_or(CUT)? {
        count(r, 4, CUT)?
    } else {
        1
    };
    let mut coupling = Vec::new();
    if r.flag().ok_or(CUT)? {
        let bits = ilog(channels as u32 - 1);
        for _ in 0..count(r, 8, CUT)? {
            let magnitude = r.read(bits).ok_or(CUT)? as usize;
            let angle = r.read(bits).ok_or(CUT)? as usize;
            if magnitude == angle || magnitude >= channels || angle >= channels {
                return Err("a mapping couples a channel with itself or one that does not exist");
            }
            coupling.push((magnitude, angle));
        }
    }
    if r.read(2).ok_or(CUT)? != 0 {
        return Err("a mapping's reserved bits are not zero");
    }
    let mut mux = vec![0usize; channels];
    if submap_count > 1 {
        for m in &mut mux {
            *m = r.read(4).ok_or(CUT)? as usize;
            if *m >= submap_count {
                return Err("a mapping names a submap that does not exist");
            }
        }
    }
    let mut submaps = Vec::with_capacity(submap_count);
    for _ in 0..submap_count {
        r.read(8).ok_or(CUT)?; // unused time configuration
        let floor = r.read(8).ok_or(CUT)? as usize;
        let residue = r.read(8).ok_or(CUT)? as usize;
        if floor >= floors || residue >= residues {
            return Err("a mapping names a floor or residue that does not exist");
        }
        submaps.push((floor, residue));
    }
    Ok(Mapping {
        mux,
        submaps,
        coupling,
    })
}
